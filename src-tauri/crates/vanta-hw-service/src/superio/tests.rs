//! Against a chip made of numbers that checks how it is talked to.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use super::*;

/// A count of 90 is 15,000 turns a minute: what an unpowered counter showed.
#[test]
fn a_count_no_fan_can_reach_is_not_a_speed() {
    let chip = FakeChip::nct6798d();
    let mut io = SuperIo::detect(vec![chip.clone()], "");
    let read = |io: &mut SuperIo<FakeChip>| io.read().1.into_iter().find(|fan| fan.label == "CPUFAN").map(|fan| (fan.cpu, fan.rpm));
    assert_eq!(read(&mut io), Some((true, Some(1000))));
    for (high, low, rpm) in [(90u8 >> 5, 90 & 0x1F, None), (0xFF, 0x1F, Some(0)), (0x04, 0x07, Some(10_000))] {
        chip.bus.borrow_mut().registers.extend([(0x4B2, high), (0x4B3, low)]);
        assert_eq!(read(&mut io), Some((true, rpm)), "{high:#x} {low:#x}");
    }
    assert!(io.read().1.iter().filter(|fan| fan.label != "CPUFAN").all(|fan| !fan.cpu));
}

const BASE: u16 = 0x290;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Nuvoton { paged: bool },
    Ite,
}

#[derive(Default)]
pub(crate) struct Bus {
    locked: bool,
    pub(crate) busy: bool,
    config_open: bool,
    keys: Vec<u8>,
    config_index: u8,
    device: u8,
    config: BTreeMap<u8, u8>,
    bars: bool,
    page: u8,
    index: u8,
    registers: BTreeMap<u16, u8>,
    /// Everything written to the monitor itself, not its select registers.
    writes: Vec<(u16, u8)>,
}

#[derive(Clone)]
pub(crate) struct FakeChip {
    slot: u8,
    kind: Kind,
    pub(crate) bus: Rc<RefCell<Bus>>,
}

impl FakeChip {
    fn new(slot: u8, kind: Kind, id: u16, registers: &[(u16, u8)]) -> Self {
        let mut bus = Bus { registers: registers.iter().copied().collect(), ..Bus::default() };
        let [id, revision] = id.to_be_bytes();
        let [high, low] = BASE.to_be_bytes();
        bus.config = BTreeMap::from([(0x20, id), (0x21, revision), (0x22, 0x01), (0x28, 0x10), (0x60, high), (0x61, low)]);
        Self { slot, kind, bus: Rc::new(RefCell::new(bus)) }
    }

    pub(crate) fn nct6798d() -> Self {
        Self::new(
            0,
            Kind::Nuvoton { paged: false },
            0xD42B,
            &[
                (0x804F, 0x5C),
                (0x004F, 0xA3),
                (0x490, 36),
                (0x491, 0x80), // −128: nothing connected
                (0x4B2, 0x2A),
                (0x4B3, 0x06),
                (0x003, 102),
                (0x209, 0x55),
                (0x202, 0x43),
                (0x109, 0x66),
                (0x102, 0x41),
            ],
        )
    }

    fn it8689e() -> Self {
        Self::new(
            0,
            Kind::Ite,
            0x8689,
            &[(0x58, 0x90), (0x00, 0x11), (0x29, 41), (0x0C, 0x37), (0x0D, 0xA3), (0x18, 0x02), (0x13, 0x74), (0x15, 0x9C), (0x63, 0x30), (0x16, 0x1C), (0x6B, 0x80)],
        )
    }

    pub(crate) fn register(&self, register: u16) -> u8 {
        self.bus.borrow().registers.get(&register).copied().unwrap_or(0)
    }

    fn writes(&self) -> Vec<(u16, u8)> {
        self.bus.borrow().writes.clone()
    }

    fn port(&self) -> u16 {
        if self.slot == 0 { 0x2E } else { 0x4E }
    }

    /// The register the chip's own ports point at now.
    fn selected(&self, bus: &Bus) -> u16 {
        match self.kind {
            Kind::Nuvoton { .. } => u16::from_be_bytes([bus.page, bus.index]),
            Kind::Ite => u16::from(bus.index),
        }
    }

    /// Nothing may be touched without the lock.
    fn check(&self) -> HwResult<()> {
        if self.bus.borrow().locked { Ok(()) } else { Err(HwError::Driver("not locked".into())) }
    }
}

impl LpcPort for FakeChip {
    fn slot(&self) -> u8 {
        self.slot
    }

    fn lock(&mut self) -> HwResult<()> {
        let mut bus = self.bus.borrow_mut();
        if bus.busy {
            return Err(HwError::BusBusy);
        }
        assert!(!bus.locked, "locked twice");
        bus.locked = true;
        Ok(())
    }

    fn unlock(&mut self) {
        self.bus.borrow_mut().locked = false;
    }

    fn find_bars(&mut self) -> HwResult<()> {
        self.check()?;
        let mut bus = self.bus.borrow_mut();
        // The real one leaves the last device selected.
        (bus.bars, bus.device) = (bus.config_open, 0xFE);
        Ok(())
    }

    fn inb(&mut self, port: u16) -> HwResult<u8> {
        self.check()?;
        let bus = self.bus.borrow();
        if !bus.bars {
            return Err(HwError::Driver("access denied".into()));
        }
        let locked_away = matches!(self.kind, Kind::Nuvoton { paged: false }) && bus.config.get(&0x28).is_some_and(|v| v & 0x10 != 0);
        assert_eq!(port, BASE + 6, "only the data port is read");
        Ok(if locked_away { 0xFF } else { bus.registers.get(&self.selected(&bus)).copied().unwrap_or(0) })
    }

    fn outb(&mut self, port: u16, value: u8) -> HwResult<()> {
        self.check()?;
        let index_port = self.port();
        let mut bus = self.bus.borrow_mut();
        if port == index_port {
            bus.keys.push(value);
            let keys: &[u8] = if self.kind != Kind::Ite {
                &[0x87, 0x87]
            } else if self.slot == 0 {
                &[0x87, 0x01, 0x55, 0x55]
            } else {
                &[0x87, 0x01, 0x55, 0xAA]
            };
            if bus.keys.ends_with(keys) {
                bus.config_open = true;
            } else if self.kind != Kind::Ite && value == 0xAA {
                bus.config_open = false;
            }
            return Ok(());
        }
        if !bus.bars {
            return Err(HwError::Driver("access denied".into()));
        }
        match (port.wrapping_sub(BASE), self.kind) {
            (4, Kind::Nuvoton { paged: true }) => bus.page = value,
            (5, _) => bus.index = value,
            (6, Kind::Nuvoton { paged: false }) if bus.index == 0x4E => bus.page = value,
            (6, _) => {
                let register = self.selected(&bus);
                bus.registers.insert(register, value);
                bus.writes.push((register, value));
            }
            other => return Err(HwError::Driver(format!("port {}", other.0))),
        }
        Ok(())
    }

    fn config_inb(&mut self, register: u8) -> HwResult<u8> {
        self.check()?;
        let bus = self.bus.borrow();
        if !bus.config_open {
            return Ok(0xFF);
        }
        let monitor = if self.kind == Kind::Ite { 0x04 } else { 0x0B };
        let own = !matches!(register, 0x60..=0x61) || bus.device == monitor;
        Ok(bus.config.get(&register).copied().filter(|_| own).unwrap_or(0))
    }

    fn config_outb(&mut self, register: u8, value: u8) -> HwResult<()> {
        self.check()?;
        let mut bus = self.bus.borrow_mut();
        bus.config_index = register;
        match (register, self.kind) {
            (0x07, _) => bus.device = value,
            (0x02, Kind::Ite) if value == 0x02 => bus.config_open = false,
            _ if bus.config_open => {
                bus.config.insert(register, value);
            }
            _ => {}
        }
        Ok(())
    }

    fn pause(&mut self, _time: Duration) {}
}

/// With the codes of its problems.
fn detect(chips: &[&FakeChip], board: &str) -> (SuperIo<FakeChip>, Vec<String>) {
    let superio = SuperIo::detect(chips.iter().map(|chip| (*chip).clone()).collect(), board);
    let problems = codes(&superio);
    (superio, problems)
}

fn codes(superio: &SuperIo<FakeChip>) -> Vec<String> {
    superio.problems().into_iter().map(|problem| problem.code).collect()
}

fn near(a: Option<f32>, b: f32) -> bool {
    a.is_some_and(|a| (a - b).abs() < 0.5)
}

#[test]
fn a_nuvoton_chip_is_found_and_read_without_writing_to_its_monitor() {
    let chip = FakeChip::nct6798d();
    let (mut superio, problems) = detect(&[&chip], "");
    assert!(problems.is_empty(), "{problems:?}");
    let expected = ChipReading { name: "NCT6798D".into(), id: 0xD42B, revision: 0x2B, base_address: BASE, read_only: false };
    assert_eq!(superio.chips(), [expected]);
    assert!(!chip.bus.borrow().config_open, "left as it was found");

    let (temps, fans, problem) = superio.read();
    assert!(problem.is_none());
    assert_eq!(temps.iter().map(|t| (t.id.as_str(), t.temp_c)).collect::<Vec<_>>(), [("nct6798d/systin", 36.0)], "unconnected inputs are left out");
    assert_eq!(fans.len(), 7);
    assert!(fans.get(1).is_some_and(|f| f.id == "nct6798d/1" && f.label == "CPUFAN" && f.rpm == Some(1000) && near(f.duty_percent, 40.0) && f.controllable));
    assert_eq!(superio.backup().map(|b| b.len()).ok(), Some(7));
    assert!(chip.writes().is_empty(), "{:?}", chip.writes());
    assert!(!chip.bus.borrow().locked, "the bus is free again");
}

#[test]
fn a_nuvoton_fan_is_taken_over_and_given_back_exactly() -> HwResult<()> {
    let chip = FakeChip::nct6798d();
    let (mut superio, _) = detect(&[&chip], "");
    let before = chip.bus.borrow().registers.clone();
    let saved = superio.backup()?;
    superio.set_duty("nct6798d/1", 80)?;
    assert_eq!((chip.register(0x202), chip.register(0x209)), (0x03, 204), "manual, 80 %; the low nibble stays");
    assert_eq!(chip.register(0x102), 0x41, "the fan beside it is untouched");
    for fan in &saved {
        superio.restore(fan)?;
    }
    let changed: Vec<_> = before.iter().filter(|(register, value)| chip.register(**register) != **value).collect();
    assert!(changed.is_empty(), "{changed:?}");
    Ok(())
}

/// FanControl or the like still held the fans: what is saved is its speed, not
/// the BIOS's. It is saved all the same, but said.
#[test]
fn fans_that_already_stand_at_a_fixed_speed_are_said() -> HwResult<()> {
    let fixed = |chip: &FakeChip, registers: &[(u16, u8)]| {
        chip.bus.borrow_mut().registers.extend(registers.iter().copied());
        let (mut superio, before) = detect(&[chip], "");
        superio.read();
        superio.backup().map(|saved| (before.is_empty() && codes(&superio) == ["hardware.alreadyFixed"], saved.len()))
    };
    let turning = [(0x4B0, 0x2A), (0x4B1, 0x06)];
    let nuvoton = FakeChip::nct6798d();
    assert_eq!(fixed(&nuvoton, &turning)?, (false, 7), "the BIOS has them; the empty sockets beside them do not count");
    assert_eq!(fixed(&nuvoton, &[(0x202, 0x03), (0x209, 77)])?, (false, 7), "a BIOS may do that with one");
    assert_eq!(fixed(&nuvoton, &[(0x102, 0x01), (0x109, 77)])?, (true, 7));
    assert_eq!(fixed(&nuvoton, &[(0x109, 0xFF)])?, (false, 7), "full speed harms nobody");

    let paged = FakeChip::new(1, Kind::Nuvoton { paged: true }, 0xD592, &[(0x140, 0x04), (0x142, 0x04), (0xA00, 0b10), (0xA28, 77), (0xA29, 77)]);
    assert_eq!(fixed(&paged, &[])?, (false, 8));
    assert_eq!(fixed(&paged, &[(0xA00, 0b11)])?, (true, 8));

    let ite = FakeChip::it8689e();
    assert_eq!(fixed(&ite, &[(0x13, 0x77), (0x0E, 0xA3), (0x19, 0x02)])?, (false, 6), "one by itself, one fixed");
    assert_eq!(fixed(&ite, &[(0x15, 0x1C)])?, (true, 6));
    Ok(())
}

#[test]
fn a_monitor_the_bios_locked_again_is_opened_again() {
    let chip = FakeChip::nct6798d();
    let (mut superio, _) = detect(&[&chip], "");
    chip.bus.borrow_mut().config.insert(0x28, 0x50);
    let (temps, _, problem) = superio.read();
    assert!(problem.is_none() && temps.len() == 1);
    assert_eq!(chip.bus.borrow().config.get(&0x28), Some(&0x40), "only the lock bit");
}

#[test]
fn a_paged_chip_is_changed_only_inside_its_configuration_phase() -> HwResult<()> {
    let registers = [(0x100, 45), (0x101, 0x80), (0x140, 0x04), (0x141, 0xB0), (0x160, 128), (0xA00, 0b0000_0010), (0xA28, 77)];
    let chip = FakeChip::new(1, Kind::Nuvoton { paged: true }, 0xD592, &registers);
    let (mut superio, problems) = detect(&[&chip], "Micro-Star MAG B650 TOMAHAWK");
    assert!(problems.is_empty(), "{problems:?}");
    let (temps, fans, _) = superio.read();
    assert!(temps.first().is_some_and(|t| t.id == "nct6687d/cpu" && near(Some(t.temp_c), 45.5)));
    assert!(fans.first().is_some_and(|f| f.rpm == Some(1200) && near(f.duty_percent, 50.0)));
    assert!(fans.get(8).is_some_and(|f| !f.controllable), "counted only");

    let saved = superio.backup()?;
    assert!(chip.writes().is_empty());
    superio.set_duty("nct6687d/0", 100)?;
    assert_eq!(chip.writes(), [(0xA01, 0x80), (0xA00, 0b11), (0xA28, 255), (0xA01, 0x40)], "fan 1 keeps its bit");
    saved.first().map_or(Ok(()), |fan| superio.restore(fan))?;
    assert_eq!((chip.register(0xA00), chip.register(0xA28), chip.register(0xA01)), (0b10, 77, 0x40));
    Ok(())
}

#[test]
fn the_variant_nobody_tried_is_only_measured() {
    let chip = FakeChip::new(1, Kind::Nuvoton { paged: true }, 0xD592, &[(0x140, 0x04)]);
    let (mut superio, _) = detect(&[&chip], "Micro-Star International MAG B850 TOMAHAWK");
    let (_, fans, _) = superio.read();
    assert!(fans.iter().all(|fan| !fan.controllable) && superio.chips().iter().all(|c| c.read_only));
    assert!(matches!(superio.set_duty("nct6687d/0", 50), Err(HwError::ReadOnlyFan(_))));
    assert!(superio.backup().is_ok_and(|saved| saved.is_empty()) && chip.writes().is_empty());
}

#[test]
fn an_ite_chip_is_taken_over_and_given_back_exactly() -> HwResult<()> {
    let chip = FakeChip::it8689e();
    let before = chip.bus.borrow().registers.clone();
    let (mut superio, problems) = detect(&[&chip], "Gigabyte");
    assert!(problems.is_empty(), "{problems:?}");
    let (temps, fans, _) = superio.read();
    assert!(temps.iter().any(|t| t.id == "it8689e/temp1" && near(Some(t.temp_c), 41.0)));
    assert!(fans.first().is_some_and(|f| f.rpm == Some(1000) && f.duty_percent.is_none()), "automatic: the duty cannot be read");
    assert!(fans.get(1).is_some_and(|f| near(f.duty_percent, 50.0)));

    let saved = superio.backup()?;
    assert!(chip.writes().is_empty());
    superio.set_duty("it8689e/0", 60)?;
    assert_eq!((chip.register(0x13), chip.register(0x15), chip.register(0x63)), (0x75, 0x7F, 153));
    assert!(superio.read().1.first().is_some_and(|f| near(f.duty_percent, 60.0)));
    for fan in &saved {
        superio.restore(fan)?;
    }
    assert!(before.iter().all(|(register, value)| chip.register(*register) == *value));
    Ok(())
}

#[test]
fn an_older_ite_chip_has_seven_bits() -> HwResult<()> {
    let chip = FakeChip::new(0, Kind::Ite, 0x8720, &[(0x58, 0x90), (0x00, 0x13), (0x13, 0x77), (0x15, 0x80)]);
    let (mut superio, _) = detect(&[&chip], "");
    superio.set_duty("it8720f/0", 100)?;
    assert_eq!(chip.register(0x15), 0x7F);
    assert!(superio.read().1.first().is_some_and(|f| near(f.duty_percent, 100.0)));
    assert!(!chip.writes().iter().any(|(register, _)| *register == 0x63), "a register it does not have");
    Ok(())
}

#[test]
fn gigabytes_second_chip_is_only_measured() {
    let chip = FakeChip::new(1, Kind::Ite, 0x8695, &[(0x58, 0x90), (0x00, 0x10), (0x29, 38)]);
    let main = FakeChip::it8689e();
    let (mut superio, problems) = detect(&[&main, &chip], "Gigabyte");
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(superio.chips().iter().map(|c| (c.name.as_str(), c.read_only)).collect::<Vec<_>>(), [("IT8689E", false), ("IT87952E", true)]);
    assert!(superio.read().1.iter().filter(|f| f.id.starts_with("it87952e/")).all(|f| !f.controllable));
}

#[test]
fn an_unknown_chip_is_named_and_left_alone() {
    let chip = FakeChip::new(0, Kind::Nuvoton { paged: false }, 0xD806, &[(0x102, 0x41)]);
    let (mut superio, problems) = detect(&[&chip], "");
    assert!(problems == ["hardware.noController"]);
    assert!(superio.chips().first().is_some_and(|c| c.name == "Super IO D806" && c.id == 0xD806 && c.read_only));
    let (temps, fans, problem) = superio.read();
    assert!(temps.is_empty() && fans.is_empty() && problem.is_none());
    assert!(chip.writes().is_empty() && chip.bus.borrow().config.get(&0x28) == Some(&0x10));
}

#[test]
fn a_held_bus_is_an_error_and_not_a_wrong_reading() {
    let chip = FakeChip::nct6798d();
    let (mut superio, _) = detect(&[&chip], "");
    chip.bus.borrow_mut().busy = true;
    assert!(matches!(superio.read(), (temps, fans, Some(HwError::BusBusy)) if temps.is_empty() && fans.is_empty()), "never read yet");
    assert!(matches!(superio.set_duty("nct6798d/0", 50), Err(HwError::BusBusy)));
}

#[test]
fn a_held_bus_does_not_take_the_fans_off_the_list() {
    let chip = FakeChip::nct6798d();
    let (mut superio, _) = detect(&[&chip], "");
    let before = superio.read().1;
    chip.bus.borrow_mut().busy = true;
    let (temps, fans, problem) = superio.read();
    assert!(temps.is_empty() && matches!(problem, Some(HwError::BusBusy)));
    assert_eq!(fans.iter().map(|fan| (&fan.id, fan.duty_percent, fan.controllable)).collect::<Vec<_>>(), before.iter().map(|fan| (&fan.id, fan.duty_percent, fan.controllable)).collect::<Vec<_>>());
    assert!(fans.iter().all(|fan| fan.rpm.is_none()), "an old speed is no speed");
    chip.bus.borrow_mut().busy = false;
    assert_eq!(superio.read().1, before);
}

/// Another program held the bus in the moment the service started.
#[test]
fn a_chip_the_busy_bus_hid_is_found_later() -> HwResult<()> {
    let chip = FakeChip::nct6798d();
    let saved = detect(&[&chip], "").0.backup()?;
    chip.bus.borrow_mut().busy = true;
    let (mut superio, problems) = detect(&[&chip], "");
    assert_eq!(problems, ["hardware.busBusy"]);
    assert!(superio.read().1.is_empty() && codes(&superio) == ["hardware.busBusy"]);
    assert!(saved.iter().all(|fan| matches!(superio.restore(fan), Err(HwError::BusBusy))), "not \"no such fan\"");
    chip.bus.borrow_mut().busy = false;
    let (_, fans, problem) = superio.read();
    assert!(fans.len() == 7 && problem.is_none() && codes(&superio).is_empty(), "and nothing is said any more");
    saved.iter().try_for_each(|fan| superio.restore(fan))
}

/// Which of two equal chips has which id must not depend on who answers first,
/// and none is taken over while the backup would not hold them all.
#[test]
fn chips_get_their_ids_in_the_order_of_their_slots() {
    let first = FakeChip::nct6798d();
    let second = FakeChip { slot: 1, ..FakeChip::nct6798d() };
    second.bus.borrow_mut().registers.insert(0x490, 77);
    let of = |superio: &mut SuperIo<FakeChip>, chip: &str| {
        let id = format!("{chip}/systin");
        superio.read().0.into_iter().find(|temp| temp.id == id).map(|temp| temp.temp_c)
    };
    first.bus.borrow_mut().busy = true;
    let (mut superio, _) = detect(&[&first, &second], "");
    assert!(matches!(superio.backup(), Err(HwError::BusBusy)));
    first.bus.borrow_mut().busy = false;
    assert_eq!((of(&mut superio, "nct6798d"), of(&mut superio, "nct6798d-2")), (Some(36.0), Some(77.0)));
    assert!(superio.backup().is_ok_and(|saved| saved.len() == 14));
}

/// Not even its index port: that alone would move another program's
/// register selection.
#[test]
fn however_long_the_bus_is_held_the_chip_is_not_touched() -> HwResult<()> {
    let chip = FakeChip::nct6798d();
    let (mut superio, _) = detect(&[&chip], "");
    let saved = superio.backup()?;
    superio.set_duty("nct6798d/1", 80)?;
    let (registers, keys, index) = {
        let bus = chip.bus.borrow();
        (bus.registers.clone(), bus.keys.len(), bus.index)
    };
    let written = chip.writes().len();
    chip.bus.borrow_mut().busy = true;
    for _ in 0..20 {
        assert!(matches!(superio.set_duty("nct6798d/1", 20), Err(HwError::BusBusy)));
        assert!(saved.iter().all(|fan| matches!(superio.restore(fan), Err(HwError::BusBusy))));
        assert!(matches!(superio.backup(), Err(HwError::BusBusy)));
        assert!(matches!(superio.read(), (_, _, Some(HwError::BusBusy))));
    }
    {
        let bus = chip.bus.borrow();
        assert!(bus.registers == registers && bus.keys.len() == keys && bus.index == index && !bus.locked);
    }
    assert_eq!(chip.writes().len(), written);
    chip.bus.borrow_mut().busy = false;
    saved.iter().try_for_each(|fan| superio.restore(fan))?;
    assert_eq!(chip.register(0x209), 0x55, "given back once the bus is free");
    Ok(())
}

#[test]
fn a_backup_that_is_not_this_fans_is_refused() -> HwResult<()> {
    let chip = FakeChip::nct6798d();
    let (mut superio, _) = detect(&[&chip], "");
    let Some(good) = superio.backup()?.into_iter().next() else { return Err(HwError::NoController) };
    let other_chip = FanBackup { chip: 0xD451, ..good.clone() };
    let mut other_register = good.clone();
    other_register.registers.iter_mut().for_each(|s| s.register = 0x004F);
    let mut more_bits = good.clone();
    more_bits.registers.iter_mut().for_each(|s| s.mask = 0xFF);
    let fewer = FanBackup { registers: Vec::new(), ..good.clone() };
    for bad in [other_chip, other_register, more_bits, fewer] {
        assert!(matches!(superio.restore(&bad), Err(HwError::ForeignBackup)), "{bad:?}");
    }
    for fan in ["nct6798d/7", "nct6798d/x", "nct6798d", "it8689e/0"] {
        assert!(matches!(superio.restore(&FanBackup { fan: fan.into(), ..good.clone() }), Err(HwError::UnknownFan(_))), "{fan}");
    }
    assert!(chip.writes().is_empty());
    superio.restore(&good)
}

#[test]
fn percent_and_register_agree() {
    assert_eq!([0, 1, 50, 99, 100, 200].map(to_raw), [0, 3, 128, 252, 255, 255]);
    assert!((0..=100u8).all(|percent| (to_percent(to_raw(percent)) - f32::from(percent)).abs() < 0.5));
}
