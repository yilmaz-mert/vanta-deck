//! The fan controller on the motherboard ("Super I/O"): Nuvoton and ITE.
//! Register arithmetic over a small port trait; the binary puts PawnIO's
//! `LpcIO` module behind it, the tests a chip made of numbers.
//!
//! # Interface
//! [`SuperIo::detect`] → [`SuperIo::read`] (read only), and for the fans
//! [`SuperIo::backup`], [`SuperIo::set_duty`], [`SuperIo::restore`].
//!
//! # Rules
//! - Every conversation with the chip happens with the bus locked, so that no
//!   other monitoring program selects a different register in between.
//! - Only registers that belong to one fan are written, and only their own
//!   bits. What a chip does that is not known here for certain is read only.
//!
//! Register facts: the chips' datasheets, Linux `nct6775`/`nct6683`/`it87` and
//! LibreHardwareMonitor.

mod ite;
mod nct668x;
mod nct677x;

use std::collections::VecDeque;
use std::time::Duration;

use crate::error::{HwError, HwResult, ReportedError};
use crate::failsafe::{FanBackup, SavedRegister};
use crate::model::{ChipReading, FanId, FanReading, TempReading};

/// The functions of PawnIO's `LpcIO` module, for one slot (0 = 0x2E, 1 = 0x4E).
pub trait LpcPort {
    fn slot(&self) -> u8;
    /// Against other programs; fails when one holds the bus for too long.
    fn lock(&mut self) -> HwResult<()>;
    fn unlock(&mut self);
    /// Makes the chip's own ports usable; only in configuration mode.
    fn find_bars(&mut self) -> HwResult<()>;
    fn inb(&mut self, port: u16) -> HwResult<u8>;
    fn outb(&mut self, port: u16, value: u8) -> HwResult<()>;
    fn config_inb(&mut self, register: u8) -> HwResult<u8>;
    fn config_outb(&mut self, register: u8, value: u8) -> HwResult<()>;
    fn pause(&mut self, time: Duration) {
        std::thread::sleep(time);
    }
}

/// No fan for a motherboard's socket turns faster; a counter without pulses
/// shows such numbers.
pub const MAX_RPM: u32 = 10_000;

/// The sockets of the processor's cooler, as the chips' makers name them
/// (ITE only counts: its first one).
const CPU_SOCKETS: [&str; 4] = ["CPUFAN", "CPU_FAN", "PUMP_FAN", "FAN1"];

/// A BIOS may keep one fan at a fixed speed; several look like the work of a
/// fan program such as FanControl.
const FIXED_BY_SOMEONE: usize = 2;

const LOGICAL_DEVICE: u8 = 0x07;
const CHIP_ID: u8 = 0x20;
const BASE_ADDRESS: u8 = 0x60;

pub struct SuperIo<P: LpcPort> {
    chips: Vec<Chip<P>>,
    /// Slots nobody could look at yet: another program held the bus. In order,
    /// and none overtakes another, because the ids depend on it.
    unseen: VecDeque<P>,
    /// Manufacturer and model.
    board: String,
    /// Of the slots that failed for good.
    failed: Vec<ReportedError>,
    /// The fans stood at speeds of someone's when the backup was taken.
    already_fixed: bool,
}

struct Chip<P> {
    port: P,
    info: ChipReading,
    /// First part of its sensors' and fans' ids.
    key: String,
    family: Option<Family>,
    /// As it last answered.
    fans: Vec<FanReading>,
}

#[derive(Clone, Copy)]
enum Family {
    Nct677x(&'static nct677x::Model),
    Nct668x(&'static nct668x::Model),
    Ite(&'static ite::Model),
}

/// What one look at a slot found.
struct Found {
    id: u16,
    revision: u8,
    base: u16,
    name: String,
    family: Option<Family>,
    read_only: bool,
}

/// One chip's registers behind its two ports.
struct Registers<'a, P: LpcPort> {
    port: &'a mut P,
    base: u16,
    addressing: Addressing,
}

#[derive(Clone, Copy)]
enum Addressing {
    /// NCT677x: register 0x4E holds the high byte.
    Banked,
    /// NCT668x: a port of its own for the high byte.
    Paged,
    /// ITE: 8 bits are enough.
    Flat,
}

impl<P: LpcPort> Registers<'_, P> {
    fn read(&mut self, register: u16) -> HwResult<u8> {
        self.select(register)?;
        self.port.inb(self.base + 6)
    }

    fn write(&mut self, register: u16, value: u8) -> HwResult<()> {
        self.select(register)?;
        self.port.outb(self.base + 6, value)
    }

    /// Only the bits in `mask`.
    fn update(&mut self, register: u16, value: u8, mask: u8) -> HwResult<()> {
        let others = if mask == 0xFF { 0 } else { self.read(register)? & !mask };
        self.write(register, others | (value & mask))
    }

    fn select(&mut self, register: u16) -> HwResult<()> {
        let [high, low] = register.to_be_bytes();
        match self.addressing {
            Addressing::Banked => {
                self.port.outb(self.base + 5, 0x4E)?;
                self.port.outb(self.base + 6, high)?;
            }
            Addressing::Paged => {
                self.port.outb(self.base + 4, 0xFF)?;
                self.port.outb(self.base + 4, high)?;
            }
            Addressing::Flat => {}
        }
        self.port.outb(self.base + 5, low)
    }
}

impl Family {
    fn addressing(self) -> Addressing {
        match self {
            Self::Nct677x(_) => Addressing::Banked,
            Self::Nct668x(_) => Addressing::Paged,
            Self::Ite(_) => Addressing::Flat,
        }
    }

    /// Fails when it is not the chip's monitor that answers.
    fn verify<P: LpcPort>(self, registers: &mut Registers<P>) -> HwResult<()> {
        match self {
            Self::Nct677x(_) => nct677x::verify(registers),
            Self::Nct668x(_) => Ok(()),
            Self::Ite(model) => ite::verify(model, registers),
        }
    }

    fn read<P: LpcPort>(self, registers: &mut Registers<P>) -> HwResult<(Vec<Temp>, Vec<Fan>)> {
        match self {
            Self::Nct677x(model) => nct677x::read(model, registers),
            Self::Nct668x(model) => nct668x::read(model, registers),
            Self::Ite(model) => ite::read(model, registers),
        }
    }

    /// The registers (and bits) [`Self::set_duty`] changes for a fan, in the
    /// order they are to be put back.
    fn control_registers(self, index: usize) -> Option<Vec<(u16, u8)>> {
        match self {
            Self::Nct677x(model) => nct677x::control_registers(model, index),
            Self::Nct668x(model) => nct668x::control_registers(model, index),
            Self::Ite(model) => ite::control_registers(model, index),
        }
    }

    /// Whether the saved registers say "this speed", and not full speed or
    /// "as the chip decides".
    fn is_fixed(self, index: usize, saved: &[SavedRegister]) -> bool {
        match self {
            Self::Nct677x(_) => nct677x::is_fixed(saved),
            Self::Nct668x(_) => nct668x::is_fixed(saved),
            Self::Ite(model) => ite::is_fixed(model, index, saved),
        }
    }

    fn set_duty<P: LpcPort>(self, registers: &mut Registers<P>, index: usize, raw: u8) -> HwResult<()> {
        match self {
            Self::Nct677x(_) => nct677x::set_duty(registers, index, raw),
            Self::Nct668x(_) => nct668x::set_duty(registers, index, raw),
            Self::Ite(model) => ite::set_duty(model, registers, index, raw),
        }
    }

    fn restore<P: LpcPort>(self, registers: &mut Registers<P>, saved: &[SavedRegister]) -> HwResult<()> {
        let put_back = |registers: &mut Registers<P>| saved.iter().try_for_each(|s| registers.update(s.register, s.value, s.mask));
        match self {
            Self::Nct668x(_) => nct668x::configure(registers, put_back),
            _ => put_back(registers),
        }
    }
}

/// A chip's own reading, without the ids.
struct Temp {
    label: &'static str,
    temp_c: f32,
}

struct Fan {
    label: String,
    rpm: Option<u32>,
    /// 0-255.
    duty: Option<u8>,
}

impl<P: LpcPort> SuperIo<P> {
    /// `ports`: one per slot. `board`: manufacturer and model, which decides
    /// about one chip's variant. A slot that fails is reported and left out;
    /// one that is hidden by a busy bus is looked at again with every
    /// [`Self::read`].
    pub fn detect(ports: Vec<P>, board: &str) -> Self {
        let mut superio = Self { chips: Vec::new(), unseen: ports.into(), board: board.to_owned(), failed: Vec::new(), already_fixed: false };
        superio.look_on();
        superio
    }

    fn look_on(&mut self) {
        while let Some(mut port) = self.unseen.pop_front() {
            match locked(&mut port, |port| look(port, &self.board)) {
                Ok(Some(found)) => {
                    let mut key = found.name.to_ascii_lowercase().replace(' ', "-");
                    if self.chips.iter().any(|chip| chip.key == key) {
                        key.push_str("-2");
                    }
                    let info = ChipReading {
                        name: found.name,
                        id: found.id,
                        revision: found.revision,
                        base_address: found.base,
                        read_only: found.read_only,
                    };
                    self.chips.push(Chip { port, info, key, family: found.family, fans: Vec::new() });
                }
                Ok(None) => {}
                Err(HwError::BusBusy) => return self.unseen.push_front(port),
                Err(err) => self.failed.push(err.report()),
            }
        }
    }

    /// Why a chip, or every one, is missing at this moment, and what is odd
    /// about the backup.
    pub fn problems(&self) -> Vec<ReportedError> {
        let mut problems = self.failed.clone();
        if !self.unseen.is_empty() {
            problems.push(HwError::BusBusy.report());
        }
        if problems.is_empty() && self.chips.iter().all(|chip| chip.family.is_none()) {
            problems.push(HwError::NoController.report());
        }
        if self.already_fixed {
            problems.push(HwError::AlreadyFixed.report());
        }
        problems
    }

    pub fn chips(&self) -> Vec<ChipReading> {
        self.chips.iter().map(|chip| chip.info.clone()).collect()
    }

    /// Temperatures, fans, and the first chip that did not answer. Its fans
    /// stay in the list as it last gave them, without a speed: they are still
    /// there, only nobody could ask.
    pub fn read(&mut self) -> (Vec<TempReading>, Vec<FanReading>, Option<HwError>) {
        self.look_on();
        let (mut temps, mut fans, mut problem) = (Vec::new(), Vec::new(), None);
        for chip in &mut self.chips {
            match chip.with_registers(|family, registers| family.read(registers)) {
                Ok((chip_temps, chip_fans)) => {
                    temps.extend(chip_temps.into_iter().filter(|temp| is_plausible(temp.temp_c)).map(|temp| TempReading {
                        id: format!("{}/{}", chip.key, temp.label.to_ascii_lowercase()),
                        label: temp.label.to_owned(),
                        temp_c: temp.temp_c,
                    }));
                    let family = chip.family;
                    chip.fans = chip_fans
                        .into_iter()
                        .enumerate()
                        .map(|(index, fan)| FanReading {
                            id: format!("{}/{index}", chip.key),
                            cpu: CPU_SOCKETS.contains(&fan.label.as_str()),
                            label: fan.label,
                            rpm: fan.rpm.filter(|rpm| *rpm <= MAX_RPM),
                            duty_percent: fan.duty.map(to_percent),
                            controllable: !chip.info.read_only && family.is_some_and(|f| f.control_registers(index).is_some()),
                            missed: false,
                        })
                        .collect();
                    fans.extend(chip.fans.iter().cloned());
                }
                // An unknown chip is only listed.
                Err(HwError::NoController) => {}
                Err(err) => {
                    fans.extend(chip.fans.iter().map(|fan| FanReading { rpm: None, missed: true, ..fan.clone() }));
                    problem = problem.or(Some(err));
                }
            }
        }
        (temps, fans, problem)
    }

    /// Of every controllable fan. Read only. Fails while a slot is still
    /// unseen: the fans of its chip would be missing in the backup.
    pub fn backup(&mut self) -> HwResult<Vec<FanBackup>> {
        if !self.unseen.is_empty() {
            return Err(HwError::BusBusy);
        }
        let (mut saved, mut fixed) = (Vec::new(), 0);
        for chip in &mut self.chips {
            if chip.info.read_only || chip.family.is_none() {
                continue;
            }
            let (key, id) = (chip.key.clone(), chip.info.id);
            let backups = chip.with_registers(|family, registers| {
                (0..)
                    .map_while(|index| family.control_registers(index).map(|list| (index, list)))
                    .map(|(index, list)| {
                        let registers = list
                            .into_iter()
                            .map(|(register, mask)| Ok(SavedRegister { register, value: registers.read(register)? & mask, mask }))
                            .collect::<HwResult<Vec<_>>>()?;
                        Ok(FanBackup { fan: format!("{key}/{index}"), chip: id, registers })
                    })
                    .collect::<HwResult<Vec<_>>>()
            })?;
            // Sockets the board does not use are often in that mode from the
            // start: only a fan that turns counts.
            let turns = |index: usize| chip.fans.get(index).is_some_and(|fan| fan.rpm.is_some_and(|rpm| rpm > 0));
            fixed += backups.iter().enumerate().filter(|(index, fan)| turns(*index) && chip.family.is_some_and(|f| f.is_fixed(*index, &fan.registers))).count();
            saved.extend(backups);
        }
        self.already_fixed = fixed >= FIXED_BY_SOMEONE;
        Ok(saved)
    }

    /// 0-100 %.
    pub fn set_duty(&mut self, fan: &str, duty: u8) -> HwResult<()> {
        let (chip, index) = self.find(fan)?;
        chip.with_registers(|family, registers| family.set_duty(registers, index, to_raw(duty)))
    }

    /// Writes back nothing but this fan's own registers, whatever the file says.
    pub fn restore(&mut self, saved: &FanBackup) -> HwResult<()> {
        let (chip, index) = self.find(&saved.fan)?;
        let own = chip.family.and_then(|family| family.control_registers(index)).unwrap_or_default();
        let same = own.len() == saved.registers.len() && own.iter().zip(&saved.registers).all(|(own, s)| *own == (s.register, s.mask));
        if chip.info.id != saved.chip || !same {
            return Err(HwError::ForeignBackup);
        }
        chip.with_registers(|family, registers| family.restore(registers, &saved.registers))
    }

    fn find(&mut self, fan: &str) -> HwResult<(&mut Chip<P>, usize)> {
        let hidden = !self.unseen.is_empty();
        // Its chip may only not have been looked at yet.
        let unknown = || if hidden { HwError::BusBusy } else { HwError::UnknownFan(FanId::from(fan)) };
        let (key, index) = fan.rsplit_once('/').ok_or_else(unknown)?;
        let index: usize = index.parse().map_err(|_| unknown())?;
        let chip = self.chips.iter_mut().find(|chip| chip.key == key).ok_or_else(unknown)?;
        if chip.info.read_only {
            return Err(HwError::ReadOnlyFan(fan.to_owned()));
        }
        chip.family.and_then(|family| family.control_registers(index)).ok_or_else(unknown)?;
        Ok((chip, index))
    }
}

impl<P: LpcPort> Chip<P> {
    /// One conversation: locked, and only after the chip proved to be itself.
    fn with_registers<T>(&mut self, talk: impl FnOnce(Family, &mut Registers<P>) -> HwResult<T>) -> HwResult<T> {
        let family = self.family.ok_or(HwError::NoController)?;
        let base = self.info.base_address;
        locked(&mut self.port, |port| {
            let mut registers = Registers { port, base, addressing: family.addressing() };
            if let Err(err) = family.verify(&mut registers) {
                // After sleep the BIOS may have locked the monitor again.
                let Family::Nct677x(model) = family else { return Err(err) };
                nct677x::unlock_again(model, registers.port)?;
                family.verify(&mut registers)?;
            }
            talk(family, &mut registers)
        })
    }
}

fn locked<P: LpcPort, T>(port: &mut P, talk: impl FnOnce(&mut P) -> HwResult<T>) -> HwResult<T> {
    port.lock()?;
    let result = talk(port);
    port.unlock();
    result
}

/// Nuvoton first: ITE's chips do not react to its key.
fn look<P: LpcPort>(port: &mut P, board: &str) -> HwResult<Option<Found>> {
    let nuvoton = nct677x::look(port, board)?;
    if nuvoton.as_ref().is_some_and(|found| found.family.is_some()) {
        return Ok(nuvoton);
    }
    Ok(ite::look(port)?.or(nuvoton))
}

fn index_port<P: LpcPort>(port: &P) -> u16 {
    if port.slot() == 0 { 0x2E } else { 0x4E }
}

fn config_word<P: LpcPort>(port: &mut P, register: u8) -> HwResult<u16> {
    Ok(u16::from_be_bytes([port.config_inb(register)?, port.config_inb(register + 1)?]))
}

/// The monitor's address, read twice: the bus is old and shared.
fn base_address<P: LpcPort>(port: &mut P, device: u8) -> HwResult<u16> {
    port.find_bars()?;
    port.config_outb(LOGICAL_DEVICE, device)?;
    let first = config_word(port, BASE_ADDRESS)?;
    port.pause(Duration::from_millis(1));
    let second = config_word(port, BASE_ADDRESS)?;
    let base = if first & 0x07 == 0x05 { first & 0xFFF8 } else { first };
    if first != second || base < 0x100 || base & 0xF007 != 0 {
        return Err(HwError::Controller(format!("adres {first:#06x} / {second:#06x}")));
    }
    Ok(base)
}

/// An input with nothing connected to it shows anything.
fn is_plausible(temp: f32) -> bool {
    (5.0..=110.0).contains(&temp)
}

fn to_percent(raw: u8) -> f32 {
    f32::from(raw) * 100.0 / 255.0
}

fn to_raw(percent: u8) -> u8 {
    #[expect(clippy::cast_possible_truncation, reason = "at most 255")]
    let raw = ((u16::from(percent.min(100)) * 255 + 50) / 100) as u8;
    raw
}

#[cfg(test)]
pub(crate) mod tests;
