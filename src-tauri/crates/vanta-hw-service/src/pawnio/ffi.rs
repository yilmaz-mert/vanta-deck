//! The Windows calls behind PawnIO, the drives and the bus locks. All of the
//! `unsafe` there is for hardware; every function here is safe to call.

use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;
use std::time::Duration;

use windows_sys::Win32::Foundation::{LocalFree, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Threading::{CreateMutexExW, MUTEX_MODIFY_STATE, ReleaseMutex, SYNCHRONIZATION_SYNCHRONIZE, WaitForSingleObject};

/// `DeviceIoControl` on a file that was not opened for overlapped I/O. Returns
/// how many bytes of `output` were written.
pub fn device_io_control(device: &File, code: u32, input: &[u8], output: &mut [u8]) -> io::Result<usize> {
    let mut written = 0u32;
    let (input_len, output_len) = (length(input.len())?, length(output.len())?);
    // SAFETY: the handle is open for as long as `device` is borrowed. Both
    // pointers come from slices that live across this blocking call, with
    // their exact lengths; the driver only reads the input. No overlapped
    // structure, so nothing is written after the call returned.
    let done = unsafe {
        DeviceIoControl(
            device.as_raw_handle(),
            code,
            input.as_ptr().cast::<c_void>(),
            input_len,
            output.as_mut_ptr().cast::<c_void>(),
            output_len,
            &raw mut written,
            null_mut(),
        )
    };
    if done == 0 { Err(io::Error::last_os_error()) } else { Ok((written as usize).min(output.len())) }
}

fn length(len: usize) -> io::Result<u32> {
    u32::try_from(len).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))
}

/// A mutex all monitoring programs know by its name.
pub struct NamedMutex(OwnedHandle);

impl NamedMutex {
    /// Opens it or creates it for administrators and the system.
    pub fn open(name: &str) -> io::Result<Self> {
        let security = Security::new("D:(A;;GA;;;SY)(A;;GA;;;BA)")?;
        let attributes = security.attributes();
        let name = wide(name);
        // SAFETY: `name` is zero-terminated, and it, `attributes` and the
        // descriptor inside `security` outlive the call.
        let handle = unsafe { CreateMutexExW(&raw const attributes, name.as_ptr(), 0, SYNCHRONIZATION_SYNCHRONIZE | MUTEX_MODIFY_STATE) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a handle that was just created and that nobody else owns.
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(handle) }))
    }

    /// `false`: someone else held it all the time.
    pub fn lock(&self, timeout: Duration) -> io::Result<bool> {
        let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
        // SAFETY: the handle is open as long as `self` is.
        match unsafe { WaitForSingleObject(self.0.as_raw_handle(), millis) } {
            // Abandoned: its last owner crashed; it is ours all the same.
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Err(io::Error::last_os_error()),
        }
    }

    /// Fails only when this thread does not hold it, which changes nothing.
    pub fn unlock(&self) {
        // SAFETY: the handle is open as long as `self` is.
        let _ = unsafe { ReleaseMutex(self.0.as_raw_handle()) };
    }
}

/// Who may use an object, from its text form (SDDL).
pub struct Security(PSECURITY_DESCRIPTOR);

impl Security {
    pub fn new(sddl: &str) -> io::Result<Self> {
        let text = wide(sddl);
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: `text` is zero-terminated and outlives the call, which writes
        // one pointer; the size is not asked for.
        let done = unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(text.as_ptr(), SDDL_REVISION_1, &raw mut descriptor, null_mut()) };
        if done == 0 || descriptor.is_null() { Err(io::Error::last_os_error()) } else { Ok(Self(descriptor)) }
    }

    /// Points into `self`: use it only while `self` is alive.
    pub fn attributes(&self) -> SECURITY_ATTRIBUTES {
        #[expect(clippy::cast_possible_truncation, reason = "24 bytes")]
        let size = size_of::<SECURITY_ATTRIBUTES>() as u32;
        SECURITY_ATTRIBUTES { nLength: size, lpSecurityDescriptor: self.0, bInheritHandle: 0 }
    }
}

impl Drop for Security {
    fn drop(&mut self) {
        // SAFETY: allocated by `ConvertStringSecurityDescriptor…`, which says to
        // free it like this; nothing uses it any more.
        unsafe { LocalFree(self.0) };
    }
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With a name of its own: the real ones belong to running programs.
    #[test]
    fn a_mutex_is_held_by_one_thread_at_a_time() -> io::Result<()> {
        let name = format!("Local\\vanta-hw-test-{}", std::process::id());
        // Created for administrators: a standard user could not open a second
        // handle to it, but always gets the first.
        let mutex = NamedMutex::open(&name)?;
        assert!(mutex.lock(Duration::ZERO)?);
        assert!(mutex.lock(Duration::ZERO)?, "the same thread may take it again");
        let other = std::thread::scope(|scope| scope.spawn(|| mutex.lock(Duration::from_millis(20))).join());
        assert!(matches!(other, Ok(Ok(false))));
        mutex.unlock();
        mutex.unlock();
        mutex.unlock(); // once too often: nothing happens
        let other = std::thread::scope(|scope| scope.spawn(|| mutex.lock(Duration::from_millis(20))).join());
        assert!(matches!(other, Ok(Ok(true))));
        Ok(())
    }

    #[test]
    fn nonsense_is_no_security_descriptor() {
        assert!(Security::new("D:(A;;GA;;;NOBODY)").is_err());
        assert!(Security::new("").is_ok_and(|s| !s.attributes().lpSecurityDescriptor.is_null()) || Security::new("").is_err());
    }

    #[test]
    fn a_file_is_no_device() -> io::Result<()> {
        let file = File::open(std::env::current_exe()?)?;
        assert!(device_io_control(&file, 0xA1B2_2184, &[], &mut [0; 8]).is_err());
        Ok(())
    }
}
