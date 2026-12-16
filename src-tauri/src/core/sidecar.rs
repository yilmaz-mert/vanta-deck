//! Outside programs Vanta Deck ships or fetches (sidecars, services): proof
//! that the file about to run is the pinned one.
//!
//! # Interface
//! - [`Pin`]: the SHA-256 and the size a binary must have, from a lock file
//!   `build.rs` read. [`Pin::new`] wants the text form `build.rs` hands over.
//! - [`PinnedBinary`]: a path, the name shown to the user and the pin.
//!   [`PinnedBinary::unpinned`] exists in debug builds only (a local build).
//! - [`LockedBinary::open`]: opens the file shared for **reading only**, then
//!   checks the size and the SHA-256 of what that very handle reads. While it
//!   is held nobody can write, delete or rename the file, so the program
//!   Windows starts (UAC included) is the one that was checked. Keep it until
//!   the start is confirmed.
//! - A mismatch is `AppError::Integrity`: run nothing, ask for no UAC.
//!
//! Used by the install engine (`modules/torrent/sidecar`); the Phase 3 DPI
//! and fan services go through the same check. Knows nothing about what a
//! binary does or how it is started.

use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::error::{AppError, AppResult};

/// `FILE_SHARE_READ`: others may read (and execute) the file, nothing else.
const FILE_SHARE_READ: u32 = 0x0000_0001;

/// What a binary must be, to the byte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    sha256: String,
    size: u64,
}

impl Pin {
    /// `sha256` is 64 hex digits, `size` a decimal byte count — as in the
    /// lock file. Anything else is a broken build, never a match.
    pub fn new(sha256: &str, size: &str) -> AppResult<Self> {
        let broken = || AppError::Integrity("Sabitlenmiş ikili bilgisi bozuk; uygulamayı yeniden kurun".into());
        if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(broken());
        }
        let size = size.parse::<u64>().ok().filter(|s| *s > 0).ok_or_else(broken)?;
        Ok(Self { sha256: sha256.to_ascii_lowercase(), size })
    }

    /// The pin of exactly these bytes.
    #[cfg(test)]
    pub fn of(bytes: &[u8]) -> io::Result<Self> {
        Ok(Self { sha256: sha256_hex(&mut io::Cursor::new(bytes))?, size: bytes.len() as u64 })
    }
}

/// A binary to run and what it must be.
#[derive(Debug, Clone)]
pub struct PinnedBinary {
    path: PathBuf,
    /// How the user knows it ("Vanta kurulum motoru").
    label: &'static str,
    /// `None` only for a debug build's local override.
    pin: Option<Pin>,
}

impl PinnedBinary {
    pub fn new(path: PathBuf, label: &'static str, pin: Pin) -> Self {
        Self { path, label, pin: Some(pin) }
    }

    /// A local build nobody pinned: opened and held, not checked.
    #[cfg(debug_assertions)]
    pub fn unpinned(path: PathBuf, label: &'static str) -> Self {
        Self { path, label, pin: None }
    }

    fn missing(&self) -> AppError {
        let file = self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        AppError::NotFound(format!("{} ({file})", self.label))
    }
}

/// SHA-256 of everything `reader` gives, lower-case hex.
fn sha256_hex(reader: &mut impl Read) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 256 * 1024];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(buffer.get(..read).unwrap_or_default());
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// A binary opened so that it cannot change while held, and checked.
#[derive(Debug)]
pub struct LockedBinary {
    /// Held for its sharing: no writer, deleter or renamer can open the file.
    _file: File,
    path: PathBuf,
}

impl LockedBinary {
    /// Opens `binary` shared for reading only and checks the bytes read
    /// through that same handle. `NotFound` when it is not there,
    /// `Integrity` when it cannot be held or is not the pinned one. Blocking.
    pub fn open(binary: &PinnedBinary) -> AppResult<Self> {
        use std::os::windows::fs::OpenOptionsExt;
        let label = binary.label;
        let mut file = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&binary.path).map_err(|err| {
            if err.kind() == io::ErrorKind::NotFound {
                binary.missing()
            } else {
                tracing::warn!(error = %err, label, "could not open a pinned binary for checking");
                AppError::Integrity(format!("{label} doğrulama için açılamadı (başka bir program kullanıyor olabilir)"))
            }
        })?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(AppError::Integrity(format!("{label} bir dosya değil")));
        }
        if let Some(pin) = &binary.pin {
            let size = meta.len();
            if size != pin.size {
                tracing::warn!(size, expected = pin.size, label, "a binary does not have its pinned size; not running it");
                return Err(AppError::Integrity(format!("{label} doğrulanamadı (boyut uyuşmuyor); uygulamayı yeniden kurun")));
            }
            let actual = sha256_hex(&mut file)?;
            if actual != pin.sha256 {
                tracing::warn!(%actual, expected = %pin.sha256, label, "a binary does not match its pinned SHA-256; not running it");
                return Err(AppError::Integrity(format!("{label} doğrulanamadı (SHA-256 uyuşmuyor); uygulamayı yeniden kurun")));
            }
        }
        Ok(Self { _file: file, path: binary.path.clone() })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::core::test_support::scratch;

    const EXE: &str = "some-service.exe";

    fn binary(path: PathBuf, expected: &[u8]) -> AppResult<PinnedBinary> {
        Ok(PinnedBinary::new(path, "Deneme servisi", Pin::of(expected)?))
    }

    #[test]
    fn a_binary_that_differs_from_its_pin_is_refused() -> AppResult<()> {
        let dir = scratch("locked-binary")?;
        let exe = dir.join(EXE);
        fs::write(&exe, b"the pinned engine")?;
        assert_eq!(LockedBinary::open(&binary(exe.clone(), b"the pinned engine")?)?.path(), exe);

        // Same size, one byte changed: only the hash can tell.
        fs::write(&exe, b"the pinned enginE")?;
        let refused = LockedBinary::open(&binary(exe.clone(), b"the pinned engine")?);
        assert!(matches!(&refused, Err(AppError::Integrity(m)) if m.contains("SHA-256") && m.starts_with("Deneme servisi")), "{refused:?}");

        fs::write(&exe, b"the pinned engine plus one byte")?;
        let refused = LockedBinary::open(&binary(exe.clone(), b"the pinned engine")?);
        assert!(matches!(&refused, Err(AppError::Integrity(m)) if m.contains("boyut")), "{refused:?}");

        let missing = LockedBinary::open(&binary(dir.join("gone.exe"), b"x")?);
        assert!(matches!(&missing, Err(AppError::NotFound(m)) if m == "Deneme servisi (gone.exe)"), "{missing:?}");
        let folder = LockedBinary::open(&binary(dir.clone(), b"x")?);
        assert!(matches!(folder, Err(AppError::Integrity(_))), "{folder:?}");
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn a_right_hash_with_a_wrong_size_is_refused() -> AppResult<()> {
        let dir = scratch("locked-size")?;
        let exe = dir.join(EXE);
        fs::write(&exe, b"engine")?;
        let sha256 = Pin::of(b"engine")?.sha256;
        assert!(LockedBinary::open(&PinnedBinary::new(exe.clone(), "x", Pin::new(&sha256, "6")?)).is_ok());
        assert!(LockedBinary::open(&PinnedBinary::new(exe.clone(), "x", Pin::new(&sha256.to_uppercase(), "6")?)).is_ok(), "hex case does not matter");
        assert!(matches!(LockedBinary::open(&PinnedBinary::new(exe, "x", Pin::new(&sha256, "7")?)), Err(AppError::Integrity(_))));
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn a_checked_binary_cannot_change_while_it_is_held() -> AppResult<()> {
        let dir = scratch("locked-hold")?;
        let exe = dir.join(EXE);
        fs::write(&exe, b"engine")?;
        let locked = LockedBinary::open(&binary(exe.clone(), b"engine")?)?;
        assert!(OpenOptions::new().write(true).open(&exe).is_err(), "no writer");
        assert!(OpenOptions::new().append(true).open(&exe).is_err());
        assert!(fs::remove_file(&exe).is_err(), "no delete");
        assert!(fs::rename(&exe, dir.join("other.exe")).is_err(), "no rename");
        assert_eq!(fs::read(&exe)?, b"engine", "readers (and Windows starting it) are fine");
        assert!(LockedBinary::open(&binary(exe.clone(), b"engine")?).is_ok(), "a second check may read along");
        drop(locked);
        fs::write(&exe, b"changed")?;
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn a_broken_pin_is_never_a_pin() {
        let hash = "0".repeat(64);
        assert!(Pin::new(&hash, "10").is_ok());
        for (sha256, size) in [("", "10"), ("abc", "10"), (&hash[..63], "10"), (&"g".repeat(64), "10"), (&hash, ""), (&hash, "0"), (&hash, "-1"), (&hash, "1 MB")] {
            assert!(matches!(Pin::new(sha256, size), Err(AppError::Integrity(_))), "{sha256} {size}");
        }
    }
}
