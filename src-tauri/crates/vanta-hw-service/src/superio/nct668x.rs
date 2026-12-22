//! Nuvoton NCT6683D / NCT6686D / NCT6687D: a small computer of its own, whose
//! settings change in a "configuration phase" (mostly MSI boards).

use std::time::Duration;

use super::{Fan, LpcPort, Registers, Temp};
use crate::error::{HwError, HwResult};
use crate::failsafe::SavedRegister;

pub struct Model {
    id: u16,
    pub(super) name: &'static str,
}

static MODELS: [Model; 4] = [
    Model { id: 0xC732, name: "NCT6683D" },
    Model { id: 0xD440, name: "NCT6686D" },
    Model { id: 0xD441, name: "NCT6686D" },
    Model { id: 0xD592, name: "NCT6687D" },
];

const TEMP: u16 = 0x100;
const TEMP_NAMES: [&str; 11] = ["CPU", "SYSTEM", "MOS", "PCH", "SOCKET", "PCIE1", "M2_1", "TEMP7", "TEMP8", "TEMP9", "TEMP10"];
const RPM: u16 = 0x140;
/// More are counted than can be set from here.
const COUNTED: u16 = 16;
const SETTABLE: u16 = 8;
const PWM_OUT: u16 = 0x160;
const PWM_COMMAND: u16 = 0xA28;
/// One bit per fan: set = the command register decides.
const MODE: u16 = 0xA00;
const PHASE: u16 = 0xA01;
const PHASE_BEGIN: u8 = 0x80;
const PHASE_END: u8 = 0x40;
const PHASE_WAIT: Duration = Duration::from_millis(50);

pub(super) fn find(id: u16) -> Option<&'static Model> {
    MODELS.iter().find(|model| model.id == id)
}

/// MSI's boards for AM5 (800 series) and LGA1851 carry an NCT6687D-R under the
/// same id. Its fans are set in a way that could not be tried: they are only
/// measured.
pub(super) fn is_read_only(model: &Model, board: &str) -> bool {
    let board = board.to_ascii_uppercase();
    model.id == 0xD592
        && (board.contains("MSI") || board.contains("MICRO-STAR"))
        && ["B840", "B850", "B860", "X870", "Z890"].iter().any(|series| board.contains(series))
}

pub(super) fn read<P: LpcPort>(_model: &Model, registers: &mut Registers<P>) -> HwResult<(Vec<Temp>, Vec<Fan>)> {
    let temps = (TEMP..)
        .step_by(2)
        .zip(TEMP_NAMES)
        .map(|(register, label)| {
            let whole = f32::from(registers.read(register)?.cast_signed());
            let half = if registers.read(register + 1)? & 0x80 == 0 { 0.0 } else { 0.5 };
            Ok(Temp { label, temp_c: whole + half })
        })
        .collect::<HwResult<_>>()?;
    let fans = (0..COUNTED)
        .map(|index| {
            let rpm = u16::from_be_bytes([registers.read(RPM + 2 * index)?, registers.read(RPM + 2 * index + 1)?]);
            let duty = if index < SETTABLE { Some(registers.read(PWM_OUT + index)?) } else { None };
            let label = match index {
                0 => "CPU_FAN".to_owned(),
                1 => "PUMP_FAN".to_owned(),
                other => format!("FAN{other}"),
            };
            Ok(Fan { label, rpm: Some(u32::from(rpm)).filter(|rpm| *rpm != 0xFFFF), duty })
        })
        .collect::<HwResult<_>>()?;
    Ok((temps, fans))
}

pub(super) fn control_registers(_model: &Model, index: usize) -> Option<Vec<(u16, u8)>> {
    let index = u16::try_from(index).ok().filter(|index| *index < SETTABLE)?;
    Some(vec![(MODE, 1 << index), (PWM_COMMAND + index, 0xFF)])
}

pub(super) fn is_fixed(saved: &[SavedRegister]) -> bool {
    matches!(saved, [mode, command] if mode.value != 0 && command.value < 0xFF)
}

pub(super) fn set_duty<P: LpcPort>(registers: &mut Registers<P>, index: usize, raw: u8) -> HwResult<()> {
    let index = u16::try_from(index).map_err(|_| HwError::NoController)?;
    configure(registers, |registers| {
        registers.update(MODE, 0xFF, 1 << index)?;
        registers.write(PWM_COMMAND + index, raw)
    })
}

/// The phase is ended even when something in it failed.
pub(super) fn configure<P: LpcPort>(registers: &mut Registers<P>, change: impl FnOnce(&mut Registers<P>) -> HwResult<()>) -> HwResult<()> {
    registers.write(PHASE, PHASE_BEGIN)?;
    registers.port.pause(PHASE_WAIT);
    let changed = change(registers);
    let ended = registers.write(PHASE, PHASE_END);
    registers.port.pause(PHASE_WAIT);
    changed.and(ended)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_msis_new_boards_have_the_variant_that_is_not_written_to() {
        let Some(chip) = find(0xD592) else {
            assert!(find(0xD592).is_some());
            return;
        };
        for (board, read_only) in [
            ("Micro-Star International Co., Ltd. MAG B850 TOMAHAWK WIFI (MS-7E62)", true),
            ("Micro-Star International Co., Ltd. MPG Z890 CARBON WIFI", true),
            ("Micro-Star International Co., Ltd. MAG B650 TOMAHAWK WIFI (MS-7D75)", false),
            ("ASUSTeK COMPUTER INC. ROG STRIX X870-F", false),
        ] {
            assert_eq!(is_read_only(chip, board), read_only, "{board}");
        }
        assert!(find(0xC732).is_some_and(|old| !is_read_only(old, "MSI B850")));
    }
}
