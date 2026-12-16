//! The Windows service `VantaDeckHw`. Installing it, and deciding who may
//! start it and write its folders, is Vanta Deck's job (`modules/hardware`).

#![forbid(unsafe_code)]

use std::ffi::OsString;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use vanta_hw_service::error::{HwError, HwResult};
use vanta_hw_service::protocol::{PIPE_NAME, SERVICE_NAME};
use vanta_hw_service::runtime::Message;
use windows_service::service::{
    ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult, ServiceStatusHandle};
use windows_service::{define_windows_service, service_dispatcher};

use crate::{Options, open, pipe};

const WAIT_HINT: Duration = Duration::from_secs(20);
/// The service's own exit code; the reason is in `last-error.json`.
const FAILED: u32 = 1;

/// From the command line: Windows calls `service_main` without it.
static OPTIONS: OnceLock<Options> = OnceLock::new();

define_windows_service!(ffi_service_main, service_main);

/// Blocks until the service has stopped. Fails at once when the process was
/// not started by the service control manager.
pub fn dispatch(options: Options) -> HwResult<()> {
    OPTIONS.set(options).map_err(|_| HwError::Service("iki kez başlatıldı".into()))?;
    service_dispatcher::start(SERVICE_NAME, ffi_service_main).map_err(service_error)
}

fn service_main(_arguments: Vec<OsString>) {
    // Without a control handler there is no one to tell: Windows reports
    // that the service did not respond.
    let _ = serve();
}

fn serve() -> HwResult<()> {
    let (inbox, messages) = channel();
    let stop = inbox.clone();
    let handle = service_control_handler::register(SERVICE_NAME, move |control| match control {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            // The receiver is gone only when the service is ending already.
            let _ = stop.send(Message::Stop);
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    })
    .map_err(service_error)?;

    report(&handle, ServiceState::StartPending, ServiceExitCode::NO_ERROR)?;
    let options = OPTIONS.get().ok_or_else(|| HwError::Service("yapılandırma yolu yok".into()))?;
    // A panic unwinds through the runtime, which gives the fans back; here it
    // only becomes an exit code.
    let result = catch_unwind(AssertUnwindSafe(|| work(options, &handle, &inbox, &messages)))
        .unwrap_or_else(|_| Err(HwError::Service("beklenmedik hata".into())));
    options.files().write_last_error(result.as_ref().err());
    let exit = if result.is_ok() { ServiceExitCode::NO_ERROR } else { ServiceExitCode::ServiceSpecific(FAILED) };
    report(&handle, ServiceState::Stopped, exit)?;
    result
}

fn work(options: &Options, handle: &ServiceStatusHandle, inbox: &Sender<Message>, messages: &Receiver<Message>) -> HwResult<()> {
    let mut runtime = open(options)?;
    pipe::server::listen(PIPE_NAME, options.user.as_deref(), inbox)?;
    report(handle, ServiceState::Running, ServiceExitCode::NO_ERROR)?;
    // Returns with every fan given back.
    runtime.run(messages);
    Ok(())
}

fn report(handle: &ServiceStatusHandle, state: ServiceState, exit_code: ServiceExitCode) -> HwResult<()> {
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

fn service_error(err: windows_service::Error) -> HwError {
    HwError::Service(match err {
        windows_service::Error::Winapi(source) => source.to_string(),
        other => other.to_string(),
    })
}
