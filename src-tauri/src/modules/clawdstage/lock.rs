//! What of ClawdStage is downloaded and run, to the byte. This build brings one
//! version along (`sidecars/clawdstage.lock.json`, compiled in): the one that
//! is installed first and the oldest it runs. A newer one says the same of
//! itself, signed (`release`).

use serde::Deserialize;

use crate::core::error::AppResult;
pub use crate::core::signed_release::{Download, newer, number};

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
