//! Releases of the programs Vanta Deck fetches but does not contain
//! (ClawdStage, the catalog's tool): which version is newer, and proof that
//! the note of a release is its developer's.
//!
//! # Interface
//! - [`Download`]: a file of a release, pinned to the byte.
//! - [`note_of`] fetches the signed note of the newest release, [`fetch`] one file.
//! - [`signed_by`]: whether a note was signed with the private half of a key
//!   that is compiled in. Whoever could swap the files of a release still
//!   could not make us run them.
//! - [`belong_to`]: the signature says who wrote the note, not that it is what
//!   we need: the files must come from the release of that very version.
//! - [`number`] / [`newer`]: `x.y.z`, compared as numbers.
//!
//! What a note says beyond its files, and what is done with it, is up to the
//! module (`modules::clawdstage::release`, `modules::catalog::tool::release`).

use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use minisign_verify::{PublicKey, Signature};
use serde::Deserialize;

use super::error::AppResult;
use super::net::{self, Validators};
use super::setup_files::FilePin;
use super::sidecar::Pin;

/// A note, or its signature, is a page of text.
pub const NOTE_LIMIT: usize = 16 * 1024;
/// Of one file; the programs have 3 to 7 MB.
const FILE_LIMIT: u64 = 32 * 1024 * 1024;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(120);
const NOTE_TIMEOUT: Duration = Duration::from_secs(20);

/// Whether the second is a signature of the first.
pub type Trust = fn(&[u8], &[u8]) -> bool;

#[derive(Debug, Clone, Deserialize)]
pub struct Download {
    /// Its name in the module's folder.
    pub name: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

impl Download {
    pub fn matches(&self, bytes: &[u8]) -> bool {
        FilePin { sha256: &self.sha256, size: self.size }.matches(bytes)
    }

    pub fn pin(&self) -> AppResult<Pin> {
        Pin::new(&self.sha256, &self.size.to_string())
    }
}

/// `NetError::TooLarge` when there is more than the pinned size.
pub async fn fetch(download: &Download) -> AppResult<Vec<u8>> {
    let limit = usize::try_from(download.size).unwrap_or(usize::MAX);
    get(&download.url, limit, DOWNLOAD_TIMEOUT).await
}

/// The file `note` of the release at `newest` (ends with a slash) and its signature.
pub async fn note_of(newest: &str, note: &str) -> AppResult<(Vec<u8>, Vec<u8>)> {
    let text = get(&format!("{newest}{note}"), NOTE_LIMIT, NOTE_TIMEOUT).await?;
    Ok((text, get(&format!("{newest}{note}.sig"), NOTE_LIMIT, NOTE_TIMEOUT).await?))
}

async fn get(url: &str, limit: usize, timeout: Duration) -> AppResult<Vec<u8>> {
    let client = net::client(concat!("VantaDeck/", env!("CARGO_PKG_VERSION")))?;
    Ok(net::fetch_within(&client, url, limit, &Validators::default(), timeout).await?.body.unwrap_or_default())
}

/// Key and signature are in Tauri's form: the text minisign writes, in base64 once more.
pub fn signed_by(key: &str, note: &[u8], signature: &[u8]) -> bool {
    let text = |base64: &[u8]| String::from_utf8(STANDARD.decode(base64.trim_ascii()).ok()?).ok();
    let key = text(key.as_bytes()).and_then(|key| PublicKey::decode(&key).ok());
    let signature = text(signature).and_then(|signature| Signature::decode(&signature).ok());
    key.zip(signature).is_some_and(|(key, signature)| key.verify(note, &signature, false).is_ok())
}

/// Whether every file is one of the release `version` under `releases` (ends with a slash).
pub fn belong_to<'a>(files: impl IntoIterator<Item = &'a Download>, releases: &str, version: &str) -> Result<(), &'static str> {
    let release = format!("{releases}v{version}/");
    for file in files {
        if !file.url.strip_prefix(&release).is_some_and(|name| is_plain(name, b"-_.")) {
            return Err("a file is not from the release of that version");
        }
        if file.size > FILE_LIMIT || file.pin().is_err() {
            return Err("a size or checksum is none");
        }
    }
    Ok(())
}

pub fn is_plain(name: &str, also: &[u8]) -> bool {
    !name.is_empty() && !name.contains("..") && name.bytes().all(|b| b.is_ascii_alphanumeric() || also.contains(&b))
}

/// `x.y.z` and nothing else.
pub fn number(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.').map(|part| part.parse().ok().filter(|_| part.bytes().all(|b| b.is_ascii_digit())));
    let number = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(number)
}

pub fn newer(version: &str, than: &str) -> bool {
    number(version).zip(number(than)).is_some_and(|(version, than)| version > than)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(newer("0.0.10", "0.0.9") && newer("1.0.0", "0.9.9"));
        for (version, than) in [("0.0.4", "0.0.4"), ("0.0.3", "0.0.4"), ("0.0", "0.0.0"), ("0.0.+5", "0.0.4"), ("v0.0.5", "0.0.4"), ("0.0.5.1", "0.0.4"), ("0.0.5-rc", "0.0.4"), ("", "")] {
            assert!(!newer(version, than), "{version} > {than}");
        }
    }
}
