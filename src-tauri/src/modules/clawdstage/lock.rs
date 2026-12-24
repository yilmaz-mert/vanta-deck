//! What of ClawdStage this build of Vanta Deck downloads and runs, to the byte
//! (`sidecars/clawdstage.lock.json`, compiled in). A newer ClawdStage comes
//! only with a newer Vanta Deck.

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

    /// The preview's pictures: exactly the pinned folder, nothing else of that site.
    #[test]
    fn the_csp_lets_in_the_pinned_picture_folder_only() -> AppResult<()> {
        let lock = Lock::load()?;
        let conf: serde_json::Value = serde_json::from_str(include_str!("../../../tauri.conf.json")).map_err(std::io::Error::from)?;
        let csp = conf["app"]["security"]["csp"].as_str().unwrap_or_default();
        let images = csp.split(';').map(str::trim).find(|part| part.starts_with("img-src ")).unwrap_or_default();
        let from_there: Vec<&str> = images.split(' ').filter(|source| source.contains("jsdelivr")).collect();
        assert_eq!(from_there, [lock.assets.as_str()]);
        assert_eq!(csp.matches("jsdelivr").count(), 1, "pictures only");
        assert!(lock.assets.ends_with('/'), "without it CSP would mean one file");
        Ok(())
    }
}
