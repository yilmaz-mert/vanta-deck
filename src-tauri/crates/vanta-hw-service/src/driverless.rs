//! What Windows and the graphics driver tell everyone: no PawnIO, no
//! administrator. Vanta Deck uses it directly while the service is not
//! installed; the service builds on it.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use nvml_wrapper::Nvml;
use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor};
use nvml_wrapper::error::NvmlError;
use sysinfo::{CpuRefreshKind, Gpus, MemoryRefreshKind, Motherboard, RefreshKind, System};

use crate::model::{BoardReading, CpuReading, GpuReading, MemoryReading, Readings};

/// The graphics driver may be installed or updated while this runs.
const RETRY: Duration = Duration::from_secs(30);

pub struct Driverless {
    /// `None`: Windows' own counters do not answer.
    system: Option<System>,
    board: Option<String>,
    nvml: Option<Nvml>,
    nvml_failed_at: Option<Instant>,
    /// Name, load and memory of cards NVML does not know; no temperature.
    other_gpus: Option<Gpus>,
}

/// When Windows started, unix seconds.
pub fn boot_time() -> u64 {
    System::boot_time().unwrap_or_default()
}

impl Default for Driverless {
    fn default() -> Self {
        Self::new()
    }
}

impl Driverless {
    /// Takes a moment; load is known from the second [`Self::read`] on.
    pub fn new() -> Self {
        let kind = RefreshKind::nothing().with_cpu(CpuRefreshKind::everything()).with_memory(MemoryRefreshKind::nothing().with_ram());
        Self { system: System::new_with_specifics(kind).ok(), board: board_name(), nvml: None, nvml_failed_at: None, other_gpus: None }
    }

    /// Manufacturer and model of the motherboard.
    pub fn board(&self) -> Option<&str> {
        self.board.as_deref()
    }

    pub fn read(&mut self) -> Readings {
        let nvidia = self.nvidia();
        let gpus = if nvidia.is_empty() { self.others() } else { nvidia };
        let (cpu, memory) = self.system.as_mut().map(read_system).unwrap_or_default();
        let board = BoardReading { name: self.board.clone(), ..BoardReading::default() };
        Readings { cpu, gpus, memory, board, ..Readings::default() }
    }

    fn nvidia(&mut self) -> Vec<GpuReading> {
        if self.nvml.is_none() {
            if self.nvml_failed_at.is_some_and(|at| at.elapsed() < RETRY) {
                return Vec::new();
            }
            self.nvml = load_nvml();
            self.nvml_failed_at = self.nvml.is_none().then(Instant::now);
        }
        match self.nvml.as_ref().map(read_nvidia) {
            Some(Ok(gpus)) => gpus,
            // The driver went away: start again later.
            Some(Err(_)) => {
                (self.nvml, self.nvml_failed_at) = (None, Some(Instant::now()));
                Vec::new()
            }
            None => Vec::new(),
        }
    }

    fn others(&mut self) -> Vec<GpuReading> {
        if self.other_gpus.is_none() {
            self.other_gpus = Gpus::new().ok();
        }
        let Some(gpus) = &mut self.other_gpus else { return Vec::new() };
        gpus.refresh(true);
        gpus.iter()
            .filter_map(|gpu| {
                Some(GpuReading {
                    name: gpu.model()?.trim().to_owned(),
                    load_percent: gpu.usage().map(|load| load.clamp(0.0, 100.0)),
                    vram_total_bytes: gpu.total_memory().filter(|bytes| *bytes > 0),
                    ..GpuReading::default()
                })
            })
            .collect()
    }
}

fn read_system(system: &mut System) -> (CpuReading, MemoryReading) {
    system.refresh_cpu_all();
    system.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
    let first = system.cpus().first();
    let cpu = CpuReading {
        name: first.map(|cpu| cpu.brand().trim().to_owned()).unwrap_or_default(),
        load_percent: Some(system.global_cpu_usage()),
        clock_mhz: first.and_then(|cpu| u32::try_from(cpu.frequency()).ok()).filter(|mhz| *mhz > 0),
        ..CpuReading::default()
    };
    (cpu, MemoryReading { used_bytes: system.used_memory(), total_bytes: system.total_memory() })
}

/// By its full path: the service runs as LocalSystem and must not pick up a
/// `nvml.dll` from anywhere else.
fn load_nvml() -> Option<Nvml> {
    let library = PathBuf::from(std::env::var_os("SystemRoot")?).join(r"System32\nvml.dll");
    if !library.is_file() {
        return None;
    }
    Nvml::builder().lib_path(library.as_os_str()).init().ok()
}

fn read_nvidia(nvml: &Nvml) -> Result<Vec<GpuReading>, NvmlError> {
    let mut gpus = Vec::new();
    for index in 0..nvml.device_count()? {
        let card = nvml.device_by_index(index)?;
        let memory = card.memory_info().ok();
        let has_fan = card.num_fans().is_ok_and(|fans| fans > 0);
        #[expect(clippy::cast_precision_loss, reason = "small numbers")]
        gpus.push(GpuReading {
            name: card.name()?,
            temp_c: card.temperature(TemperatureSensor::Gpu).ok().map(|temp| temp as f32),
            core_mhz: card.clock_info(Clock::Graphics).ok(),
            memory_mhz: card.clock_info(Clock::Memory).ok(),
            power_w: card.power_usage().ok().map(|milliwatts| milliwatts as f32 / 1000.0),
            vram_used_bytes: memory.as_ref().map(|memory| memory.used),
            vram_total_bytes: memory.as_ref().map(|memory| memory.total),
            load_percent: card.utilization_rates().ok().map(|load| load.gpu as f32),
            fan_percent: if has_fan { card.fan_speed(0).ok().map(|percent| percent as f32) } else { None },
            fan_rpm: if has_fan { card.fan_speed_rpm(0).ok() } else { None },
        });
    }
    Ok(gpus)
}

fn board_name() -> Option<String> {
    let board = Motherboard::new().ok()?;
    let name = [board.vendor_name(), board.name()].into_iter().flatten().map(|part| part.trim().to_owned()).filter(|part| !part.is_empty());
    Some(name.collect::<Vec<_>>().join(" ")).filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read only, as a standard user. Says nothing about one certain computer.
    #[test]
    fn every_computer_has_a_processor_and_memory() {
        let mut sensors = Driverless::new();
        let readings = sensors.read();
        assert!(!readings.cpu.name.is_empty());
        assert!(readings.memory.total_bytes > readings.memory.used_bytes && readings.memory.used_bytes > 0);
        assert!(readings.cpu.load_percent.is_some_and(|load| (0.0..=100.0).contains(&load)));
        assert!(readings.cpu.temp_c.is_none() && readings.fans.is_empty(), "those need the service");
        assert!(boot_time() > 1_500_000_000);
    }

    /// `cargo test -p vanta-hw-service --lib -- --ignored --nocapture driverless`
    #[test]
    #[ignore = "prints what this computer says; for people"]
    fn print_what_this_computer_says() -> Result<(), serde_json::Error> {
        let mut sensors = Driverless::new();
        sensors.read();
        std::thread::sleep(Duration::from_secs(1));
        let started = Instant::now();
        let readings = sensors.read();
        println!("{} ms\n{}", started.elapsed().as_millis(), serde_json::to_string_pretty(&readings)?);
        Ok(())
    }
}
