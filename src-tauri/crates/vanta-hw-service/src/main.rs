//! `vanta-hw-service.exe`
//! - `--service --config <path> --data <folder> --user <SID>`: the Windows
//!   service `VantaDeckHw` (only the service control manager starts it);
//! - `--console --config <path>`: the same in a console, until Ctrl+C;
//! - `--probe`: reads everything once and prints it as JSON. **Never writes a
//!   fan register**: it only calls [`HardwareBackend::read`];
//! - `--validate-config <path>`: checks a config without opening a driver.
//!
//! `--modules <folder>`: where PawnIO's `.bin` files are (default: beside this
//! program). Their hashes are checked wherever they come from.

mod machine;
mod pawnio;
mod pipe;
mod service;

use std::fmt::Display;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::channel;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use winreg::RegKey;
use winreg::enums::HKEY_LOCAL_MACHINE;
use vanta_hw_service::backend::HardwareBackend;
use vanta_hw_service::driverless::boot_time;
use vanta_hw_service::error::{HwError, HwResult};
use vanta_hw_service::failsafe::Boot;
use vanta_hw_service::files::Files;
use vanta_hw_service::model::{DriverStatus, Readings};
use vanta_hw_service::protocol::PIPE_NAME;
use vanta_hw_service::runtime::{Message, Runtime};

use machine::Machine;

const USAGE: &str = "\
Kullanım:
  vanta-hw-service --probe                      donanımı salt-okunur oku, JSON yaz (anakart için yönetici)
  vanta-hw-service --console --config <yol>     konsolda çalıştır (yönetici), Ctrl+C ile fanlar BIOS'a döner
  vanta-hw-service --validate-config <yol>      yapılandırmayı sürücü açmadan doğrula
  vanta-hw-service --service --config <yol> --data <klasör> --user <SID>
                                                Windows servisi (VantaDeckHw); yalnızca Windows başlatır
İsteğe bağlı: --modules <klasör>  PawnIO modüllerinin klasörü (varsayılan: programın klasörü)";

#[derive(Debug, PartialEq, Eq)]
enum Mode {
    Service(Options),
    Console(Options),
    Probe { modules: Option<PathBuf> },
    Validate(PathBuf),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    config: PathBuf,
    /// Where the service writes; the config's folder in a console.
    data: Option<PathBuf>,
    modules: Option<PathBuf>,
    /// The SID that may use the pipe besides administrators.
    user: Option<String>,
}

impl Options {
    fn files(&self) -> Files {
        let beside = self.config.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."));
        Files::new(&self.config, self.data.as_deref().unwrap_or(beside))
    }
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let Some(mode) = parse(&arguments) else {
        say(USAGE);
        return ExitCode::from(2);
    };
    let result = match mode {
        Mode::Service(options) => service::dispatch(options),
        Mode::Console(options) => console(&options),
        Mode::Probe { modules } => probe(modules.as_deref()),
        Mode::Validate(config) => validate(config),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            let _ = writeln!(io::stderr(), "{} [{}]", err, err.code());
            ExitCode::FAILURE
        }
    }
}

/// `None`: not understood. Nothing is guessed, for this decides who may
/// command the fans.
fn parse(arguments: &[String]) -> Option<Mode> {
    let (mode, rest) = arguments.split_first()?;
    if mode == "--validate-config" {
        return match rest {
            [path] => Some(Mode::Validate(path.into())),
            _ => None,
        };
    }
    let (mut config, mut options) = (None, Options::default());
    let (pairs, odd) = rest.as_chunks::<2>();
    if !odd.is_empty() {
        return None;
    }
    for [name, value] in pairs {
        let unused = match name.as_str() {
            "--config" => config.replace(PathBuf::from(value)).is_none(),
            "--data" => options.data.replace(value.into()).is_none(),
            "--modules" => options.modules.replace(value.into()).is_none(),
            "--user" => options.user.replace(value.clone()).is_none(),
            _ => false,
        };
        if !unused {
            return None;
        }
    }
    match (mode.as_str(), config) {
        ("--probe", None) if options.data.is_none() && options.user.is_none() => Some(Mode::Probe { modules: options.modules }),
        ("--console", Some(config)) => Some(Mode::Console(Options { config, ..options })),
        ("--service", Some(config)) if options.data.is_some() => Some(Mode::Service(Options { config, ..options })),
        _ => None,
    }
}

fn machine(modules: Option<&Path>, patience: Duration) -> HwResult<Machine> {
    let program = std::env::current_exe().map_err(|err| HwError::Service(err.to_string()))?;
    Ok(Machine::open(modules.or(program.parent()).unwrap_or(Path::new(".")), patience))
}

fn open(options: &Options) -> HwResult<Runtime<Machine>> {
    let booted = boot_time();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_secs()).unwrap_or_default();
    Runtime::open(machine(options.modules.as_deref(), patience(booted, now))?, options.files(), Boot { time: booted, id: boot_id() })
}

/// Windows starts drivers and services side by side: one that starts with it
/// may be here before PawnIO is, and looks for the driver only once. Later on a
/// driver that is not there is not coming.
fn patience(booted: u64, now: u64) -> Duration {
    const STARTING_SECS: u64 = 180;
    let starting = booted > 0 && now.saturating_sub(booted) < STARTING_SECS;
    if starting { Duration::from_secs(10) } else { Duration::ZERO }
}

/// Windows counts its starts for its prefetcher. Read only.
fn boot_id() -> Option<u32> {
    const COUNTER: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters";
    RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(COUNTER).and_then(|key| key.get_value("BootId")).ok()
}

fn console(options: &Options) -> HwResult<()> {
    let (inbox, messages) = channel();
    let stop = inbox.clone();
    ctrlc::set_handler(move || {
        let _ = stop.send(Message::Stop);
    })
    .map_err(|err| HwError::Service(err.to_string()))?;
    let mut runtime = open(options)?;
    for problem in runtime.snapshot().driver.problems {
        say(format_args!("{} [{}]", problem.message, problem.code));
    }
    pipe::server::listen(PIPE_NAME, options.user.as_deref(), &inbox)?;
    say("Çalışıyor, durdurmak için Ctrl+C.");
    runtime.run(&messages);
    say("Durdu, fanlar BIOS'ta.");
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Probe {
    version: &'static str,
    driver: DriverStatus,
    readings: Readings,
}

fn probe(modules: Option<&Path>) -> HwResult<()> {
    let mut machine = machine(modules, Duration::ZERO)?;
    machine.settle();
    let readings = machine.read();
    let report = Probe { version: vanta_hw_service::VERSION, driver: machine.driver(), readings };
    say(serde_json::to_string_pretty(&report).map_err(|err| HwError::Service(err.to_string()))?);
    Ok(())
}

/// Reads only.
fn validate(path: PathBuf) -> HwResult<()> {
    let config = Files::new(path, ".").read_config()?;
    let critical = config.critical_temp_c;
    say(format_args!("Geçerli.\nProfil: {}\nKendi profilleri: {}\nKritik sıcaklık: {critical} °C", config.active_profile, config.profiles.len()));
    Ok(())
}

/// A closed console is no reason to stop.
fn say(text: impl Display) {
    let _ = writeln!(io::stdout(), "{text}");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(line: &str) -> Option<Mode> {
        parse(&line.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
    }

    #[test]
    fn every_mode_is_understood() {
        assert_eq!(mode("--probe"), Some(Mode::Probe { modules: None }));
        assert_eq!(mode("--probe --modules m"), Some(Mode::Probe { modules: Some("m".into()) }));
        assert_eq!(mode("--validate-config c.json"), Some(Mode::Validate("c.json".into())));
        assert_eq!(mode("--console --config c.json"), Some(Mode::Console(Options { config: "c.json".into(), ..Options::default() })));
        let service = Options { config: "c".into(), data: Some("d".into()), modules: None, user: Some("S-1".into()) };
        assert_eq!(mode("--service --config c --data d --user S-1"), Some(Mode::Service(service)));
    }

    #[test]
    fn nothing_is_guessed() {
        for line in [
            "",
            "--help",
            "--probe --config c",
            "--probe --user S-1",
            "--probe --modules",
            "--console",
            "--service --config c",
            "--service --config c --data d --user a --user b",
            "--console --config c --unknown x",
            "--validate-config",
            "--validate-config a b",
        ] {
            assert_eq!(mode(line), None, "{line}");
        }
    }

    #[test]
    fn the_driver_is_waited_for_only_while_windows_starts() {
        let long = patience(1_000, 1_020);
        assert!(long > Duration::ZERO && long < Duration::from_secs(20), "Windows is told to wait twenty seconds at most");
        assert_eq!((patience(1_000, 1_180), patience(0, 20)), (Duration::ZERO, Duration::ZERO), "later, or when the start is not known");
        assert_eq!(patience(1_000, 900), long, "the clock was set back");
    }

    #[test]
    fn a_console_writes_beside_its_config() {
        let options = Options { config: r"C:\x\c.json".into(), ..Options::default() };
        assert_eq!(options.files().data("a"), Path::new(r"C:\x\a"));
        let options = Options { config: r"C:\x\c.json".into(), data: Some(r"C:\y".into()), ..Options::default() };
        assert_eq!(options.files().data("a"), Path::new(r"C:\y\a"));
    }
}
