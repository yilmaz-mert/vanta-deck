//! The Windows service `VantaDeckDpi`. Installing it, and deciding who may
//! write its folder, is Vanta Deck's job (Step 8.2b).

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::time::Duration;

use vanta_dpi_service::error::{DpiError, DpiResult};
use vanta_dpi_service::runtime::{Runtime, write_failed_start};
use vanta_dpi_service::supervisor::{self, TICK, unix_now};
use windows_service::service::{
    ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult, ServiceStatusHandle};
use windows_service::{define_windows_service, service_dispatcher};

use crate::divert::Driver;

pub const NAME: &str = "VantaDeckDpi";
const WAIT_HINT: Duration = Duration::from_secs(10);
/// The service's own exit code; the reason is in `status.json`.
const FAILED: u32 = 1;

define_windows_service!(ffi_service_main, service_main);

/// Blocks until the service has stopped. Fails at once when the process was
/// not started by the service control manager.
pub fn dispatch() -> DpiResult<()> {
    service_dispatcher::start(NAME, ffi_service_main).map_err(service_error)
}

fn service_main(_arguments: Vec<OsString>) {
    // Without a control handler there is no one to tell: Windows reports
    // that the service did not respond.
    let _ = serve();
}

fn serve() -> DpiResult<()> {
    let (stop, stopped) = channel();
    let handle = service_control_handler::register(NAME, move |control| match control {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            // The receiver is gone only when the service is ending already.
            let _ = stop.send(());
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    })
    .map_err(service_error)?;

    report(&handle, ServiceState::StartPending, ServiceExitCode::NO_ERROR)?;
    let result = config_path().and_then(|path| {
        let mut runtime = Runtime::open(&path, unix_now()).inspect_err(|err| write_failed_start(&path, unix_now(), err))?;
        supervisor::run(&mut runtime, &Driver, &stopped, TICK, || {
            report(&handle, ServiceState::Running, ServiceExitCode::NO_ERROR)
        })
    });
    let exit = if result.is_ok() { ServiceExitCode::NO_ERROR } else { ServiceExitCode::ServiceSpecific(FAILED) };
    report(&handle, ServiceState::Stopped, exit)?;
    result
}

fn report(handle: &ServiceStatusHandle, state: ServiceState, exit_code: ServiceExitCode) -> DpiResult<()> {
    let controls_accepted = match state {
        ServiceState::Running => ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
        _ => ServiceControlAccept::empty(),
    };
    let wait_hint = if state == ServiceState::StartPending { WAIT_HINT } else { Duration::ZERO };
    handle
        .set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted,
            exit_code,
            checkpoint: 0,
            wait_hint,
            process_id: None,
        })
        .map_err(service_error)
}

/// `%ProgramData%\Vanta Deck\dpi\config.json`
fn config_path() -> DpiResult<PathBuf> {
    std::env::var_os("ProgramData")
        .map(|root| PathBuf::from(root).join("Vanta Deck").join("dpi").join("config.json"))
        .ok_or_else(|| DpiError::Service("ProgramData tanımlı değil".into()))
}

fn service_error(err: windows_service::Error) -> DpiError {
    DpiError::Service(match err {
        windows_service::Error::Winapi(source) => source.to_string(),
        other => other.to_string(),
    })
}
