//! Named pipes with a security descriptor: std can open one, not create one.

use std::fs::File;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};

use crate::pawnio::ffi::{Security, wide};

const BUFFER_BYTES: u32 = 64 * 1024;

/// One end of the pipe, for one client at a time. `first`: fail if somebody
/// already has a pipe of this name, so that nobody can answer in our place.
pub fn create(name: &str, security: &Security, instances: u32, first: bool) -> io::Result<File> {
    let name = wide(name);
    let attributes = security.attributes();
    let open_mode = PIPE_ACCESS_DUPLEX | if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 };
    let mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
    // SAFETY: `name` is zero-terminated, and it, `attributes` and the
    // descriptor inside `security` outlive the call.
    let handle = unsafe { CreateNamedPipeW(name.as_ptr(), open_mode, mode, instances, BUFFER_BYTES, BUFFER_BYTES, 0, &raw const attributes) };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a handle that was just created and that nobody else owns.
    Ok(File::from(unsafe { OwnedHandle::from_raw_handle(handle) }))
}

/// Waits for a client.
pub fn connect(pipe: &File) -> io::Result<()> {
    // SAFETY: the handle is open as long as `pipe` is borrowed; it was not
    // created for overlapped I/O, so no structure is needed.
    if unsafe { ConnectNamedPipe(pipe.as_raw_handle(), null_mut()) } != 0 {
        return Ok(());
    }
    match io::Error::last_os_error() {
        // It was faster than us.
        err if err.raw_os_error() == Some(ERROR_PIPE_CONNECTED.cast_signed()) => Ok(()),
        err => Err(err),
    }
}

/// Makes the pipe ready for the next client.
pub fn disconnect(pipe: &File) {
    // SAFETY: the handle is open as long as `pipe` is borrowed.
    let _ = unsafe { DisconnectNamedPipe(pipe.as_raw_handle()) };
}
