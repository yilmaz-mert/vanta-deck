//! Nuvoton NCT6779D … NCT6799D, and the first look at any Nuvoton chip.

use super::{Family, Fan, Found, LpcPort, Registers, Temp, base_address, index_port, nct668x};
use crate::error::{HwError, HwResult};
use crate::failsafe::SavedRegister;

pub struct Model {
    /// The chip's id and, under `revision_mask`, its revision.
    id: u8,
    revision: u8,
    revision_mask: u8,
    name: &'static str,
    fans: usize,
    /// Its monitor can be locked away by the BIOS (from NCT6791D on).
    lockable: bool,
    pwm_out: &'static [u16; 7],
}

const PWM_OUT: [u16; 7] = [0x001, 0x003, 0x011, 0x013, 0x015, 0x017, 0x029];
const PWM_OUT_NEW: [u16; 7] = [0x001, 0x003, 0x011, 0x013, 0x015, 0xA09, 0xB09];

const fn model(id: u8, revision: u8, name: &'static str, fans: usize, pwm_out: &'static [u16; 7]) -> Model {
    Model { id, revision, revision_mask: 0xFF, name, fans, lockable: true, pwm_out }
}

static MODELS: [Model; 11] = [
    Model { revision_mask: 0xF0, lockable: false, ..model(0xC5, 0x60, "NCT6779D", 5, &PWM_OUT) },
    model(0xC8, 0x03, "NCT6791D", 6, &PWM_OUT),
    model(0xC9, 0x11, "NCT6792D", 6, &PWM_OUT),
    model(0xC9, 0x13, "NCT6792D-A", 6, &PWM_OUT),
    model(0xD1, 0x21, "NCT6793D", 6, &PWM_OUT),
    model(0xD3, 0x52, "NCT6795D", 6, &PWM_OUT),
    model(0xD4, 0x23, "NCT6796D", 6, &PWM_OUT),
    model(0xD4, 0x2A, "NCT6796D-R", 7, &PWM_OUT),
    model(0xD4, 0x51, "NCT6797D", 7, &PWM_OUT_NEW),
    model(0xD4, 0x2B, "NCT6798D", 7, &PWM_OUT_NEW),
    // Some boards' NCT6796D-S says the same and is the same here.
    model(0xD8, 0x02, "NCT6799D", 7, &PWM_OUT_NEW),
];

const MONITOR: u8 = 0x0B;
const IO_SPACE_LOCK: u8 = 0x28;
const LOCKED: u8 = 0x10;

const VENDOR: (u16, u16) = (0x804F, 0x004F);
const NUVOTON: u16 = 0x5CA3;

const TEMPS: [(u16, &str); 6] =
    [(0x490, "SYSTIN"), (0x491, "CPUTIN"), (0x492, "AUXTIN0"), (0x493, "AUXTIN1"), (0x494, "AUXTIN2"), (0x495, "AUXTIN3")];
const FAN_NAMES: [&str; 7] = ["SYSFAN", "CPUFAN", "AUXFAN0", "AUXFAN1", "AUXFAN2", "AUXFAN3", "AUXFAN4"];
const FAN_COUNT: [u16; 7] = [0x4B0, 0x4B2, 0x4B4, 0x4B6, 0x4B8, 0x4BA, 0x4CC];
const PWM_COMMAND: [u16; 7] = [0x109, 0x209, 0x309, 0x809, 0x909, 0xA09, 0xB09];
/// High nibble: how the fan is controlled, 0 = by the command register.
const MODE: [u16; 7] = [0x102, 0x202, 0x302, 0x802, 0x902, 0xA02, 0xB02];
const MODE_BITS: u8 = 0xF0;

/// `None`: nothing answers to Nuvoton's key.
pub(super) fn look<P: LpcPort>(port: &mut P, board: &str) -> HwResult<Option<Found>> {
    enter(port)?;
    let (id, revision) = (port.config_inb(super::CHIP_ID)?, port.config_inb(super::CHIP_ID + 1)?);
    if matches!(id, 0x00 | 0xFF) {
        return Ok(None);
    }
    let found = identify(port, id, revision, board);
    leave(port)?;
    found.map(Some)
}

fn identify<P: LpcPort>(port: &mut P, id: u8, revision: u8, board: &str) -> HwResult<Found> {
    let whole = u16::from_be_bytes([id, revision]);
    let known = MODELS.iter().find(|m| m.id == id && m.revision == revision & m.revision_mask);
    let paged = nct668x::find(whole);
    let Some((name, family, read_only)) = known
        .map(|m| (m.name, Family::Nct677x(m), false))
        .or_else(|| paged.map(|m| (m.name, Family::Nct668x(m), nct668x::is_read_only(m, board))))
    else {
        return Ok(Found { id: whole, revision, base: 0, name: format!("Super IO {whole:04X}"), family: None, read_only: true });
    };
    let base = base_address(port, MONITOR)?;
    if known.is_some_and(|m| m.lockable) {
        unlock(port)?;
    }
    Ok(Found { id: whole, revision, base, name: name.to_owned(), family: Some(family), read_only })
}

/// Without this the monitor's registers read as nothing. Every monitoring
/// program does it and none locks it again: the others would go blind.
fn unlock<P: LpcPort>(port: &mut P) -> HwResult<()> {
    let options = port.config_inb(IO_SPACE_LOCK)?;
    if options & LOCKED != 0 { port.config_outb(IO_SPACE_LOCK, options & !LOCKED) } else { Ok(()) }
}

pub(super) fn unlock_again<P: LpcPort>(model: &Model, port: &mut P) -> HwResult<()> {
    if !model.lockable {
        return Ok(());
    }
    enter(port)?;
    let done = unlock(port);
    leave(port)?;
    done
}

fn enter<P: LpcPort>(port: &mut P) -> HwResult<()> {
    let index = index_port(port);
    port.outb(index, 0x87)?;
    port.outb(index, 0x87)
}

fn leave<P: LpcPort>(port: &mut P) -> HwResult<()> {
    port.outb(index_port(port), 0xAA)
}

pub(super) fn verify<P: LpcPort>(registers: &mut Registers<P>) -> HwResult<()> {
    let vendor = u16::from_be_bytes([registers.read(VENDOR.0)?, registers.read(VENDOR.1)?]);
    if vendor == NUVOTON { Ok(()) } else { Err(HwError::Controller(format!("üretici {vendor:#06x}"))) }
}

pub(super) fn read<P: LpcPort>(model: &Model, registers: &mut Registers<P>) -> HwResult<(Vec<Temp>, Vec<Fan>)> {
    let temps = TEMPS
        .iter()
        .map(|(register, label)| Ok(Temp { label, temp_c: f32::from(registers.read(*register)?.cast_signed()) }))
        .collect::<HwResult<_>>()?;
    let fans = FAN_NAMES
        .iter()
        .zip(FAN_COUNT)
        .zip(model.pwm_out)
        .take(model.fans)
        .map(|((name, count), pwm)| {
            let count = (registers.read(count)?, registers.read(count + 1)?);
            Ok(Fan { label: (*name).to_owned(), rpm: rpm(count.0, count.1), duty: Some(registers.read(*pwm)?) })
        })
        .collect::<HwResult<_>>()?;
    Ok((temps, fans))
}

/// 13 bits of "time per turn": all ones is standstill, too few is noise.
fn rpm(high: u8, low: u8) -> Option<u32> {
    match (u32::from(high) << 5) | u32::from(low & 0x1F) {
        0x1FFF => Some(0),
        0..0x15 => None,
        count => Some(1_350_000 / count),
    }
}

pub(super) fn control_registers(model: &Model, index: usize) -> Option<Vec<(u16, u8)>> {
    let registers = MODE.get(index).zip(PWM_COMMAND.get(index)).filter(|_| index < model.fans);
    registers.map(|(mode, command)| vec![(*mode, MODE_BITS), (*command, 0xFF)])
}

pub(super) fn is_fixed(saved: &[SavedRegister]) -> bool {
    matches!(saved, [mode, command] if mode.value == 0 && command.value < 0xFF)
}

pub(super) fn set_duty<P: LpcPort>(registers: &mut Registers<P>, index: usize, raw: u8) -> HwResult<()> {
    let (mode, command) = MODE.get(index).zip(PWM_COMMAND.get(index)).ok_or(HwError::NoController)?;
    registers.update(*mode, 0, MODE_BITS)?;
    registers.write(*command, raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fan_count_becomes_its_speed() {
        assert_eq!(rpm(0xFF, 0x1F), Some(0), "standing still");
        assert_eq!(rpm(0x00, 0x05), None, "noise");
        assert_eq!(rpm(0x00, 0x00), None);
        assert_eq!(rpm(0x2A, 0x06), Some(1000), "1350 = 42 × 32 + 6");
        assert_eq!(rpm(0x2A, 0xE6), Some(1000), "the upper three bits of the low byte mean nothing");
    }

    #[test]
    fn every_chip_has_its_own_id() {
        for (i, a) in MODELS.iter().enumerate() {
            assert!(MODELS.iter().skip(i + 1).all(|b| (a.id, a.revision) != (b.id, b.revision) && a.name != b.name), "{}", a.name);
            assert!(a.fans <= 7);
        }
    }
}
