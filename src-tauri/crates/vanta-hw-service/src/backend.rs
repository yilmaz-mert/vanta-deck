//! The seam between the behaviour (this library) and the computer. Two
//! adapters: the binary's `machine.rs` and [`mock::MockBackend`].

use crate::error::HwResult;
use crate::failsafe::FanBackup;
use crate::model::{DriverStatus, Readings};

pub trait HardwareBackend {
    /// Never fails: what cannot be read is `None` or missing. Read only. A fan
    /// that was there stays in the list also while its chip does not answer
    /// ([`missed`](crate::model::FanReading::missed)).
    fn read(&mut self) -> Readings;

    fn driver(&self) -> DriverStatus;

    /// The control registers of every controllable fan as they are now. Read
    /// only; asked for once, before the first [`Self::set_duty`].
    fn backup(&mut self) -> HwResult<Vec<FanBackup>>;

    /// Takes the fan from the BIOS if it still has it.
    fn set_duty(&mut self, fan: &str, duty: u8) -> HwResult<()>;

    /// Gives the fan back exactly as it was saved.
    fn restore(&mut self, fan: &FanBackup) -> HwResult<()>;
}

/// A computer made of numbers. Clones share it, so a test can look at it
/// after the runtime is gone. Tests only.
#[cfg(test)]
pub mod mock {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    use super::{DriverStatus, FanBackup, HardwareBackend, HwResult, Readings};
    use crate::error::HwError;
    use crate::failsafe::SavedRegister;
    use crate::model::{CpuReading, FanReading, GpuReading};

    #[derive(Debug, Clone, Default)]
    pub struct MockBackend(Arc<Mutex<State>>);

    #[derive(Debug, Default)]
    struct State {
        readings: Readings,
        /// `None` = the BIOS has it.
        duties: BTreeMap<String, Option<u8>>,
        /// What the counter says instead of a speed that fits the duty.
        rpms: BTreeMap<String, Option<u32>>,
        writes: Vec<(String, u8)>,
        restores: usize,
        failing: bool,
        unread: bool,
        panic_at_read: bool,
    }

    impl MockBackend {
        /// The content of each fan's one control register under the BIOS.
        pub const BIOS_VALUE: u8 = 0x41;
        pub const CHIP: u16 = 0xD42B;
        const BIOS_DUTY: u8 = 40;

        pub fn with_fans(ids: &[&str]) -> Self {
            let mock = Self::default();
            {
                let mut state = mock.state();
                state.readings = Readings {
                    cpu: CpuReading { name: "Mock CPU".into(), temp_c: Some(50.0), ..CpuReading::default() },
                    gpus: vec![GpuReading { name: "Mock GPU".into(), temp_c: Some(50.0), ..GpuReading::default() }],
                    ..Readings::default()
                };
                state.duties = ids.iter().map(|id| ((*id).to_owned(), None)).collect();
            }
            mock
        }

        pub fn set_temps(&self, cpu: Option<f32>, gpu: Option<f32>) {
            let mut state = self.state();
            state.readings.cpu.temp_c = cpu;
            for card in &mut state.readings.gpus {
                card.temp_c = gpu;
            }
        }

        /// Every write fails from now on, or no longer.
        pub fn fail(&self, failing: bool) {
            self.state().failing = failing;
        }

        /// The fans' chip does not answer from now on, or again.
        pub fn hold_bus(&self, held: bool) {
            self.state().unread = held;
        }

        pub fn panic_at_next_read(&self) {
            self.state().panic_at_read = true;
        }

        /// What another program, or the BIOS after sleep, does to a fan.
        pub fn disturb(&self, fan: &str, duty: Option<u8>) {
            self.state().duties.insert(fan.to_owned(), duty);
        }

        /// A counter with a mind of its own from now on.
        pub fn set_rpm(&self, fan: &str, rpm: Option<u32>) {
            self.state().rpms.insert(fan.to_owned(), rpm);
        }

        pub fn duty(&self, fan: &str) -> Option<u8> {
            self.state().duties.get(fan).copied().flatten()
        }

        pub fn is_bios(&self, fan: &str) -> bool {
            self.state().duties.get(fan).is_some_and(Option::is_none)
        }

        pub fn writes(&self) -> Vec<(String, u8)> {
            self.state().writes.clone()
        }

        pub fn restores(&self) -> usize {
            self.state().restores
        }

        fn state(&self) -> MutexGuard<'_, State> {
            self.0.lock().unwrap_or_else(PoisonError::into_inner)
        }
    }

    impl HardwareBackend for MockBackend {
        fn read(&mut self) -> Readings {
            let mut state = self.state();
            // An index out of bounds: how a real bug would look.
            if std::mem::take(&mut state.panic_at_read) {
                let nothing: [u8; 0] = [];
                let index = state.duties.len();
                std::hint::black_box(nothing[index]);
            }
            let fans = state
                .duties
                .iter()
                .map(|(id, duty)| {
                    let duty = duty.unwrap_or(Self::BIOS_DUTY);
                    FanReading {
                        id: id.clone(),
                        label: id.clone(),
                        rpm: state.rpms.get(id).copied().unwrap_or(Some(if duty < 20 { 0 } else { u32::from(duty) * 15 })).filter(|_| !state.unread),
                        missed: state.unread,
                        duty_percent: Some(f32::from(duty)),
                        controllable: true,
                        ..FanReading::default()
                    }
                })
                .collect();
            Readings { fans, ..state.readings.clone() }
        }

        fn driver(&self) -> DriverStatus {
            DriverStatus { connected: true, problems: Vec::new() }
        }

        fn backup(&mut self) -> HwResult<Vec<FanBackup>> {
            let state = self.state();
            let register = |duty: &Option<u8>| SavedRegister { register: 0x102, value: duty.unwrap_or(Self::BIOS_VALUE), mask: 0xFF };
            Ok(state.duties.iter().map(|(id, duty)| FanBackup { fan: id.clone(), chip: Self::CHIP, registers: vec![register(duty)] }).collect())
        }

        fn set_duty(&mut self, fan: &str, duty: u8) -> HwResult<()> {
            let mut state = self.state();
            if state.failing {
                return Err(HwError::BusBusy);
            }
            *state.duties.get_mut(fan).ok_or_else(|| HwError::UnknownFan(fan.to_owned()))? = Some(duty);
            state.writes.push((fan.to_owned(), duty));
            Ok(())
        }

        fn restore(&mut self, fan: &FanBackup) -> HwResult<()> {
            let mut state = self.state();
            if state.failing {
                return Err(HwError::BusBusy);
            }
            if fan.chip != Self::CHIP {
                return Err(HwError::ForeignBackup);
            }
            let bios = fan.registers.iter().all(|register| register.value == Self::BIOS_VALUE);
            let duty = fan.registers.first().map(|register| register.value).filter(|_| !bios);
            *state.duties.get_mut(&fan.fan).ok_or_else(|| HwError::UnknownFan(fan.fan.clone()))? = duty;
            state.restores += 1;
            Ok(())
        }
    }
}
