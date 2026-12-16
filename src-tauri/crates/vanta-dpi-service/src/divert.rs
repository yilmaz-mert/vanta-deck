//! The WinDivert adapter: the only file that talks to the driver.
//!
//! `WinDivert.dll` is delay-loaded (`build.rs`), so nothing here happens
//! before [`Driver::open`]. The DLL itself then loads `WinDivert64.sys` from
//! its own folder.
//!
//! Never use `CloseAction::Uninstall`: `windivert` 0.6 hands Windows a
//! service name without its terminating NUL there.

use std::borrow::Cow;

use vanta_dpi_service::error::{DpiError, DpiResult};
use vanta_dpi_service::pump::{Captured, PacketPort};
use vanta_dpi_service::supervisor::OpenPort;
use windivert::address::WinDivertAddress;
use windivert::prelude::{
    CloseAction, NetworkLayer, WinDivert, WinDivertError, WinDivertFlags, WinDivertOpenError, WinDivertPacket,
    WinDivertRecvError, WinDivertShutdownMode,
};

const FILES: [&str; 2] = ["WinDivert.dll", "WinDivert64.sys"];
const PRIORITY: i16 = 0;

pub struct Driver;

impl OpenPort for Driver {
    type Port = DivertPort;

    fn open(&self, filter: &str) -> DpiResult<DivertPort> {
        require_files()?;
        WinDivert::network(filter, PRIORITY, WinDivertFlags::new())
            .map(|handle| DivertPort { handle })
            .map_err(open_error)
    }
}

/// What a user can act on is told apart; the rest keeps the driver's words.
/// 2 comes from a missing `.sys` (an antivirus may have taken it), 225/226
/// are "contains a virus", 1275 is Windows' own driver blocklist.
fn open_error(err: WinDivertError) -> DpiError {
    let os = |err: &std::io::Error| err.raw_os_error();
    match &err {
        WinDivertError::Open(WinDivertOpenError::MissingSYS) => DpiError::DriverMissing("WinDivert64.sys".into()),
        WinDivertError::Open(WinDivertOpenError::AccessDenied) => DpiError::NotElevated,
        WinDivertError::Open(WinDivertOpenError::InvalidImageHash) => DpiError::DriverSignature,
        WinDivertError::Open(WinDivertOpenError::IncompatibleVersion) => DpiError::DriverConflict,
        WinDivertError::Open(WinDivertOpenError::DriverBlocked) => DpiError::DriverBlocked(1257),
        WinDivertError::IOError(source) if matches!(os(source), Some(225 | 226 | 1275)) => {
            DpiError::DriverBlocked(os(source).unwrap_or_default())
        }
        _ => DpiError::DriverOpen(err.to_string()),
    }
}

/// Both files must lie beside the exe. That is also the first place Windows
/// looks for the DLL, so once it is there no other folder can supply one.
fn require_files() -> DpiResult<()> {
    let exe = std::env::current_exe().map_err(|err| DpiError::DriverMissing(err.to_string()))?;
    match FILES.iter().map(|name| exe.with_file_name(name)).find(|path| !path.is_file()) {
        Some(missing) => Err(DpiError::DriverMissing(missing.display().to_string())),
        None => Ok(()),
    }
}

pub struct DivertPort {
    handle: WinDivert<NetworkLayer>,
}

impl DivertPort {
    fn send(&self, bytes: &[u8], address: WinDivertAddress<NetworkLayer>) -> DpiResult<()> {
        let packet = WinDivertPacket { address, data: Cow::Borrowed(bytes) };
        self.handle.send(&packet).map(|_| ()).map_err(stopped)
    }
}

impl PacketPort for DivertPort {
    type Address = WinDivertAddress<NetworkLayer>;

    fn receive(&mut self, buffer: &mut [u8]) -> DpiResult<Option<Captured<Self::Address>>> {
        match self.handle.recv(Some(buffer)) {
            Ok(packet) => Ok(Some(Captured {
                len: packet.data.len(),
                outbound: packet.address.outbound(),
                address: packet.address,
            })),
            Err(WinDivertError::Recv(WinDivertRecvError::NoData)) => Ok(None),
            Err(err) => Err(stopped(err)),
        }
    }

    fn send_captured(&mut self, bytes: &[u8], address: &Self::Address) -> DpiResult<()> {
        self.send(bytes, address.clone())
    }

    fn send_built(&mut self, bytes: &[u8], address: &Self::Address) -> DpiResult<()> {
        let mut address = address.clone();
        // With the flag unset the driver would "repair" a checksum that is
        // wrong on purpose.
        address.set_ip_checksum(true);
        address.set_tcp_checksum(true);
        address.set_udp_checksum(true);
        self.send(bytes, address)
    }

    fn stop_capturing(&mut self) -> DpiResult<()> {
        self.handle.shutdown(WinDivertShutdownMode::Recv).map_err(|err| DpiError::CaptureStopped(err.to_string()))
    }
}

/// `WinDivert` has no `Drop` of its own.
impl Drop for DivertPort {
    fn drop(&mut self) {
        let _ = self.handle.close(CloseAction::Nothing);
    }
}

fn stopped(err: WinDivertError) -> DpiError {
    DpiError::CaptureStopped(err.to_string())
}
