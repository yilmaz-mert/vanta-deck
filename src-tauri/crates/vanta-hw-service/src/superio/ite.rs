//! ITE IT86xx / IT87xx (mostly Gigabyte, some ASRock and older ASUS boards).

use super::{Family, Fan, Found, LpcPort, Registers, Temp, base_address, config_word, index_port};
use crate::error::{HwError, HwResult};
use crate::failsafe::SavedRegister;

pub struct Model {
    id: u16,
    name: &'static str,
    temps: u16,
    fans: usize,
    /// How many of them can be set.
    pwms: usize,
    /// A register with all 8 bits of the duty, beside the 7 in the control one.
    extended: bool,
    /// IT8625E / IT8665E keep some of their registers elsewhere.
    moved: bool,
    /// Sensors of bank 0 must be selected first.
    banked: bool,
    /// The second chip of Gigabyte's boards: the board's own controller sets
    /// its fans at the same time.
    second: bool,
}

const fn model(id: u16, name: &'static str, temps: u16, fans: usize, pwms: usize, extended: bool) -> Model {
    Model { id, name, temps, fans, pwms, extended, moved: false, banked: false, second: false }
}

static MODELS: [Model; 23] = [
    model(0x8613, "IT8613E", 4, 5, 4, true),
    model(0x8620, "IT8620E", 3, 5, 5, true),
    Model { moved: true, ..model(0x8625, "IT8625E", 3, 6, 6, true) },
    model(0x8628, "IT8628E", 6, 6, 6, true),
    model(0x8631, "IT8631E", 2, 2, 2, true),
    model(0x8638, "IT8638E", 2, 2, 2, true),
    Model { banked: true, ..model(0x8655, "IT8655E", 6, 3, 3, true) },
    Model { moved: true, banked: true, ..model(0x8665, "IT8665E", 6, 6, 6, true) },
    model(0x8686, "IT8686E", 6, 6, 5, true),
    model(0x8688, "IT8688E", 6, 6, 5, true),
    model(0x8689, "IT8689E", 6, 6, 6, true),
    model(0x8696, "IT8696E", 6, 6, 6, true),
    model(0x8716, "IT8716F", 3, 5, 3, false),
    model(0x8718, "IT8718F", 3, 5, 3, false),
    model(0x8720, "IT8720F", 3, 5, 3, false),
    model(0x8721, "IT8721F", 3, 5, 3, true),
    model(0x8726, "IT8726F", 3, 5, 3, false),
    model(0x8728, "IT8728F", 3, 5, 3, true),
    model(0x8771, "IT8771E", 3, 5, 3, false),
    model(0x8772, "IT8772E", 3, 5, 3, true),
    Model { second: true, ..model(0x8790, "IT8790E", 3, 3, 3, false) },
    Model { second: true, ..model(0x8733, "IT8792E", 3, 3, 3, true) },
    Model { second: true, ..model(0x8695, "IT87952E", 3, 3, 3, true) },
];

/// Written as it stands when a fan is taken over; its other bits choose the
/// curve the chip itself would follow.
const IT8689E: u16 = 0x8689;
const IT8655E: u16 = 0x8655;
const IT8665E: u16 = 0x8665;

const MONITOR: u8 = 0x04;
const REVISION: u8 = 0x22;

const CONFIGURATION: u16 = 0x00;
const BANK: u16 = 0x06;
const BANK_BITS: u8 = 0x60;
const COUNTER_ENABLE: u16 = 0x0C;
const COUNTER_ENABLE_MOVED: u16 = 0x0B;
const MAIN_CONTROL: u16 = 0x13;
const TEMP: u16 = 0x29;
const VENDOR: u16 = 0x58;

const COUNT_LOW: [u16; 6] = [0x0D, 0x0E, 0x0F, 0x80, 0x82, 0x4C];
const COUNT_HIGH: [u16; 6] = [0x18, 0x19, 0x1A, 0x81, 0x83, 0x4D];
const CONTROL: [u16; 6] = [0x15, 0x16, 0x17, 0x7F, 0xA7, 0xAF];
const CONTROL_MOVED: [u16; 6] = [0x15, 0x16, 0x17, 0x1E, 0x1F, 0x92];
/// In a control register: the chip decides.
const AUTOMATIC: u8 = 0x80;
const DUTY: [u16; 6] = [0x63, 0x6B, 0x73, 0x7B, 0xA3, 0xAB];
const TEMP_NAMES: [&str; 6] = ["TEMP1", "TEMP2", "TEMP3", "TEMP4", "TEMP5", "TEMP6"];

/// `None`: nothing answers to ITE's key.
pub(super) fn look<P: LpcPort>(port: &mut P) -> HwResult<Option<Found>> {
    // A second chip that answers without the key was left open by someone; the
    // key would confuse it.
    let mut id = if port.slot() == 1 { config_word(port, super::CHIP_ID)? } else { 0xFFFF };
    if id == 0xFFFF {
        enter(port)?;
        id = config_word(port, super::CHIP_ID)?;
    }
    if matches!(id, 0x0000 | 0xFFFF) {
        return Ok(None);
    }
    let found = identify(port, id);
    leave(port)?;
    found.map(Some)
}

fn identify<P: LpcPort>(port: &mut P, id: u16) -> HwResult<Found> {
    let Some(model) = MODELS.iter().find(|model| model.id == id) else {
        return Ok(Found { id, revision: 0, base: 0, name: format!("Super IO {id:04X}"), family: None, read_only: true });
    };
    let base = base_address(port, MONITOR)?;
    let revision = port.config_inb(REVISION)? & 0x0F;
    Ok(Found { id, revision, base, name: model.name.to_owned(), family: Some(Family::Ite(model)), read_only: model.second })
}

fn enter<P: LpcPort>(port: &mut P) -> HwResult<()> {
    let index = index_port(port);
    let last = if port.slot() == 0 { 0x55 } else { 0xAA };
    [0x87, 0x01, 0x55, last].into_iter().try_for_each(|key| port.outb(index, key))
}

/// A second chip does not come back once it was closed.
fn leave<P: LpcPort>(port: &mut P) -> HwResult<()> {
    if port.slot() == 0 { port.config_outb(0x02, 0x02) } else { Ok(()) }
}

pub(super) fn verify<P: LpcPort>(model: &Model, registers: &mut Registers<P>) -> HwResult<()> {
    let vendor = registers.read(VENDOR)?;
    let always_one = matches!(model.id, IT8655E | IT8665E) || registers.read(CONFIGURATION)? & 0x10 != 0;
    if !matches!(vendor, 0x90 | 0x7F) || !always_one {
        return Err(HwError::Controller(format!("üretici {vendor:#04x}")));
    }
    if model.banked { registers.update(BANK, 0, BANK_BITS) } else { Ok(()) }
}

pub(super) fn read<P: LpcPort>(model: &Model, registers: &mut Registers<P>) -> HwResult<(Vec<Temp>, Vec<Fan>)> {
    let temps = (TEMP..TEMP + model.temps)
        .zip(TEMP_NAMES)
        .map(|(register, label)| Ok(Temp { label, temp_c: f32::from(registers.read(register)?.cast_signed()) }))
        .collect::<HwResult<_>>()?;
    let enabled = registers.read(COUNTER_ENABLE)?;
    let sixth = if model.id == IT8665E { registers.read(COUNTER_ENABLE_MOVED)? & 1 << 3 } else { enabled & 1 << 2 };
    let counts = [true, true, true, enabled & 1 << 4 != 0, enabled & 1 << 5 != 0, sixth != 0];
    let fans = (0..model.fans)
        .map(|index| {
            let rpm = match counter(model, index).filter(|_| counts.get(index).is_some_and(|on| *on)) {
                Some((low, high)) => rpm(u16::from_be_bytes([registers.read(high)?, registers.read(low)?])),
                None => None,
            };
            Ok(Fan { label: format!("FAN{}", index + 1), rpm, duty: duty(model, registers, index)? })
        })
        .collect::<HwResult<_>>()?;
    Ok((temps, fans))
}

fn counter(model: &Model, index: usize) -> Option<(u16, u16)> {
    if model.moved && index == 5 { Some((0x93, 0x94)) } else { COUNT_LOW.get(index).copied().zip(COUNT_HIGH.get(index).copied()) }
}

/// Two pulses per turn.
fn rpm(count: u16) -> Option<u32> {
    match count {
        0xFFFF => Some(0),
        0..=0x3F => None,
        count => Some(675_000 / u32::from(count)),
    }
}

/// What the chip sets by itself cannot be read.
fn duty<P: LpcPort>(model: &Model, registers: &mut Registers<P>, index: usize) -> HwResult<Option<u8>> {
    let Some(control) = control(model, index) else { return Ok(None) };
    let value = registers.read(control)?;
    if value & AUTOMATIC != 0 {
        return Ok(None);
    }
    Ok(Some(match extended_duty(model, index) {
        Some(register) => registers.read(register)?,
        // 0-127 → 0-255.
        None => value << 1 | value >> 6,
    }))
}

fn control(model: &Model, index: usize) -> Option<u16> {
    let registers = if model.moved { &CONTROL_MOVED } else { &CONTROL };
    registers.get(index).copied().filter(|_| index < model.pwms)
}

fn extended_duty(model: &Model, index: usize) -> Option<u16> {
    DUTY.get(index).copied().filter(|_| model.extended)
}

/// Whether the output is regulated at all; the first three fans only.
fn main_control(index: usize) -> Option<(u16, u8)> {
    (index < 3).then_some((MAIN_CONTROL, 1 << index))
}

pub(super) fn control_registers(model: &Model, index: usize) -> Option<Vec<(u16, u8)>> {
    let control = control(model, index)?;
    let rest = [main_control(index), extended_duty(model, index).map(|register| (register, 0xFF))];
    Some([(control, 0xFF)].into_iter().chain(rest.into_iter().flatten()).collect())
}

pub(super) fn is_fixed(model: &Model, index: usize, saved: &[SavedRegister]) -> bool {
    let value = |register: u16| saved.iter().find(|s| s.register == register).map(|s| s.value);
    let Some(control) = control(model, index).and_then(value) else { return false };
    let regulated = main_control(index).is_none_or(|(register, bit)| value(register) == Some(bit));
    let full = extended_duty(model, index).map_or(control & 0x7F == 0x7F, |register| value(register) == Some(0xFF));
    regulated && control & AUTOMATIC == 0 && !full
}

pub(super) fn set_duty<P: LpcPort>(model: &Model, registers: &mut Registers<P>, index: usize, raw: u8) -> HwResult<()> {
    let control = control(model, index).ok_or(HwError::NoController)?;
    if let Some((register, bit)) = main_control(index) {
        registers.update(register, bit, bit)?;
    }
    match extended_duty(model, index) {
        Some(register) => {
            if model.id == IT8689E {
                registers.write(control, 0x7F)?;
            } else {
                registers.update(control, 0, AUTOMATIC)?;
            }
            registers.write(register, raw)
        }
        None => registers.write(control, raw >> 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fan_count_becomes_its_speed() {
        assert_eq!((rpm(0xFFFF), rpm(0x10), rpm(675)), (Some(0), None, Some(1000)));
    }

    #[test]
    fn every_chip_has_its_own_id_and_registers_for_every_fan() {
        for (i, a) in MODELS.iter().enumerate() {
            assert!(MODELS.iter().skip(i + 1).all(|b| a.id != b.id && a.name != b.name), "{}", a.name);
            assert!((0..a.fans).all(|index| counter(a, index).is_some()), "{}", a.name);
            assert!((0..a.pwms).all(|index| control_registers(a, index).is_some()) && control_registers(a, a.pwms).is_none(), "{}", a.name);
            assert!(usize::from(a.temps) <= TEMP_NAMES.len());
        }
    }
}
