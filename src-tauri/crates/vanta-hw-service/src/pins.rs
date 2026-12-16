//! `pawnio.lock.json`: the exact official files that may be downloaded,
//! installed or handed to the driver. One list for the service, the app's
//! installer and the developer scripts.

use serde::Deserialize;

use crate::error::{HwError, HwResult};

const LOCK: &str = include_str!("../pawnio.lock.json");

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Pins {
    pub setup: Download,
    pub modules: Modules,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Download {
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Modules {
    #[serde(flatten)]
    pub archive: Download,
    pub files: Vec<PinnedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PinnedFile {
    pub name: String,
    pub sha256: String,
    pub size: u64,
}

pub fn pins() -> HwResult<Pins> {
    serde_json::from_str(LOCK).map_err(|err| HwError::InvalidConfig(format!("pawnio.lock.json: {err}")))
}

impl Pins {
    pub fn module(&self, name: &str) -> HwResult<&PinnedFile> {
        self.modules.files.iter().find(|file| file.name == name).ok_or_else(|| HwError::ModuleMissing(name.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pin_is_a_whole_hash_of_an_official_release() -> HwResult<()> {
        let pins = pins()?;
        let hash = |text: &str| text.len() == 64 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        for (download, repo) in [(&pins.setup, "PawnIO.Setup"), (&pins.modules.archive, "PawnIO.Modules")] {
            assert!(hash(&download.sha256) && download.size > 0, "{repo}");
            let official = format!("https://github.com/namazso/{repo}/releases/download/{}/", download.version);
            assert!(download.url.starts_with(&official), "{}", download.url);
        }
        assert!(pins.modules.files.iter().all(|file| hash(&file.sha256) && file.size > 0));
        for name in ["LpcIO.bin", "AMDFamily17.bin", "IntelMSR.bin"] {
            assert!(pins.module(name).is_ok(), "{name}");
        }
        assert!(matches!(pins.module("RyzenSMU.bin"), Err(HwError::ModuleMissing(_))));
        Ok(())
    }
}
