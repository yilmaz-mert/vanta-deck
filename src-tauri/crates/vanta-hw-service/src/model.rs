//! What was measured. The same types in the service, over the pipe and in the
//! app; `None` always means "not known here", never zero.

use serde::{Deserialize, Serialize};

use crate::error::ReportedError;

/// `<chip>/<index>`, e.g. `nct6798d/1`. Stable across restarts.
pub type FanId = String;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Readings {
    pub cpu: CpuReading,
    pub gpus: Vec<GpuReading>,
    pub memory: MemoryReading,
    pub drives: Vec<DriveReading>,
    /// The motherboard's own sensors.
    pub board: BoardReading,
    pub fans: Vec<FanReading>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CpuReading {
    pub name: String,
    /// Package; needs PawnIO.
    pub temp_c: Option<f32>,
    /// Per chiplet (AMD).
    pub ccd_temps_c: Vec<f32>,
    pub load_percent: Option<f32>,
    pub clock_mhz: Option<u32>,
    /// Package power; needs PawnIO.
    pub power_w: Option<f32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GpuReading {
    pub name: String,
    pub temp_c: Option<f32>,
    pub core_mhz: Option<u32>,
    pub memory_mhz: Option<u32>,
    pub power_w: Option<f32>,
    pub vram_used_bytes: Option<u64>,
    pub vram_total_bytes: Option<u64>,
    pub load_percent: Option<f32>,
    /// Read only: the card's fans are left to its own firmware.
    pub fan_percent: Option<f32>,
    pub fan_rpm: Option<u32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryReading {
    pub used_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DriveReading {
    pub name: String,
    pub nvme: bool,
    pub temp_c: Option<f32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BoardReading {
    pub name: Option<String>,
    pub chips: Vec<ChipReading>,
    pub temps: Vec<TempReading>,
}

/// A fan controller on the motherboard.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChipReading {
    pub name: String,
    /// As the chip reports them.
    pub id: u16,
    pub revision: u8,
    pub base_address: u16,
    /// Its fans can be measured but not set.
    pub read_only: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TempReading {
    /// `<chip>/<label>`; a curve can follow it.
    pub id: String,
    pub label: String,
    pub temp_c: f32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FanReading {
    pub id: FanId,
    pub label: String,
    /// `None`: the socket's counter does not answer.
    pub rpm: Option<u32>,
    pub duty_percent: Option<f32>,
    pub controllable: bool,
    /// Cools the processor (its cooler's or pump's own socket): it is never
    /// stopped, whatever the settings say.
    pub cpu: bool,
    /// Its chip did not answer this time: the rest is what it said before. Not
    /// sent to the app.
    #[serde(skip)]
    pub missed: bool,
}

/// What the motherboard part of the telemetry rests on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DriverStatus {
    /// PawnIO answers.
    pub connected: bool,
    /// Why not, or what of it does not work. One entry per module.
    pub problems: Vec<ReportedError>,
}

impl Readings {
    /// The hottest graphics card.
    pub fn gpu_temp(&self) -> Option<f32> {
        self.gpus.iter().filter_map(|gpu| gpu.temp_c).reduce(f32::max)
    }

    pub fn fan(&self, id: &str) -> Option<&FanReading> {
        self.fans.iter().find(|fan| fan.id == id)
    }
}
