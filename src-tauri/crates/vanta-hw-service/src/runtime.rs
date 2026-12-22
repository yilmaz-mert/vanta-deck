//! Carries out what the engine decides, and gives every fan back however this
//! ends: stop, shutdown, Ctrl+C, an error, a panic ([`Runtime`]'s `Drop`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

use crate::backend::HardwareBackend;
use crate::config::Config;
use crate::engine::tach::Tachometer;
use crate::engine::{Command, Engine};
use crate::error::{HwError, HwResult, ReportedError};
use crate::failsafe::{Boot, Failsafe};
use crate::files::{CALIBRATION_FILE, Files};
use crate::model::{FanId, Readings};
use crate::protocol::{Request, Response, Snapshot};

pub const TICK: Duration = Duration::from_secs(1);
/// Written again although nothing changed: sleep and other programs can undo a
/// setting without it showing in the duty.
const REFRESH_SECS: f32 = 30.0;
/// The chip's read-back may lag or round a little.
const DRIFT_PERCENT: f32 = 4.0;
const RELEASE_TRIES: usize = 5;
const RELEASE_PAUSE: Duration = Duration::from_millis(50);
/// After a tick that came much too late (sleep), the ramps do not jump.
const MAX_DT: f32 = 5.0;

pub enum Message {
    Ask(Request, SyncSender<Response>),
    Stop,
}

pub struct Runtime<B: HardwareBackend> {
    backend: B,
    files: Files,
    config: Config,
    engine: Engine,
    tach: Tachometer,
    failsafe: Failsafe,
    /// The fans taken from the BIOS.
    taken: BTreeMap<FanId, Applied>,
    readings: Readings,
    control_error: Option<ReportedError>,
    /// Why `config.json` was not used at the start; until a `reload_config`
    /// works the fans follow the BIOS profile.
    config_error: Option<ReportedError>,
}

#[derive(Debug, Clone, Copy)]
struct Applied {
    duty: u8,
    age: f32,
}

impl<B: HardwareBackend> Runtime<B> {
    /// Undoes what a killed service left behind, then reads the files.
    pub fn open(mut backend: B, files: Files, boot: Boot) -> HwResult<Self> {
        // First, and whatever `config.json` says: nothing may keep the fans
        // where a killed run left them. Tried again at every tick until it works.
        let mut failsafe = Failsafe::new(files.clone(), boot);
        let recovered = failsafe.recover(&mut backend);
        // A file that cannot be used (damaged, missing, or with a field of a
        // newer version) leaves every fan to the BIOS and is reported; failing
        // here instead would end in a restart loop of the service.
        let (config, config_error) = match files.read_config() {
            Ok(config) => (config, None),
            Err(err) => (Config::default(), Some(err.report())),
        };
        let engine = Engine::new(&config, files.read_data(CALIBRATION_FILE).unwrap_or_default())?;
        Ok(Self {
            backend,
            files,
            config,
            engine,
            tach: Tachometer::default(),
            failsafe,
            taken: BTreeMap::new(),
            readings: Readings::default(),
            control_error: recovered.err().map(|err| err.report()),
            config_error,
        })
    }

    /// Blocks until [`Message::Stop`] or until nobody can send one any more.
    pub fn run(&mut self, inbox: &Receiver<Message>) {
        let mut last = Instant::now();
        self.tick(TICK.as_secs_f32());
        let mut next = last + TICK;
        loop {
            match inbox.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(Message::Ask(request, answer)) => {
                    // The client may have gone meanwhile.
                    let _ = answer.try_send(self.handle(request));
                }
                Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            // Also between requests: a busy client must not starve the fans.
            let now = Instant::now();
            if now >= next {
                self.tick((now - last).as_secs_f32().min(MAX_DT));
                last = now;
                next = now + TICK;
            }
        }
        self.release_all();
    }

    pub fn tick(&mut self, dt: f32) {
        self.readings = self.backend.read();
        self.tach.settle(&mut self.readings, dt, |fan| self.engine.rpm_limit(fan));
        let commands = self.engine.tick(&self.readings, dt);
        // A fan that is really gone is given back too; one that only could not be
        // read is still in the readings.
        let gone: Vec<FanId> = self.taken.keys().filter(|id| !commands.contains_key(*id)).cloned().collect();
        let mut result = self.failsafe.recover(&mut self.backend);
        for id in gone {
            result = result.and(self.release(&id));
        }
        for (id, command) in commands {
            let done = match command {
                Command::Bios => self.release(&id),
                Command::Duty(duty) => self.apply(&id, duty, dt),
            };
            // The first reason is the useful one; the others are still tried.
            result = result.and(done);
        }
        if self.taken.is_empty() {
            result = result.and(self.failsafe.disarm());
        }
        self.control_error = result.err().map(|err| err.report());
        if self.engine.take_calibration_change() {
            let saved = self.files.write_data(CALIBRATION_FILE, self.engine.calibrations());
            self.control_error = self.control_error.take().or(saved.err().map(|err| err.report()));
        }
    }

    pub fn handle(&mut self, request: Request) -> Response {
        match self.carry_out(request) {
            Ok(()) => Response::Status { status: Box::new(self.snapshot()) },
            Err(err) => Response::Error { error: err.report() },
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            version: crate::VERSION.to_owned(),
            profile: self.engine.profile_id().to_owned(),
            readings: self.readings.clone(),
            engine: self.engine.status(),
            driver: self.backend.driver(),
            calibrations: self.engine.calibrations().clone(),
            // A fan that cannot be written to is the more urgent news.
            control_error: self.control_error.clone().or_else(|| self.config_error.clone()),
        }
    }

    /// Every fan back to the BIOS. Tries more than once: this is the last
    /// chance before the process is gone.
    pub fn release_all(&mut self) {
        for attempt in 0..RELEASE_TRIES {
            let fans: BTreeSet<FanId> = self.taken.keys().cloned().collect();
            for id in fans {
                // Stays in `taken` when it failed.
                let _ = self.release(&id);
            }
            if self.taken.is_empty() {
                // If this fails the next start restores once more: harmless.
                let _ = self.failsafe.disarm();
                return;
            }
            if attempt + 1 < RELEASE_TRIES {
                std::thread::sleep(RELEASE_PAUSE);
            }
        }
        // `bios-backup.json` still says `active`: the next start restores it.
    }

    fn carry_out(&mut self, request: Request) -> HwResult<()> {
        match request {
            Request::Status => Ok(()),
            Request::SetProfile { profile } => {
                self.engine.set_profile(self.config.profile(&profile)?);
                Ok(())
            }
            Request::IdentifyFan { fan } => self.engine.identify(&fan),
            Request::Calibrate { fans } => self.engine.calibrate(fans),
            Request::Boost { seconds } => {
                self.engine.boost(seconds);
                Ok(())
            }
            Request::ReloadConfig => {
                let config = self.files.read_config()?;
                self.engine.configure(&config)?;
                self.config = config;
                self.config_error = None;
                Ok(())
            }
        }
    }

    fn apply(&mut self, id: &str, duty: u8, dt: f32) -> HwResult<()> {
        if let Some(applied) = self.taken.get_mut(id) {
            applied.age += dt;
            let measured = self.readings.fan(id).and_then(|fan| fan.duty_percent);
            // Not readable: the chip decides by itself again.
            let drifted = measured.is_none_or(|measured| (measured - f32::from(applied.duty)).abs() > DRIFT_PERCENT);
            if applied.duty == duty && !drifted && applied.age < REFRESH_SECS {
                return Ok(());
            }
        }
        self.failsafe.arm(&mut self.backend)?;
        // What could not be given back is not taken.
        if self.failsafe.fan(id).is_none() {
            return Err(HwError::NoBackup(id.to_owned()));
        }
        // Noted before the write: one that fails half way must be undone too.
        self.taken.insert(id.to_owned(), Applied { duty, age: 0.0 });
        self.backend.set_duty(id, duty).inspect_err(|_| {
            if let Some(applied) = self.taken.get_mut(id) {
                applied.age = REFRESH_SECS;
            }
        })
    }

    fn release(&mut self, id: &str) -> HwResult<()> {
        if !self.taken.contains_key(id) {
            return Ok(());
        }
        if let Some(saved) = self.failsafe.fan(id) {
            self.backend.restore(saved)?;
        }
        self.taken.remove(id);
        Ok(())
    }
}

impl<B: HardwareBackend> Drop for Runtime<B> {
    fn drop(&mut self) {
        self.release_all();
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::mpsc::{channel, sync_channel};

    use super::*;
    use crate::backend::mock::MockBackend;
    use crate::failsafe::BiosBackup;
    use crate::files::tests::TempDir;
    use crate::files::{BIOS_BACKUP_FILE, CONFIG_FILE};
    use crate::model::{CpuReading, DriverStatus};
    use crate::superio::SuperIo;
    use crate::superio::tests::FakeChip;

    const BOOT: Boot = Boot { time: 1_700_000_000, id: Some(176) };
    const FANS: [&str; 2] = ["a/0", "a/1"];

    struct World {
        dir: TempDir,
        backend: MockBackend,
    }

    impl World {
        fn new(name: &str, config: &str) -> HwResult<Self> {
            let dir = TempDir::new(name).map_err(HwError::ReadConfig)?;
            let world = Self { dir, backend: MockBackend::with_fans(&FANS) };
            world.write_config(config)?;
            Ok(world)
        }

        fn write_config(&self, config: &str) -> HwResult<()> {
            std::fs::write(self.dir.0.join(CONFIG_FILE), config).map_err(HwError::ReadConfig)
        }

        fn open(&self) -> HwResult<Runtime<MockBackend>> {
            Runtime::open(self.backend.clone(), self.dir.files(), BOOT)
        }

        fn all_bios(&self) -> bool {
            FANS.iter().all(|fan| self.backend.is_bios(fan))
        }

        fn active(&self) -> Option<bool> {
            self.dir.files().read_data::<BiosBackup>(BIOS_BACKUP_FILE).map(|backup| backup.active)
        }
    }

    /// The registers' own code on a chip made of numbers.
    struct Board {
        chip: FakeChip,
        io: SuperIo<FakeChip>,
        /// Another program holds the bus in the moment of the next reading.
        held_once: std::rc::Rc<std::cell::Cell<bool>>,
    }

    impl Board {
        fn new(chip: &FakeChip) -> Self {
            Self { chip: chip.clone(), io: SuperIo::detect(vec![chip.clone()], ""), held_once: Default::default() }
        }
    }

    impl HardwareBackend for Board {
        fn read(&mut self) -> Readings {
            let held = self.held_once.take();
            self.chip.bus.borrow_mut().busy |= held;
            let fans = self.io.read().1;
            self.chip.bus.borrow_mut().busy &= !held;
            Readings { cpu: CpuReading { temp_c: Some(50.0), ..CpuReading::default() }, fans, ..Readings::default() }
        }

        fn driver(&self) -> DriverStatus {
            DriverStatus { connected: true, problems: self.io.problems() }
        }

        fn backup(&mut self) -> HwResult<Vec<crate::failsafe::FanBackup>> {
            self.io.backup()
        }

        fn set_duty(&mut self, fan: &str, duty: u8) -> HwResult<()> {
            self.io.set_duty(fan, duty)
        }

        fn restore(&mut self, fan: &crate::failsafe::FanBackup) -> HwResult<()> {
            self.io.restore(fan)
        }
    }

    const MAX_PROFILE: &str = r#"{ "activeProfile": "max" }"#;

    fn ticks<B: HardwareBackend>(runtime: &mut Runtime<B>, count: usize) {
        for _ in 0..count {
            runtime.tick(1.0);
        }
    }

    #[test]
    fn the_bios_profile_writes_no_register_and_no_backup() -> HwResult<()> {
        let world = World::new("bios", "{}")?;
        let mut runtime = world.open()?;
        ticks(&mut runtime, 5);
        assert!(world.backend.writes().is_empty() && world.active().is_none());
        Ok(())
    }

    #[test]
    fn the_backup_is_there_before_the_first_write_and_fans_are_the_bioss_after_the_end() -> HwResult<()> {
        let world = World::new("end", MAX_PROFILE)?;
        let mut runtime = world.open()?;
        ticks(&mut runtime, 3);
        assert_eq!((world.backend.duty("a/0"), world.backend.duty("a/1"), world.active()), (Some(100), Some(100), Some(true)));
        drop(runtime);
        assert!(world.all_bios());
        assert_eq!(world.active(), Some(false));
        Ok(())
    }

    #[test]
    fn without_a_backup_file_the_bios_keeps_its_fans() -> HwResult<()> {
        let world = World::new("no-backup", MAX_PROFILE)?;
        let files = Files::new(world.dir.0.join(CONFIG_FILE), world.dir.0.join("missing"));
        let mut runtime = Runtime::open(world.backend.clone(), files, BOOT)?;
        ticks(&mut runtime, 3);
        assert!(world.backend.writes().is_empty());
        assert_eq!(runtime.snapshot().control_error.map(|e| e.code), Some("hardware.fileNotSaved".into()));
        Ok(())
    }

    /// A killed older version's backup, put back by one that knows more sockets.
    #[test]
    fn a_socket_without_a_backup_is_never_written_to() -> HwResult<()> {
        let world = World::new("half-backup", MAX_PROFILE)?;
        let mut one = MockBackend::with_fans(&["a/0"]);
        Failsafe::new(world.dir.files(), BOOT).arm(&mut one)?;
        let mut runtime = world.open()?;
        ticks(&mut runtime, 3);
        assert_eq!(world.backend.duty("a/0"), Some(100));
        assert!(world.backend.is_bios("a/1") && world.backend.writes().iter().all(|(fan, _)| fan == "a/0"));
        assert_eq!(runtime.snapshot().control_error.map(|e| e.code), Some("hardware.noBackup".into()));
        Ok(())
    }

    /// "Off" in the app, on a socket whose counter then shows noise.
    #[test]
    fn a_stopped_fan_shows_standstill_whatever_its_counter_says() -> HwResult<()> {
        let world = World::new(
            "noise",
            r#"{ "activeProfile": "mine", "profiles": [{ "id": "mine", "others": { "mode": { "kind": "fixed", "duty": 0 }, "rampDown": 100 } }] }"#,
        )?;
        let mut runtime = world.open()?;
        ticks(&mut runtime, 3);
        assert_eq!((world.backend.duty("a/0"), runtime.snapshot().readings.fan("a/0").and_then(|fan| fan.rpm)), (Some(0), Some(0)));
        for rpm in [None, Some(0), Some(9_800), None, Some(4_100), Some(0)] {
            world.backend.set_rpm("a/0", rpm);
            runtime.tick(1.0);
            assert_eq!(runtime.snapshot().readings.fan("a/0").and_then(|fan| fan.rpm), Some(0), "{rpm:?}");
        }
        assert!(runtime.snapshot().engine.warnings.is_empty(), "it was told to stand still");
        Ok(())
    }

    #[test]
    fn a_panic_gives_the_fans_back() -> HwResult<()> {
        let world = World::new("panic", MAX_PROFILE)?;
        let mut runtime = world.open()?;
        ticks(&mut runtime, 2);
        assert!(!world.all_bios());
        world.backend.panic_at_next_read();
        let ended = catch_unwind(AssertUnwindSafe(move || runtime.tick(1.0)));
        assert!(ended.is_err());
        assert!(world.all_bios());
        assert_eq!(world.active(), Some(false));
        Ok(())
    }

    #[test]
    fn a_bus_that_is_busy_at_the_end_is_tried_again() -> HwResult<()> {
        let world = World::new("busy-end", MAX_PROFILE)?;
        let mut runtime = world.open()?;
        ticks(&mut runtime, 2);
        world.backend.fail(true);
        let backend = world.backend.clone();
        let later = std::thread::spawn(move || {
            std::thread::sleep(RELEASE_PAUSE * 2);
            backend.fail(false);
        });
        drop(runtime);
        assert!(later.join().is_ok() && world.all_bios());
        Ok(())
    }

    #[test]
    fn what_could_not_be_given_back_is_restored_by_the_next_start() -> HwResult<()> {
        let world = World::new("killed", MAX_PROFILE)?;
        let mut runtime = world.open()?;
        ticks(&mut runtime, 2);
        world.backend.fail(true);
        drop(runtime);
        assert_eq!(world.active(), Some(true));
        world.backend.fail(false);
        world.write_config("{}")?;
        let runtime = world.open()?;
        assert!(world.all_bios());
        assert_eq!(world.active(), Some(false));
        drop(runtime);
        Ok(())
    }

    /// The old start read `config.json` first and failed on it, so a killed
    /// run's fans stayed where it had left them.
    #[test]
    fn a_killed_runs_fans_go_back_even_when_the_config_cannot_be_used() -> HwResult<()> {
        let cases = [
            (Some("{ broken"), "hardware.configInvalid"),
            // Written by a newer Vanta Deck.
            (Some(r#"{ "activeProfile": "max", "fanCurveSmoothing": 2 }"#), "hardware.configInvalid"),
            (None, "hardware.configUnreadable"),
        ];
        for (config, code) in cases {
            let world = World::new("bad-config", MAX_PROFILE)?;
            let mut runtime = world.open()?;
            ticks(&mut runtime, 2);
            world.backend.fail(true);
            drop(runtime);
            assert_eq!((world.backend.duty("a/0"), world.active()), (Some(100), Some(true)), "killed while it had them");
            world.backend.fail(false);
            match config {
                Some(text) => world.write_config(text)?,
                None => std::fs::remove_file(world.dir.0.join(CONFIG_FILE)).map_err(HwError::ReadConfig)?,
            }

            let mut runtime = world.open()?;
            assert!(world.all_bios(), "{code}");
            assert_eq!(world.active(), Some(false));
            let written = world.backend.writes().len();
            ticks(&mut runtime, 5);
            assert!(world.all_bios() && world.backend.writes().len() == written, "the BIOS keeps them: {code}");
            let status = runtime.snapshot();
            assert_eq!((status.profile.as_str(), status.control_error.map(|e| e.code)), ("bios", Some(code.to_owned())));

            world.write_config(MAX_PROFILE)?;
            assert!(runtime.handle(Request::ReloadConfig).into_result().is_ok_and(|s| s.control_error.is_none()));
            ticks(&mut runtime, 2);
            assert_eq!((world.backend.duty("a/0"), runtime.snapshot().control_error), (Some(100), None), "a good file takes over");
        }
        Ok(())
    }

    #[test]
    fn a_steady_fan_is_not_written_every_second_but_put_right_when_disturbed() -> HwResult<()> {
        let world = World::new("drift", MAX_PROFILE)?;
        let mut runtime = world.open()?;
        ticks(&mut runtime, 3);
        let written = world.backend.writes().len();
        ticks(&mut runtime, 10);
        assert_eq!(world.backend.writes().len(), written);
        world.backend.disturb("a/0", None);
        runtime.tick(1.0);
        assert_eq!(world.backend.duty("a/0"), Some(100));
        ticks(&mut runtime, 31);
        assert!(world.backend.writes().len() >= written + 3, "and once in a while anyway");
        Ok(())
    }

    #[test]
    fn a_failed_write_is_reported_and_tried_again() -> HwResult<()> {
        let world = World::new("write-fails", MAX_PROFILE)?;
        let mut runtime = world.open()?;
        world.backend.fail(true);
        ticks(&mut runtime, 2);
        assert_eq!(runtime.snapshot().control_error.map(|e| e.code), Some("hardware.busBusy".into()));
        world.backend.fail(false);
        ticks(&mut runtime, 1);
        assert_eq!((world.backend.duty("a/0"), runtime.snapshot().control_error), (Some(100), None));
        Ok(())
    }

    /// Nuvoton's second fan: the high nibble of 0x202 is 0 while it is ours.
    #[test]
    fn a_bus_that_is_busy_for_a_moment_does_not_give_the_fans_back() -> HwResult<()> {
        let world = World::new("busy-moment", MAX_PROFILE)?;
        let chip = FakeChip::nct6798d();
        let board = Board::new(&chip);
        let held_once = std::rc::Rc::clone(&board.held_once);
        let mut runtime = Runtime::open(board, world.dir.files(), BOOT)?;
        ticks(&mut runtime, 3);
        assert_eq!((chip.register(0x202), chip.register(0x209), world.active()), (0x03, 255, Some(true)));
        held_once.set(true);
        ticks(&mut runtime, 1);
        assert_eq!((chip.register(0x202), chip.register(0x209), world.active()), (0x03, 255, Some(true)), "as it was left");
        assert_eq!(runtime.snapshot().readings.fans.len(), 7);
        assert!(runtime.handle(Request::IdentifyFan { fan: "nct6798d/1".into() }).into_result().is_ok(), "it still knows its fans");
        drop(runtime);
        assert_eq!((chip.register(0x202), chip.register(0x209)), (0x43, 0x55));
        Ok(())
    }

    #[test]
    fn a_killed_runs_fans_go_back_also_when_the_bus_was_busy_at_the_start() -> HwResult<()> {
        let world = World::new("busy-start", MAX_PROFILE)?;
        let chip = FakeChip::nct6798d();
        let mut killed = Runtime::open(Board::new(&chip), world.dir.files(), BOOT)?;
        ticks(&mut killed, 2);
        chip.bus.borrow_mut().busy = true;
        drop(killed);
        assert_eq!((chip.register(0x202), world.active()), (0x03, Some(true)));

        world.write_config("{}")?;
        let mut runtime = Runtime::open(Board::new(&chip), world.dir.files(), BOOT)?;
        ticks(&mut runtime, 1);
        assert_eq!(runtime.snapshot().control_error.map(|e| e.code), Some("hardware.busBusy".into()));
        chip.bus.borrow_mut().busy = false;
        ticks(&mut runtime, 1);
        assert_eq!((chip.register(0x202), chip.register(0x209), world.active()), (0x43, 0x55, Some(false)));
        assert_eq!((runtime.snapshot().readings.fans.len(), runtime.snapshot().control_error), (7, None));
        Ok(())
    }

    #[test]
    fn critical_temperature_reaches_the_fans_within_a_tick() -> HwResult<()> {
        let world = World::new("critical", r#"{ "activeProfile": "silent" }"#)?;
        let mut runtime = world.open()?;
        ticks(&mut runtime, 10);
        assert!(world.backend.duty("a/0").is_some_and(|duty| duty < 50));
        world.backend.set_temps(Some(50.0), Some(91.0));
        runtime.tick(1.0);
        assert_eq!((world.backend.duty("a/0"), world.backend.duty("a/1")), (Some(100), Some(100)));
        Ok(())
    }

    #[test]
    fn requests_change_what_the_fans_do() -> HwResult<()> {
        let world = World::new("requests", MAX_PROFILE)?;
        let mut runtime = world.open()?;
        ticks(&mut runtime, 2);
        let ask = |runtime: &mut Runtime<MockBackend>, request: Request| runtime.handle(request).into_result().map_err(|e| e.code);

        assert_eq!(ask(&mut runtime, Request::Status).map(|s| (s.profile, s.readings.fans.len())), Ok(("max".into(), 2)));
        assert!(ask(&mut runtime, Request::SetProfile { profile: "gaming".into() }).is_ok());
        ticks(&mut runtime, 2);
        assert!(!world.all_bios());
        assert_eq!(ask(&mut runtime, Request::SetProfile { profile: "x".into() }).map(|_| ()), Err("hardware.unknownProfile".into()));
        assert_eq!(ask(&mut runtime, Request::IdentifyFan { fan: "x/0".into() }).map(|_| ()), Err("hardware.unknownFan".into()));

        world.write_config("{ broken")?;
        assert_eq!(ask(&mut runtime, Request::ReloadConfig).map(|_| ()), Err("hardware.configInvalid".into()));
        assert_eq!(runtime.snapshot().profile, "gaming", "goes on with what it had");
        world.write_config(MAX_PROFILE)?;
        assert_eq!(ask(&mut runtime, Request::ReloadConfig).map(|s| s.profile), Ok("max".into()));
        world.write_config("{}")?;
        assert_eq!(ask(&mut runtime, Request::ReloadConfig).map(|s| s.profile), Ok("bios".into()));
        runtime.tick(1.0);
        assert!(world.all_bios());
        Ok(())
    }

    #[test]
    fn calibration_results_survive_a_restart() -> HwResult<()> {
        let world = World::new("calibration", "{}")?;
        let mut runtime = world.open()?;
        runtime.tick(1.0);
        assert!(runtime.handle(Request::Calibrate { fans: vec!["a/0".into()] }).into_result().is_ok());
        ticks(&mut runtime, 80);
        let found = runtime.snapshot().calibrations;
        assert!(found.get("a/0").is_some_and(|c| c.connected && c.max_rpm == 1500 && c.min_spin_duty == 20), "{found:?}");
        assert!(world.all_bios(), "given back afterwards");
        drop(runtime);
        assert_eq!(world.open()?.snapshot().calibrations, found);
        Ok(())
    }

    /// Also after the tachometer has given up its last speed.
    #[test]
    fn a_calibration_is_not_spoilt_by_a_busy_bus() -> HwResult<()> {
        let world = World::new("calibration-busy", "{}")?;
        let mut runtime = world.open()?;
        runtime.tick(1.0);
        assert!(runtime.handle(Request::Calibrate { fans: vec!["a/0".into()] }).into_result().is_ok());
        for second in 1..=200 {
            world.backend.hold_bus(second % 12 >= 7);
            runtime.tick(1.0);
        }
        let found = runtime.snapshot().calibrations;
        assert!(found.get("a/0").is_some_and(|c| c.connected && c.max_rpm == 1500 && c.min_spin_duty == 20 && c.start_duty == 20), "{found:?}");
        Ok(())
    }

    /// Never three good seconds in a row: no step can be judged. Whenever this
    /// begins, the fan must not be left at the step's duty.
    #[test]
    fn a_calibration_on_a_bus_that_is_busy_again_and_again_ends() -> HwResult<()> {
        for (config, after) in [("{}", None), (MAX_PROFILE, Some(100))] {
            for (every, from) in [2, 3].into_iter().flat_map(|every| (1..=45).step_by(4).map(move |from| (every, from))) {
                let world = World::new("calibration-choppy", config)?;
                let mut runtime = world.open()?;
                runtime.tick(1.0);
                assert!(runtime.handle(Request::Calibrate { fans: FANS.map(Into::into).into() }).into_result().is_ok());
                for second in 1..=from + 40 {
                    let busy = second >= from && second % every == 0;
                    world.backend.hold_bus(busy);
                    world.backend.fail(busy);
                    runtime.tick(1.0);
                }
                assert_eq!(runtime.snapshot().engine.calibration, None, "busy every {every} seconds from {from} on");
                assert_eq!(FANS.map(|fan| world.backend.duty(fan)), [after; 2], "busy every {every} seconds from {from} on");
            }
        }
        Ok(())
    }

    #[test]
    fn the_loop_answers_and_ends_with_the_fans_given_back() -> HwResult<()> {
        let world = World::new("loop", MAX_PROFILE)?;
        let mut runtime = world.open()?;
        let (inbox, messages) = channel();
        let asking = std::thread::spawn(move || {
            let (answer, answered) = sync_channel(1);
            let sent = inbox.send(Message::Ask(Request::Status, answer)).is_ok();
            let response = answered.recv_timeout(Duration::from_secs(5)).ok();
            let _ = inbox.send(Message::Stop);
            sent && matches!(response, Some(Response::Status { .. }))
        });
        runtime.run(&messages);
        assert!(asking.join().is_ok_and(|ok| ok) && world.all_bios());
        assert!(!world.backend.writes().is_empty());
        Ok(())
    }
}
