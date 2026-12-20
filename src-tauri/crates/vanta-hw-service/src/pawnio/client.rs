//! Loads a module and calls its functions; puts them behind the library's
//! port traits.

#![forbid(unsafe_code)]

use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::path::Path;
use std::time::Duration;

use sha2::{Digest, Sha256};
use vanta_hw_service::cpu::CpuPort;
use vanta_hw_service::error::{HwError, HwResult};
use vanta_hw_service::pins::{PinnedFile, Pins};
use vanta_hw_service::superio::LpcPort;

use super::ffi::{NamedMutex, device_io_control};

/// The name the driver gave its device; the second is its older link.
const DEVICES: [&str; 2] = [r"\\?\GLOBALROOT\Device\PawnIO", r"\\.\PawnIO"];
const LOAD_BINARY: u32 = 0xA1B2_2084;
const EXECUTE: u32 = 0xA1B2_2104;
/// A function's name, padded with zeros, in front of its arguments.
const NAME_BYTES: usize = 32;

/// Names every monitoring program uses for the same two buses.
const ISA_BUS: &str = r"Global\Access_ISABUS.HTP.Method";
const PCI_BUS: &str = r"Global\Access_PCI";
const LOCK_TIMEOUT: Duration = Duration::from_millis(500);
/// Whoever holds a bus through this many tries in a row is stuck: from then on
/// it is asked only briefly, so that a tick (and giving the fans back at the
/// end) does not take seconds. The chip is still never touched without the
/// bus: another program's index and data writes in between would put values
/// into the wrong registers.
const STUCK_AFTER: u32 = 5;
const STUCK_TIMEOUT: Duration = Duration::from_millis(100);

/// One module in the driver; gone with its handle.
pub struct Module {
    device: File,
}

impl Module {
    pub fn load(folder: &Path, pins: &Pins, name: &str) -> HwResult<Self> {
        let program = read_pinned(folder, pins.module(name)?)?;
        let device = open_device()?;
        device_io_control(&device, LOAD_BINARY, &program, &mut [])
            .map_err(|err| HwError::ModuleRejected(name.to_owned(), err.to_string()))?;
        Ok(Self { device })
    }

    fn execute<const N: usize>(&self, function: &str, arguments: &[u64]) -> HwResult<[u64; N]> {
        let mut input = vec![0u8; NAME_BYTES];
        // One byte less: the name ends with a zero.
        for (to, from) in input.iter_mut().take(NAME_BYTES - 1).zip(function.bytes()) {
            *to = from;
        }
        input.extend(arguments.iter().flat_map(|argument| argument.to_le_bytes()));
        let mut output = vec![0u8; N * size_of::<u64>()];
        let written = device_io_control(&self.device, EXECUTE, &input, &mut output).map_err(|err| HwError::Driver(format!("{function}: {err}")))?;
        if written < output.len() {
            return Err(HwError::Driver(format!("{function}: {written} bayt")));
        }
        let mut values = [0u64; N];
        for (value, bytes) in values.iter_mut().zip(output.as_chunks().0) {
            *value = u64::from_le_bytes(*bytes);
        }
        Ok(values)
    }
}

fn open_device() -> HwResult<File> {
    let mut missing = HwError::DriverMissing;
    for path in DEVICES {
        match OpenOptions::new().read(true).write(true).open(path) {
            Ok(device) => return Ok(device),
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) if err.kind() == io::ErrorKind::PermissionDenied => return Err(HwError::NotElevated),
            Err(err) => missing = HwError::DriverOpen(err.to_string()),
        }
    }
    Err(missing)
}

fn read_pinned(folder: &Path, pinned: &PinnedFile) -> HwResult<Vec<u8>> {
    let missing = |_| HwError::ModuleMissing(pinned.name.clone());
    let mut bytes = Vec::new();
    File::open(folder.join(&pinned.name)).map_err(missing)?.take(pinned.size + 1).read_to_end(&mut bytes).map_err(missing)?;
    let hash: String = Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02x}")).collect();
    if bytes.len() as u64 == pinned.size && hash == pinned.sha256 { Ok(bytes) } else { Err(HwError::ModuleHash(pinned.name.clone())) }
}

/// What [`Bus`] needs of the named mutex; the tests put in one that is held by
/// someone else.
trait Gate {
    /// `false`: someone else held it all the time.
    fn wait(&self, timeout: Duration) -> io::Result<bool>;
    fn release(&self);
}

impl Gate for NamedMutex {
    fn wait(&self, timeout: Duration) -> io::Result<bool> {
        self.lock(timeout)
    }

    fn release(&self) {
        self.unlock();
    }
}

/// A shared bus.
struct Bus<G: Gate = NamedMutex> {
    gate: G,
    held: bool,
    /// Tries in a row that someone else won.
    refused: u32,
}

impl Bus {
    fn open(name: &str) -> HwResult<Self> {
        let mutex = NamedMutex::open(name).map_err(|err| HwError::Driver(format!("{name}: {err}")))?;
        Ok(Self::with(mutex))
    }
}

impl<G: Gate> Bus<G> {
    fn with(gate: G) -> Self {
        Self { gate, held: false, refused: 0 }
    }

    /// `Ok` only while the bus is ours. Otherwise the caller does not talk to
    /// the chip: the fans keep what they have and the next tick tries again
    /// (`hardware.busBusy` in the status meanwhile).
    fn lock(&mut self) -> HwResult<()> {
        let patience = if self.refused >= STUCK_AFTER { STUCK_TIMEOUT } else { LOCK_TIMEOUT };
        self.held = self.gate.wait(patience).map_err(|err| HwError::Driver(err.to_string()))?;
        self.refused = if self.held { 0 } else { self.refused.saturating_add(1) };
        if self.held { Ok(()) } else { Err(HwError::BusBusy) }
    }

    fn unlock(&mut self) {
        if std::mem::take(&mut self.held) {
            self.gate.release();
        }
    }
}

/// `LpcIO.bin` at one of its two slots.
pub struct LpcModule {
    module: Module,
    slot: u8,
    bus: Bus,
}

impl LpcModule {
    pub fn open(folder: &Path, pins: &Pins, slot: u8) -> HwResult<Self> {
        let module = Module::load(folder, pins, "LpcIO.bin")?;
        module.execute::<0>("ioctl_select_slot", &[slot.into()])?;
        Ok(Self { module, slot, bus: Bus::open(ISA_BUS)? })
    }

    fn byte(&self, function: &str, address: u64) -> HwResult<u8> {
        let [value] = self.module.execute(function, &[address])?;
        Ok(value.to_le_bytes()[0])
    }
}

impl LpcPort for LpcModule {
    fn slot(&self) -> u8 {
        self.slot
    }

    fn lock(&mut self) -> HwResult<()> {
        self.bus.lock()
    }

    fn unlock(&mut self) {
        self.bus.unlock();
    }

    fn find_bars(&mut self) -> HwResult<()> {
        self.module.execute::<0>("ioctl_find_bars", &[]).map(|_| ())
    }

    fn inb(&mut self, port: u16) -> HwResult<u8> {
        self.byte("ioctl_pio_inb", port.into())
    }

    fn outb(&mut self, port: u16, value: u8) -> HwResult<()> {
        self.module.execute::<0>("ioctl_pio_outb", &[port.into(), value.into()]).map(|_| ())
    }

    fn config_inb(&mut self, register: u8) -> HwResult<u8> {
        self.byte("ioctl_superio_inb", register.into())
    }

    fn config_outb(&mut self, register: u8, value: u8) -> HwResult<()> {
        self.module.execute::<0>("ioctl_superio_outb", &[register.into(), value.into()]).map(|_| ())
    }
}

/// `AMDFamily17.bin` or `IntelMSR.bin`.
pub struct CpuModule {
    module: Module,
    bus: Bus,
}

impl CpuModule {
    pub fn open(folder: &Path, pins: &Pins, name: &str) -> HwResult<Self> {
        Ok(Self { module: Module::load(folder, pins, name)?, bus: Bus::open(PCI_BUS)? })
    }
}

impl CpuPort for CpuModule {
    fn read_msr(&mut self, register: u32) -> HwResult<u64> {
        let [value] = self.module.execute("ioctl_read_msr", &[register.into()])?;
        Ok(value)
    }

    /// Goes through an index and a data register in PCI space.
    fn read_smn(&mut self, address: u32) -> HwResult<u32> {
        self.bus.lock()?;
        let value = self.module.execute("ioctl_read_smn", &[address.into()]);
        self.bus.unlock();
        #[expect(clippy::cast_possible_truncation, reason = "a 32-bit register")]
        value.map(|[value]: [u64; 1]| value as u32)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::fs;

    use vanta_hw_service::pins::pins;

    use super::*;

    /// A mutex another program holds while `taken` is set.
    #[derive(Default)]
    struct OtherProgram {
        taken: Cell<bool>,
        ours: Cell<bool>,
        waits: RefCell<Vec<Duration>>,
        releases: Cell<u32>,
    }

    impl Gate for &OtherProgram {
        fn wait(&self, timeout: Duration) -> io::Result<bool> {
            self.waits.borrow_mut().push(timeout);
            let free = !self.taken.get();
            self.ours.set(free);
            Ok(free)
        }

        fn release(&self) {
            self.releases.set(self.releases.get() + 1);
            self.ours.set(false);
        }
    }

    /// The old bus gave up waiting after five tries and talked to the chip
    /// anyway, between another program's index and data writes.
    #[test]
    fn a_bus_someone_else_holds_is_never_used_however_long_it_lasts() {
        let other = OtherProgram { taken: Cell::new(true), ..OtherProgram::default() };
        let mut bus = Bus::with(&other);
        for _ in 0..50 {
            assert!(matches!(bus.lock(), Err(HwError::BusBusy)));
            assert!(!bus.held && !other.ours.get());
            bus.unlock();
        }
        assert_eq!(other.releases.get(), 0, "what is not ours is not released");
        let waits = other.waits.borrow().clone();
        assert_eq!(waits.len(), 50);
        assert!(waits.iter().take(5).all(|wait| *wait == LOCK_TIMEOUT));
        assert!(waits.iter().skip(5).all(|wait| *wait == STUCK_TIMEOUT), "a stuck bus is asked briefly");

        other.taken.set(false);
        assert!(bus.lock().is_ok() && bus.held && other.ours.get());
        bus.unlock();
        assert_eq!((other.releases.get(), other.ours.get()), (1, false));
        assert!(bus.lock().is_ok());
        assert_eq!(other.waits.borrow().last(), Some(&LOCK_TIMEOUT), "patient again once it was free");
    }

    /// Never opens the driver: the file is refused before that.
    #[test]
    fn only_the_pinned_file_reaches_the_driver() -> io::Result<()> {
        let folder = std::env::temp_dir().join(format!("vanta-hw-modules-{}", std::process::id()));
        fs::create_dir_all(&folder)?;
        let pins = pins().map_err(io::Error::other)?;
        assert!(matches!(Module::load(&folder, &pins, "LpcIO.bin"), Err(HwError::ModuleMissing(_))));
        assert!(matches!(Module::load(&folder, &pins, "RyzenSMU.bin"), Err(HwError::ModuleMissing(_))), "not on the list");
        let size = pins.module("LpcIO.bin").map_err(io::Error::other)?.size;
        for bytes in [vec![], vec![0; usize::try_from(size).unwrap_or(0)], vec![0; 100_000]] {
            fs::write(folder.join("LpcIO.bin"), bytes)?;
            assert!(matches!(Module::load(&folder, &pins, "LpcIO.bin"), Err(HwError::ModuleHash(_))));
        }
        fs::remove_dir_all(&folder)
    }
}
