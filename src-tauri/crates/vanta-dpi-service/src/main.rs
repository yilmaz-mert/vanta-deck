//! `vanta-dpi-service.exe`
//! - `--service --config <path>`: the Windows service `VantaDeckDpi` (only the
//!   service control manager starts it like this);
//! - `--console --config <path>`: the same engine in a console, until Ctrl+C;
//! - `--validate-config <path>`: checks a config and its learned list without
//!   the driver and without an administrator.

mod divert;
mod service;

use std::fmt::Display;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::channel;

use vanta_dpi_service::auto_list::AutoList;
use vanta_dpi_service::config::Config;
use vanta_dpi_service::error::{DpiError, DpiResult};
use vanta_dpi_service::filter::filter_for;
use vanta_dpi_service::runtime::{AUTO_LIST_FILE, Runtime};
use vanta_dpi_service::supervisor::{self, TICK, unix_now};

use divert::Driver;

const USAGE: &str = "\
Kullanım:
  vanta-dpi-service --service --config <yol>    Windows servisi (VantaDeckDpi); yalnızca Windows başlatır
  vanta-dpi-service --console --config <yol>    konsolda çalıştır (yönetici), Ctrl+C ile durur
  vanta-dpi-service --validate-config <yol>     yapılandırmayı sürücü açmadan doğrula";

enum Mode {
    Service(PathBuf),
    Console(PathBuf),
    Validate(PathBuf),
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let mode = match arguments[..] {
        ["--service", "--config", path] => Mode::Service(path.into()),
        ["--console", "--config", path] | ["--config", path, "--console"] => Mode::Console(path.into()),
        ["--validate-config", path] => Mode::Validate(path.into()),
        _ => {
            say(USAGE);
            return ExitCode::from(2);
        }
    };
    let result = match mode {
        Mode::Service(config) => service::dispatch(config),
        Mode::Console(config) => console(&config),
        Mode::Validate(config) => validate(&config),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            let _ = writeln!(io::stderr(), "{} [{}]", err, err.code());
            ExitCode::FAILURE
        }
    }
}

/// `status.json` and the learned list go beside the config, not to the
/// service's folder.
fn console(config: &Path) -> DpiResult<()> {
    let (stop, stopped) = channel();
    ctrlc::set_handler(move || {
        let _ = stop.send(());
    })
    .map_err(|err| DpiError::Service(err.to_string()))?;
    let mut runtime = Runtime::open(config, unix_now())?;
    let filter = runtime.filter();
    supervisor::run(&mut runtime, &Driver, &stopped, TICK, || {
        say(format_args!("Çalışıyor, durdurmak için Ctrl+C.\nFiltre: {filter}"));
        Ok(())
    })?;
    say("Durdu.");
    Ok(())
}

/// Reads only: unlike a start, it creates no folder and no file.
fn validate(path: &Path) -> DpiResult<()> {
    let config = Config::parse(&std::fs::read(path).map_err(DpiError::ReadConfig)?)?;
    let policy = config.policy()?;
    let learned = match std::fs::read(path.with_file_name(AUTO_LIST_FILE)) {
        Ok(bytes) => AutoList::parse(&bytes).map_err(|err| DpiError::ReadAutoList(err.to_string()))?.domains.len(),
        Err(err) if err.kind() == io::ErrorKind::NotFound => 0,
        Err(err) => return Err(DpiError::ReadAutoList(err.to_string())),
    };
    say(format_args!(
        "Geçerli.\nProfil: {:?}\nKapsam: {:?}\nHariç (ek): {}\nDahil (ek): {}\nÖğrenilen: {learned}\nFiltre: {}",
        config.profile,
        config.scope_mode,
        config.exclude.len(),
        config.include.len(),
        filter_for(&policy)
    ));
    Ok(())
}

/// A closed console is no reason to stop.
fn say(text: impl Display) {
    let _ = writeln!(io::stdout(), "{text}");
}
