//! `bios-backup.json`: how the BIOS had set up its fans before the service
//! touched the first one.
//!
//! # Rules
//! - The file is on the disk **before** the first register is written; without
//!   it no fan is taken over.
//! - `active` says that fans may not be the BIOS's at this moment. It is
//!   cleared only once every one of them is.
//! - A service that starts and finds it set, since the same start of Windows,
//!   follows one that was killed: it restores those registers before anything
//!   else, and does not take the killed one's values for the BIOS's. After a
//!   new start of Windows the BIOS has set its registers itself.
//! - Only a fan that is in it may be written to ([`Failsafe::fan`]).

use serde::{Deserialize, Serialize};

use crate::backend::HardwareBackend;
use crate::error::HwResult;
use crate::files::{BIOS_BACKUP_FILE, Files};
use crate::model::FanId;

/// A file of another version is not understood and its fans not given back:
/// a new field is optional instead.
const VERSION: u32 = 1;
/// Windows derives its start time from a clock that may be set.
const SAME_BOOT_SECS: u64 = 60;

/// Which start of Windows this is.
#[derive(Debug, Clone, Copy)]
pub struct Boot {
    /// When, unix seconds. Moves when the clock is set.
    pub time: u64,
    /// Windows' own count of its starts; `None`: it does not say.
    pub id: Option<u32>,
}

impl Boot {
    fn is_of(self, backup: &BiosBackup) -> bool {
        match (self.id, backup.boot_id) {
            (Some(this), Some(saved)) => this == saved,
            _ => backup.boot_time.abs_diff(self.time) <= SAME_BOOT_SECS,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BiosBackup {
    pub version: u32,
    /// When Windows started, unix seconds.
    pub boot_time: u64,
    #[serde(default)]
    pub boot_id: Option<u32>,
    pub active: bool,
    pub fans: Vec<FanBackup>,
}

/// One fan's control registers, in the order they are to be written back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FanBackup {
    pub fan: FanId,
    /// The chip's id, so that nothing is written to another one.
    pub chip: u16,
    pub registers: Vec<SavedRegister>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedRegister {
    pub register: u16,
    pub value: u8,
    /// The bits that belong to this fan; the others may be another fan's.
    pub mask: u8,
}

#[derive(Debug)]
pub struct Failsafe {
    files: Files,
    boot: Boot,
    backup: Option<BiosBackup>,
    /// Of a service that was killed; not undone yet.
    left_behind: Option<BiosBackup>,
}

impl Failsafe {
    pub fn new(files: Files, boot: Boot) -> Self {
        let left_behind =
            files.read_data::<BiosBackup>(BIOS_BACKUP_FILE).filter(|left| left.version == VERSION && left.active && boot.is_of(left));
        Self { files, boot, backup: None, left_behind }
    }

    /// Undoes what a killed service left behind. Until that worked no fan is
    /// taken over: its registers would be saved as the BIOS's.
    pub fn recover(&mut self, backend: &mut dyn HardwareBackend) -> HwResult<()> {
        let Some(left) = &self.left_behind else { return Ok(()) };
        // One that fails must not keep the others from being given back.
        left.fans.iter().map(|fan| backend.restore(fan)).fold(Ok(()), Result::and)?;
        // Kept: these are the BIOS's values, read when it still had the fans.
        self.backup = self.left_behind.take();
        self.set_active(false)
    }

    /// Call before every write to a fan; costs nothing after the first.
    pub fn arm(&mut self, backend: &mut dyn HardwareBackend) -> HwResult<()> {
        self.recover(backend)?;
        if self.backup.is_none() {
            let Boot { time, id } = self.boot;
            self.backup = Some(BiosBackup { version: VERSION, boot_time: time, boot_id: id, active: false, fans: backend.backup()? });
        }
        self.set_active(true)
    }

    pub fn fan(&self, id: &str) -> Option<&FanBackup> {
        self.backup.as_ref()?.fans.iter().find(|fan| fan.fan == id)
    }

    /// Every fan is the BIOS's again.
    pub fn disarm(&mut self) -> HwResult<()> {
        self.set_active(false)
    }

    fn set_active(&mut self, active: bool) -> HwResult<()> {
        let Some(backup) = &mut self.backup else { return Ok(()) };
        if backup.active == active {
            return Ok(());
        }
        let changed = BiosBackup { active, ..backup.clone() };
        self.files.write_data(BIOS_BACKUP_FILE, &changed)?;
        *backup = changed;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::mock::MockBackend;
    use crate::error::HwError;
    use crate::files::tests::TempDir;

    const BOOT: Boot = Boot { time: 1_700_000_000, id: Some(176) };

    fn saved(dir: &TempDir) -> Option<BiosBackup> {
        dir.files().read_data(BIOS_BACKUP_FILE)
    }

    #[test]
    fn the_backup_is_written_once_with_the_bioss_values() -> HwResult<()> {
        let dir = TempDir::new("arm").map_err(HwError::ReadConfig)?;
        let mut backend = MockBackend::with_fans(&["a/0", "a/1"]);
        let mut failsafe = Failsafe::new(dir.files(), BOOT);
        failsafe.arm(&mut backend)?;
        let first = saved(&dir);
        assert!(first.as_ref().is_some_and(|b| b.active && b.fans.len() == 2 && b.boot_time == BOOT.time && b.boot_id == BOOT.id));
        backend.set_duty("a/0", 100)?;
        failsafe.arm(&mut backend)?;
        assert_eq!(saved(&dir), first, "not overwritten with our own values");
        failsafe.disarm()?;
        assert!(saved(&dir).is_some_and(|b| !b.active));
        failsafe.arm(&mut backend)?;
        assert!(saved(&dir).is_some_and(|b| b.active), "taken over again");
        Ok(())
    }

    #[test]
    fn without_a_file_nothing_is_taken_over() -> HwResult<()> {
        let dir = TempDir::new("no-dir").map_err(HwError::ReadConfig)?;
        let files = Files::new(dir.0.join("config.json"), dir.0.join("missing"));
        let mut failsafe = Failsafe::new(files, BOOT);
        let mut backend = MockBackend::with_fans(&["a/0"]);
        assert!(matches!(failsafe.arm(&mut backend), Err(HwError::WriteFile(..))));
        assert!(matches!(failsafe.arm(&mut backend), Err(HwError::WriteFile(..))), "nor at the second try");
        Ok(())
    }

    #[test]
    fn a_killed_service_is_cleaned_up_after() -> HwResult<()> {
        let dir = TempDir::new("recover").map_err(HwError::ReadConfig)?;
        let mut backend = MockBackend::with_fans(&["a/0"]);
        let mut killed = Failsafe::new(dir.files(), BOOT);
        killed.arm(&mut backend)?;
        backend.set_duty("a/0", 35)?;
        drop(killed);

        let mut next = Failsafe::new(dir.files(), Boot { time: BOOT.time + 2, ..BOOT });
        next.recover(&mut backend)?;
        assert!(backend.is_bios("a/0"));
        assert!(saved(&dir).is_some_and(|b| !b.active));
        backend.set_duty("a/0", 80)?;
        next.arm(&mut backend)?;
        assert!(next.fan("a/0").is_some_and(|f| f.registers.iter().all(|r| r.value == MockBackend::BIOS_VALUE)));
        Ok(())
    }

    #[test]
    fn until_a_killed_service_is_undone_no_fan_is_taken() -> HwResult<()> {
        let dir = TempDir::new("recover-later").map_err(HwError::ReadConfig)?;
        let mut backend = MockBackend::with_fans(&["a/0"]);
        Failsafe::new(dir.files(), BOOT).arm(&mut backend)?;
        backend.set_duty("a/0", 35)?;

        let mut next = Failsafe::new(dir.files(), BOOT);
        backend.fail(true);
        assert!(next.recover(&mut backend).is_err() && next.arm(&mut backend).is_err());
        assert!(next.fan("a/0").is_none() && saved(&dir).is_some_and(|b| b.active));
        backend.fail(false);
        next.arm(&mut backend)?;
        assert!(backend.is_bios("a/0") && next.fan("a/0").is_some_and(|f| f.registers.iter().all(|r| r.value == MockBackend::BIOS_VALUE)));
        Ok(())
    }

    #[test]
    fn after_a_restart_of_windows_the_old_values_are_not_written() -> HwResult<()> {
        let dir = TempDir::new("reboot").map_err(HwError::ReadConfig)?;
        let mut backend = MockBackend::with_fans(&["a/0"]);
        Failsafe::new(dir.files(), BOOT).arm(&mut backend)?;
        for later in [Boot { time: BOOT.time + 3600, id: Some(177) }, Boot { time: BOOT.time + 3600, id: None }, Boot { time: BOOT.time + 5, id: Some(177) }] {
            let mut next = Failsafe::new(dir.files(), later);
            next.recover(&mut backend)?;
            assert_eq!(backend.restores(), 0);
            assert!(next.fan("a/0").is_none(), "read anew");
        }
        Ok(())
    }

    /// The time zone, a time server or a person moved the clock meanwhile.
    #[test]
    fn a_clock_that_was_set_does_not_hide_a_killed_service() -> HwResult<()> {
        let dir = TempDir::new("clock").map_err(HwError::ReadConfig)?;
        let mut backend = MockBackend::with_fans(&["a/0"]);
        Failsafe::new(dir.files(), BOOT).arm(&mut backend)?;
        backend.set_duty("a/0", 0)?;
        let mut next = Failsafe::new(dir.files(), Boot { time: BOOT.time + 3 * 3600, ..BOOT });
        next.recover(&mut backend)?;
        assert!(backend.is_bios("a/0") && backend.restores() == 1);
        Ok(())
    }

    #[test]
    fn a_backup_of_an_older_version_is_still_put_back() -> HwResult<()> {
        let dir = TempDir::new("old-backup").map_err(HwError::ReadConfig)?;
        let mut backend = MockBackend::with_fans(&["a/0"]);
        Failsafe::new(dir.files(), Boot { id: None, ..BOOT }).arm(&mut backend)?;
        backend.set_duty("a/0", 35)?;
        let path = dir.0.join(BIOS_BACKUP_FILE);
        let text = std::fs::read_to_string(&path).map_err(HwError::ReadConfig)?;
        let mut old: serde_json::Value = serde_json::from_str(&text).map_err(|err| HwError::InvalidConfig(err.to_string()))?;
        assert!(old.as_object_mut().is_some_and(|fields| fields.remove("bootId").is_some()));
        std::fs::write(&path, old.to_string()).map_err(HwError::ReadConfig)?;
        Failsafe::new(dir.files(), BOOT).recover(&mut backend)?;
        assert!(backend.is_bios("a/0"));
        Ok(())
    }
}
