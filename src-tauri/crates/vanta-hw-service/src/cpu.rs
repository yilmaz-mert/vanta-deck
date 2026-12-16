//! Package temperature, power and clock of AMD Zen 1-5 and Intel Core, from
//! the registers PawnIO's `AMDFamily17` and `IntelMSR` modules let through.
//! Read only.

use crate::error::HwResult;

/// The two read functions of those modules. Only AMD has SMN.
pub trait CpuPort {
    fn read_msr(&mut self, register: u32) -> HwResult<u64>;
    fn read_smn(&mut self, address: u32) -> HwResult<u32>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vendor {
    Amd,
    Intel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuId {
    pub vendor: Vendor,
    pub family: u32,
    pub model: u32,
}

impl CpuId {
    /// From Windows' `PROCESSOR_IDENTIFIER`, e.g.
    /// `AMD64 Family 25 Model 97 Stepping 2, AuthenticAMD`.
    pub fn parse(identifier: &str) -> Option<Self> {
        let vendor = if identifier.contains("AuthenticAMD") {
            Vendor::Amd
        } else if identifier.contains("GenuineIntel") {
            Vendor::Intel
        } else {
            return None;
        };
        let after = |word: &str| identifier.split_whitespace().skip_while(|part| *part != word).nth(1)?.parse().ok();
        Some(Self { vendor, family: after("Family")?, model: after("Model")? })
    }

    /// The module that knows it; older processors have none.
    pub fn module(self) -> Option<&'static str> {
        match self.vendor {
            Vendor::Amd if (0x17..=0x1A).contains(&self.family) => Some("AMDFamily17.bin"),
            Vendor::Intel if self.family == 6 => Some("IntelMSR.bin"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CpuSample {
    pub temp_c: Option<f32>,
    pub ccd_temps_c: Vec<f32>,
    pub power_w: Option<f32>,
    pub clock_mhz: Option<u32>,
}

mod amd {
    pub const CURRENT_TEMP: u32 = 0x0005_9800;
    pub const RANGE_49: u32 = 1 << 19;
    pub const TJ_SELECT: u32 = 0b11 << 16;
    /// Zen 2/3, Zen 4/5 desktop, Zen 5 server.
    pub const CCD_TEMP: [u32; 3] = [0x0005_9954, 0x0005_9B08, 0x0005_99F0];
    pub const CCD_VALID: u32 = 0x800;
    pub const POWER_UNIT: u32 = 0xC001_0299;
    pub const PACKAGE_ENERGY: u32 = 0xC001_029B;
    pub const PSTATE: u32 = 0xC001_0293;
}

mod intel {
    pub const TEMP_TARGET: u32 = 0x1A2;
    pub const PACKAGE_THERM: u32 = 0x1B1;
    pub const THERM_VALID: u64 = 1 << 31;
    pub const POWER_UNIT: u32 = 0x606;
    pub const PACKAGE_ENERGY: u32 = 0x611;
    pub const PERF_STATUS: u32 = 0x198;
}

pub struct CpuSensor {
    id: CpuId,
    /// Early Zen reported a hotter value to make its fans turn faster.
    tctl_offset: f32,
    /// Counter and the moment it was read, in seconds.
    last_energy: Option<(u32, f64)>,
}

impl CpuSensor {
    pub fn new(id: CpuId, name: &str) -> Self {
        let offset = [("1600X", 20.0), ("1700X", 20.0), ("1800X", 20.0), ("Threadripper 19", 27.0), ("Threadripper 29", 27.0), ("2700X", 10.0)]
            .into_iter()
            .find(|(part, _)| name.contains(part))
            .map_or(0.0, |(_, offset)| offset);
        Self { id, tctl_offset: offset, last_energy: None }
    }

    /// `now`: any clock, in seconds. Power is known from the second call on.
    pub fn read(&mut self, port: &mut impl CpuPort, now: f64) -> CpuSample {
        let (unit, energy) = match self.id.vendor {
            Vendor::Amd => (amd::POWER_UNIT, amd::PACKAGE_ENERGY),
            Vendor::Intel => (intel::POWER_UNIT, intel::PACKAGE_ENERGY),
        };
        let power_w = port.read_msr(unit).and_then(|unit| Ok((unit, port.read_msr(energy)?))).ok().and_then(|(unit, energy)| self.power(unit, energy, now));
        match self.id.vendor {
            Vendor::Amd => CpuSample {
                temp_c: port.read_smn(amd::CURRENT_TEMP).ok().map(|raw| amd_temp(raw) - self.tctl_offset),
                ccd_temps_c: self.ccd_temps(port),
                power_w,
                clock_mhz: port.read_msr(amd::PSTATE).ok().and_then(|raw| amd_clock(self.id.family, raw)),
            },
            Vendor::Intel => CpuSample {
                temp_c: intel_temp(port),
                ccd_temps_c: Vec::new(),
                power_w,
                clock_mhz: port.read_msr(intel::PERF_STATUS).ok().map(|raw| u32::from(raw.to_le_bytes()[1]) * 100).filter(|mhz| *mhz > 0),
            },
        }
    }

    fn power(&mut self, unit: u64, energy: u64, now: f64) -> Option<f32> {
        // A 32-bit counter that wraps around.
        #[expect(clippy::cast_possible_truncation, reason = "its upper half is reserved")]
        let energy = energy as u32;
        let (before, then) = self.last_energy.replace((energy, now))?;
        let joules = f64::from(energy.wrapping_sub(before)) * 0.5_f64.powi(i32::from(unit.to_le_bytes()[1] & 0x1F));
        let seconds = now - then;
        #[expect(clippy::cast_possible_truncation, reason = "a wattage")]
        let watts = (joules / seconds) as f32;
        // After sleep the counter starts again: no processor takes a kilowatt.
        (seconds > 0.0 && watts < 1000.0).then_some(watts)
    }

    fn ccd_temps(&self, port: &mut impl CpuPort) -> Vec<f32> {
        let server = self.id.family == 0x1A && self.id.model < 0x20;
        let (base, count) = match (self.id.family, self.id.model) {
            _ if server => (amd::CCD_TEMP[2], 16),
            (0x19, 0x61) | (0x1A, 0x44) => (amd::CCD_TEMP[1], 8),
            (0x17, 0x31 | 0x71) | (0x19, 0x21) => (amd::CCD_TEMP[0], 8),
            // Not known where it keeps them.
            _ => return Vec::new(),
        };
        (0..count)
            .filter_map(|ccd| port.read_smn(base + ccd * 4).ok())
            .filter(|raw| if server { raw & amd::CCD_VALID != 0 } else { raw & 0xFFF != 0 })
            .map(|raw| eighths(raw & 0xFFF) - 305.0)
            .filter(|temp| (0.0..125.0).contains(temp))
            .collect()
    }
}

#[expect(clippy::cast_precision_loss, reason = "at most 12 bits")]
fn eighths(raw: u32) -> f32 {
    raw as f32 * 0.125
}

fn amd_temp(raw: u32) -> f32 {
    let shifted = raw & amd::RANGE_49 != 0 || raw & amd::TJ_SELECT == amd::TJ_SELECT;
    eighths(raw >> 21) - if shifted { 49.0 } else { 0.0 }
}

/// Of the core this runs on.
fn amd_clock(family: u32, raw: u64) -> Option<u32> {
    let [low, high, ..] = raw.to_le_bytes().map(u32::from);
    if family >= 0x1A {
        return Some(((high & 0x0F) << 8 | low) * 5).filter(|mhz| *mhz > 0);
    }
    (low * 200).checked_div(high & 0x3F).filter(|mhz| *mhz > 0)
}

/// Reported as the distance to the temperature it must not exceed.
fn intel_temp(port: &mut impl CpuPort) -> Option<f32> {
    let limit = port.read_msr(intel::TEMP_TARGET).ok()?.to_le_bytes()[2];
    let therm = port.read_msr(intel::PACKAGE_THERM).ok()?;
    let distance = therm.to_le_bytes()[2] & 0x7F;
    (therm & intel::THERM_VALID != 0 && limit > 0).then(|| f32::from(limit) - f32::from(distance))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::error::HwError;

    #[derive(Default)]
    struct Fake {
        msr: BTreeMap<u32, u64>,
        smn: BTreeMap<u32, u32>,
    }

    impl CpuPort for Fake {
        fn read_msr(&mut self, register: u32) -> HwResult<u64> {
            self.msr.get(&register).copied().ok_or_else(|| HwError::Driver("access denied".into()))
        }

        fn read_smn(&mut self, address: u32) -> HwResult<u32> {
            self.smn.get(&address).copied().ok_or_else(|| HwError::Driver("access denied".into()))
        }
    }

    const ZEN4: CpuId = CpuId { vendor: Vendor::Amd, family: 0x19, model: 0x61 };
    const ALDER_LAKE: CpuId = CpuId { vendor: Vendor::Intel, family: 6, model: 151 };

    #[test]
    fn windows_names_the_processor() {
        assert_eq!(CpuId::parse("AMD64 Family 25 Model 97 Stepping 2, AuthenticAMD"), Some(ZEN4));
        assert_eq!(CpuId::parse("Intel64 Family 6 Model 151 Stepping 2, GenuineIntel"), Some(ALDER_LAKE));
        assert_eq!(CpuId::parse("ARMv8 (64-bit) Family 8 Model 1 Revision 201, Qualcomm"), None);
        assert_eq!((ZEN4.module(), ALDER_LAKE.module()), (Some("AMDFamily17.bin"), Some("IntelMSR.bin")));
        assert_eq!(CpuId { family: 0x15, ..ZEN4 }.module(), None, "before Zen");
    }

    #[test]
    fn zen_4_temperatures() {
        let mut port = Fake::default();
        // 62.5 °C with the 49 °C range: (62.5 + 49) / 0.125 = 892.
        port.smn.insert(amd::CURRENT_TEMP, 892 << 21 | amd::RANGE_49);
        port.smn.insert(0x0005_9B08, (305 + 60) * 8);
        port.smn.insert(0x0005_9B0C, 0);
        let sample = CpuSensor::new(ZEN4, "AMD Ryzen 7 7800X3D").read(&mut port, 0.0);
        assert_eq!((sample.temp_c, sample.ccd_temps_c), (Some(62.5), vec![60.0]), "one chiplet");
        port.smn.insert(amd::CURRENT_TEMP, 892 << 21 | amd::TJ_SELECT);
        assert_eq!(CpuSensor::new(ZEN4, "").read(&mut port, 0.0).temp_c, Some(62.5), "the same, said differently");
    }

    #[test]
    fn early_zen_reports_hotter_than_it_is() {
        let mut port = Fake::default();
        port.smn.insert(amd::CURRENT_TEMP, 560 << 21);
        let id = CpuId { model: 1, family: 0x17, ..ZEN4 };
        assert_eq!(CpuSensor::new(id, "AMD Ryzen 7 1700X Eight-Core").read(&mut port, 0.0).temp_c, Some(50.0));
        assert_eq!(CpuSensor::new(id, "AMD Ryzen 7 1700 Eight-Core").read(&mut port, 0.0).temp_c, Some(70.0));
    }

    #[test]
    fn intel_temperature_is_a_distance_from_the_limit() {
        let mut port = Fake::default();
        port.msr.insert(intel::TEMP_TARGET, 100 << 16);
        port.msr.insert(intel::PACKAGE_THERM, intel::THERM_VALID | 42 << 16);
        port.msr.insert(intel::PERF_STATUS, 0x3100);
        let mut sensor = CpuSensor::new(ALDER_LAKE, "");
        let sample = sensor.read(&mut port, 0.0);
        assert_eq!((sample.temp_c, sample.clock_mhz), (Some(58.0), Some(4900)));
        port.msr.insert(intel::PACKAGE_THERM, 42 << 16);
        assert_eq!(sensor.read(&mut port, 1.0).temp_c, None, "not valid at this moment");
    }

    #[test]
    fn power_is_energy_over_time_across_a_wrapped_counter() {
        let mut port = Fake::default();
        port.msr.insert(amd::POWER_UNIT, 16 << 8);
        port.msr.insert(amd::PACKAGE_ENERGY, u64::from(u32::MAX - 65_535));
        let mut sensor = CpuSensor::new(ZEN4, "");
        assert_eq!(sensor.read(&mut port, 10.0).power_w, None, "one reading is no difference");
        port.msr.insert(amd::PACKAGE_ENERGY, 65_536 * 99);
        assert_eq!(sensor.read(&mut port, 11.0).power_w, Some(100.0));
        port.msr.insert(amd::PACKAGE_ENERGY, 0);
        assert_eq!(sensor.read(&mut port, 12.0).power_w, None, "started again: nonsense");
        assert_eq!(sensor.read(&mut port, 12.0).power_w, None, "no time passed");
    }

    #[test]
    fn clocks() {
        assert_eq!(amd_clock(0x19, 0x0A00 | 0xD2), Some(4200), "210 × 200 / 10");
        assert_eq!(amd_clock(0x19, 0xD2), None, "no divisor");
        assert_eq!(amd_clock(0x1A, 0x44C), Some(5500));
    }

    #[test]
    fn what_the_driver_refuses_is_unknown() {
        assert_eq!(CpuSensor::new(ZEN4, "").read(&mut Fake::default(), 0.0), CpuSample::default());
    }
}
