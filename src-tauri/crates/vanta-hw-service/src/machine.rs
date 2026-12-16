//! The real computer behind [`HardwareBackend`]: PawnIO for the motherboard
//! and the processor, Windows and the graphics driver for the rest. Without
//! PawnIO it still reads the rest and says what is missing.

#![forbid(unsafe_code)]

use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use vanta_hw_service::backend::HardwareBackend;
use vanta_hw_service::cpu::{CpuId, CpuSensor};
use vanta_hw_service::driverless::Driverless;
use vanta_hw_service::error::{HwError, HwResult, ReportedError};
use vanta_hw_service::failsafe::FanBackup;
use vanta_hw_service::model::{DriveReading, DriverStatus, GpuReading, Readings};
use vanta_hw_service::pins::{Pins, pins};
use vanta_hw_service::storage;
use vanta_hw_service::superio::SuperIo;

use crate::pawnio::client::{CpuModule, LpcModule};
use crate::pawnio::ffi::device_io_control;

const SLOTS: [u8; 2] = [0, 1];
const MAX_DRIVES: u32 = 16;
const DRIVER_POLL: Duration = Duration::from_millis(500);

pub struct Machine {
    slow: SlowSensors,
    cpu: Option<(CpuSensor, CpuModule)>,
    superio: Option<SuperIo<LpcModule>>,
    driver: DriverStatus,
    /// What the last read of the motherboard failed with.
    board_problem: Option<ReportedError>,
    started: Instant,
}

impl Machine {
    /// Never fails: what does not work is in [`HardwareBackend::driver`].
    /// `modules`: the folder with PawnIO's `.bin` files. `patience`: how long
    /// the driver may take to appear.
    pub fn open(modules: &Path, patience: Duration) -> Self {
        let slow = SlowSensors::start();
        let first = slow.wait_for(1, Duration::from_secs(10));
        let mut machine =
            Self { slow, cpu: None, superio: None, driver: DriverStatus::default(), board_problem: None, started: Instant::now() };
        if let Err(err) = machine.connect(modules, &first, patience) {
            machine.driver.problems.push(err.report());
        }
        machine
    }

    /// Waits until everything was read twice: load and power are differences.
    pub fn settle(&mut self) {
        self.read();
        self.slow.wait_for(3, Duration::from_secs(5));
    }

    fn connect(&mut self, modules: &Path, first: &Readings, patience: Duration) -> HwResult<()> {
        let pins = pins()?;
        let until = Instant::now() + patience;
        // The first module that loads also tells whether the driver is there.
        let ports = loop {
            let ports = SLOTS.iter().map(|slot| LpcModule::open(modules, &pins, *slot)).collect::<HwResult<Vec<_>>>();
            if !matches!(ports, Err(HwError::DriverMissing)) || Instant::now() >= until {
                break ports;
            }
            thread::sleep(DRIVER_POLL);
        };
        match ports {
            Ok(ports) => {
                self.driver.connected = true;
                let (superio, problems) = SuperIo::detect(ports, first.board.name.as_deref().unwrap_or_default());
                self.superio = Some(superio);
                self.driver.problems.extend(problems.iter().map(HwError::report));
            }
            Err(err @ (HwError::DriverMissing | HwError::NotElevated | HwError::DriverOpen(_))) => return Err(err),
            Err(err) => self.driver.problems.push(err.report()),
        }
        self.cpu = open_cpu(modules, &pins, &first.cpu.name)?;
        self.driver.connected |= self.cpu.is_some();
        Ok(())
    }

    fn superio(&mut self) -> HwResult<&mut SuperIo<LpcModule>> {
        self.superio.as_mut().ok_or(HwError::DriverMissing)
    }
}

fn open_cpu(modules: &Path, pins: &Pins, name: &str) -> HwResult<Option<(CpuSensor, CpuModule)>> {
    let id = std::env::var("PROCESSOR_IDENTIFIER").ok().and_then(|text| CpuId::parse(&text));
    let Some((id, module)) = id.and_then(|id| Some((id, id.module()?))) else { return Ok(None) };
    Ok(Some((CpuSensor::new(id, name), CpuModule::open(modules, pins, module)?)))
}

impl HardwareBackend for Machine {
    fn read(&mut self) -> Readings {
        let mut readings = self.slow.latest();
        if let Some((sensor, port)) = &mut self.cpu {
            let sample = sensor.read(port, self.started.elapsed().as_secs_f64());
            readings.cpu.temp_c = sample.temp_c;
            readings.cpu.ccd_temps_c = sample.ccd_temps_c;
            readings.cpu.power_w = sample.power_w;
            readings.cpu.clock_mhz = sample.clock_mhz.or(readings.cpu.clock_mhz);
        }
        if let Some(superio) = &mut self.superio {
            let (temps, fans, problem) = superio.read();
            readings.board.chips = superio.chips();
            readings.board.temps = temps;
            readings.fans = fans;
            self.board_problem = problem.map(|err| err.report());
        }
        readings
    }

    fn driver(&self) -> DriverStatus {
        let mut driver = self.driver.clone();
        driver.problems.extend(self.board_problem.clone());
        driver
    }

    fn backup(&mut self) -> HwResult<Vec<FanBackup>> {
        self.superio()?.backup()
    }

    fn set_duty(&mut self, fan: &str, duty: u8) -> HwResult<()> {
        self.superio()?.set_duty(fan, duty)
    }

    fn restore(&mut self, fan: &FanBackup) -> HwResult<()> {
        self.superio()?.restore(fan)
    }
}

/// What can take long to answer (the graphics driver while it is updated, a
/// drive that wakes up) is asked in a thread of its own: the fans do not wait
/// for it.
struct SlowSensors {
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    latest: Mutex<Latest>,
    changed: Condvar,
    stopped: AtomicBool,
}

#[derive(Default)]
struct Latest {
    readings: Readings,
    count: u32,
    at: Option<Instant>,
}

impl SlowSensors {
    const EVERY: Duration = Duration::from_secs(1);
    /// A drive's temperature changes slowly.
    const DRIVES_EVERY: u32 = 10;
    /// Older readings are no readings.
    const STALE: Duration = Duration::from_secs(5);

    fn start() -> Self {
        let shared = Arc::new(Shared::default());
        let thread_shared = Arc::clone(&shared);
        // Without the thread everything slow stays unknown, and the engine
        // treats it as that.
        let _ = thread::Builder::new().name("sensors".into()).spawn(move || watch(&thread_shared));
        Self { shared }
    }

    fn latest(&self) -> Readings {
        let latest = self.shared.lock();
        let mut readings = latest.readings.clone();
        if latest.at.is_none_or(|at| at.elapsed() > Self::STALE) {
            // The names stay, the numbers do not.
            readings.gpus = readings.gpus.into_iter().map(|gpu| GpuReading { name: gpu.name, ..GpuReading::default() }).collect();
            readings.cpu.load_percent = None;
        }
        readings
    }

    fn wait_for(&self, count: u32, timeout: Duration) -> Readings {
        let waited = self.shared.changed.wait_timeout_while(self.shared.lock(), timeout, |latest| latest.count < count);
        waited.unwrap_or_else(PoisonError::into_inner).0.readings.clone()
    }
}

impl Drop for SlowSensors {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::Relaxed);
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Latest> {
        self.latest.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn watch(shared: &Shared) {
    let mut sensors = Driverless::new();
    let mut drives = Vec::new();
    for round in 0u32.. {
        if shared.stopped.load(Ordering::Relaxed) {
            return;
        }
        if round.is_multiple_of(SlowSensors::DRIVES_EVERY) {
            drives = read_drives();
        }
        let readings = Readings { drives: drives.clone(), ..sensors.read() };
        {
            let mut latest = shared.lock();
            *latest = Latest { readings, count: latest.count.saturating_add(1), at: Some(Instant::now()) };
        }
        shared.changed.notify_all();
        thread::sleep(SlowSensors::EVERY);
    }
}

/// Name and temperature of every disk. Opened without any access: enough to
/// ask, not enough to read or write.
fn read_drives() -> Vec<DriveReading> {
    (0..MAX_DRIVES).filter_map(read_drive).collect()
}

fn read_drive(number: u32) -> Option<DriveReading> {
    let drive = OpenOptions::new().access_mode(0).open(format!(r"\\.\PhysicalDrive{number}")).ok()?;
    let ask = |property: u32| {
        let mut answer = vec![0u8; storage::ANSWER_BYTES];
        let length = device_io_control(&drive, storage::QUERY_PROPERTY, &storage::query(property), &mut answer).ok()?;
        answer.truncate(length);
        Some(answer)
    };
    let reading = storage::parse_device(&ask(storage::DEVICE_PROPERTY)?)?;
    let temp_c = ask(storage::TEMPERATURE_PROPERTY).and_then(|answer| storage::parse_temperature(&answer));
    Some(DriveReading { temp_c, ..reading })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read only and without PawnIO:
    /// `cargo test -p vanta-hw-service --bin vanta-hw-service -- --ignored --nocapture drives`
    #[test]
    #[ignore = "prints this computer's drives; for people"]
    fn print_this_computers_drives() {
        for drive in read_drives() {
            println!("{drive:?}");
        }
    }

    #[test]
    fn slow_sensors_answer_at_once_and_stop_with_their_owner() {
        let slow = SlowSensors::start();
        let started = Instant::now();
        let _ = slow.latest();
        assert!(started.elapsed() < Duration::from_millis(100), "does not wait for the thread");
        assert!(slow.wait_for(1, Duration::from_secs(20)).memory.total_bytes > 0);
        let shared = Arc::clone(&slow.shared);
        drop(slow);
        assert!(shared.stopped.load(Ordering::Relaxed));
    }
}
