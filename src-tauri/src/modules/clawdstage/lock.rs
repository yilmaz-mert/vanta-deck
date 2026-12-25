//! What of ClawdStage is downloaded and run, to the byte. This build brings one
//! version along (`sidecars/clawdstage.lock.json`, compiled in): the one that
//! is installed first and the oldest it runs. A newer one says the same of
//! itself, signed (`release`).

use serde::Deserialize;

use crate::core::error::AppResult;
use crate::core::setup_files::FilePin;
use crate::core::sidecar::Pin;

const LOCK: &str = include_str!("../../../sidecars/clawdstage.lock.json");
/// ClawdStage's own licence. Its releases do not carry the file.
pub const LICENCE: (&str, &str) = ("LICENSE.txt", include_str!("../../../sidecars/clawdstage.LICENSE.txt"));

#[derive(Debug, Clone, Deserialize)]
pub struct Lock {
    pub version: String,
    /// The folder of the card's pictures; ends with a slash.
    pub assets: String,
    pub program: Download,
    pub licences: Vec<Download>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Download {
    /// Its name in the module's folder.
    pub name: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

impl Lock {
    pub fn load() -> AppResult<Self> {
        Ok(serde_json::from_str(LOCK).map_err(std::io::Error::from)?)
    }

    pub fn downloads(&self) -> impl Iterator<Item = &Download> {
        // The program last: with it the module counts as installed.
        self.licences.iter().chain(std::iter::once(&self.program))
    }

    pub fn size(&self) -> u64 {
        self.downloads().map(|download| download.size).sum()
    }
}

impl Download {
    pub fn matches(&self, bytes: &[u8]) -> bool {
        FilePin { sha256: &self.sha256, size: self.size }.matches(bytes)
    }

    pub fn pin(&self) -> AppResult<Pin> {
        Pin::new(&self.sha256, &self.size.to_string())
    }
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
    fn every_file_is_pinned_and_comes_from_the_release_of_that_version() -> AppResult<()> {
        let lock = Lock::load()?;
        let release = format!("https://github.com/yilmaz-mert/clawdstage/releases/download/v{}/", lock.version);
        for download in lock.downloads() {
            assert!(download.url.starts_with(&release), "{}", download.url);
            assert!(!download.name.contains(['/', '\\', ':']), "{}", download.name);
            assert_eq!(download.sha256, download.sha256.to_ascii_lowercase(), "compared as text");
            download.pin()?;
        }
        assert_eq!(lock.downloads().last().map(|d| d.name.as_str()), Some("clawdstage-cli.exe"));
        assert!(LICENCE.1.starts_with("MIT License"));
        Ok(())
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(newer("0.0.10", "0.0.9") && newer("1.0.0", "0.9.9"));
        for (version, than) in [("0.0.4", "0.0.4"), ("0.0.3", "0.0.4"), ("0.0", "0.0.0"), ("0.0.+5", "0.0.4"), ("v0.0.5", "0.0.4"), ("0.0.5.1", "0.0.4"), ("0.0.5-rc", "0.0.4"), ("", "")] {
            assert!(!newer(version, than), "{version} > {than}");
        }
    }

    /// The preview's pictures: a newer ClawdStage may bring another folder, so
    /// the repositories of its owner, and nothing else of that site. Which
    /// picture of them is shown is up to `api`.
    #[test]
    fn the_csp_lets_in_pictures_of_its_owner_only() -> AppResult<()> {
        let lock = Lock::load()?;
        let conf: serde_json::Value = serde_json::from_str(include_str!("../../../tauri.conf.json")).map_err(std::io::Error::from)?;
        let csp = conf["app"]["security"]["csp"].as_str().unwrap_or_default();
        let images = csp.split(';').map(str::trim).find(|part| part.starts_with("img-src ")).unwrap_or_default();
        let from_there: Vec<&str> = images.split(' ').filter(|source| source.contains("jsdelivr")).collect();
        assert_eq!(from_there, ["https://cdn.jsdelivr.net/gh/yilmaz-mert/"]);
        assert!(lock.assets.starts_with("https://cdn.jsdelivr.net/gh/yilmaz-mert/clawdstage@"));
        assert_eq!(csp.matches("jsdelivr").count(), 1, "pictures only");
        assert!(lock.assets.ends_with('/'), "without it CSP would mean one file");
        Ok(())
    }
}
