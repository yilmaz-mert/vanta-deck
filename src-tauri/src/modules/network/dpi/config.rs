//! The service's folder `%ProgramData%\Vanta Deck\dpi\`, as the app sees it:
//! writes `config.json` (the service follows it within a second), reads
//! `status.json`, reads and edits `auto-learned.json`. All of it through the
//! service's own library, so both sides mean the same.

use std::io::{self, Read};
use std::path::PathBuf;

use vanta_dpi_service::auto_list::AutoList;
use vanta_dpi_service::config::Config;
use vanta_dpi_service::runtime::{AUTO_LIST_FILE, CONFIG_FILE, STATUS_FILE, Status, open_data_file, write_json};
use vanta_dpi_service::strategy::QuicDropMode;

use super::model::{DomainRow, DpiSettings, DpiSetupError, Tier};

/// More than any of the files may hold.
const MAX_READ: u64 = 2 * 1024 * 1024;

/// The config for these settings. Discord's voice and QUIC are always written
/// out: the switches mean the same with every profile.
pub fn build(settings: &DpiSettings, rows: &[DomainRow]) -> Config {
    let own = |tier| rows.iter().filter(|r| !r.builtin && r.tier == tier).map(|r| r.domain.clone()).collect();
    Config {
        profile: settings.profile,
        scope_mode: settings.scope_mode,
        auto_learn: settings.auto_learn,
        quic_drop_mode: Some(if settings.quic_drop { QuicDropMode::All443 } else { QuicDropMode::None }),
        discord_udp_voice: Some(settings.discord_udp_voice),
        exclude: own(Tier::Exclude),
        include: own(Tier::Include),
        disabled_defaults: rows.iter().filter(|r| r.builtin && !r.enabled).map(|r| r.domain.clone()).collect(),
        ..Config::default()
    }
}

/// The files of one folder.
#[derive(Debug, Clone)]
pub struct DataDir(PathBuf);

impl DataDir {
    #[cfg(test)]
    pub fn new(dir: PathBuf) -> Self {
        Self(dir)
    }

    /// The installed service's folder.
    pub fn installed() -> Self {
        let shared = std::env::var_os("ProgramData").unwrap_or_else(|| "C:\\ProgramData".into());
        Self(PathBuf::from(shared).join(r"Vanta Deck\dpi"))
    }

    fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        open_data_file(&self.0.join(name))?.take(MAX_READ).read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    /// The config in place, if it can be read.
    pub fn config(&self) -> Option<Config> {
        Config::parse(&self.read(CONFIG_FILE).ok()?).ok()
    }

    /// Checked first: the service refuses a config with one bad entry.
    pub fn write_config(&self, config: &Config) -> Result<(), DpiSetupError> {
        config.policy().map_err(|err| DpiSetupError::Service { code: err.code().to_owned(), message: err.to_string() })?;
        write_json(&self.0.join(CONFIG_FILE), config).map(drop).map_err(|err| {
            tracing::warn!(error = %err, "could not write the DPI service's config");
            DpiSetupError::ConfigNotWritten
        })
    }

    pub fn status(&self) -> Option<Status> {
        serde_json::from_slice(&self.read(STATUS_FILE).ok()?).ok()
    }

    /// Missing or unreadable: nothing learned.
    pub fn learned(&self) -> AutoList {
        self.read(AUTO_LIST_FILE).ok().and_then(|bytes| AutoList::parse(&bytes).ok()).unwrap_or_default()
    }

    /// Takes a learned name off the file, which the service follows. Nothing
    /// to do when it is not there.
    pub fn forget(&self, domain: &str) -> Result<(), DpiSetupError> {
        let mut list = self.learned();
        let before = list.domains.len();
        list.domains.retain(|entry| entry.domain != domain);
        if list.domains.len() == before {
            return Ok(());
        }
        write_json(&self.0.join(AUTO_LIST_FILE), &list).map(drop).map_err(|err| {
            tracing::warn!(error = %err, "could not rewrite the learned list");
            DpiSetupError::ListNotWritten
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use vanta_dpi_service::domains::{Decision, ScopeMode};
    use vanta_dpi_service::profiles::Profile;
    use vanta_dpi_service::strategy::DiscordUdpVoice;

    use super::*;
    use crate::core::error::AppResult;
    use crate::core::test_support::scratch;

    fn rows() -> Vec<DomainRow> {
        let row = |domain: &str, tier, builtin, enabled| DomainRow { domain: domain.into(), tier, builtin, enabled };
        vec![
            row("kept.example", Tier::Exclude, false, true),
            row("open.example", Tier::Include, false, true),
            row("ea.com", Tier::Exclude, true, false),
        ]
    }

    #[test]
    fn the_default_settings_are_the_field_tested_config() -> Result<(), Box<dyn std::error::Error>> {
        let policy = build(&DpiSettings::default(), &[]).policy()?;
        assert_eq!(Some(policy.strategy), Profile::TurkeyBalanced.strategy());
        assert!(policy.auto_learn);
        Ok(())
    }

    #[test]
    fn every_setting_reaches_the_service() -> Result<(), Box<dyn std::error::Error>> {
        let settings = DpiSettings {
            profile: Profile::TurkeyMinimal,
            scope_mode: ScopeMode::AllExceptExcluded,
            auto_learn: false,
            quic_drop: true,
            discord_udp_voice: true,
            start_on_boot: true,
        };
        let policy = build(&settings, &rows()).policy()?;
        assert_eq!((policy.strategy.quic_drop_mode, policy.strategy.discord_udp_voice), (QuicDropMode::All443, Some(DiscordUdpVoice::USUAL)));
        assert!(!policy.auto_learn);
        for (host, decision) in [
            ("a.kept.example", Decision::Excluded),
            ("open.example", Decision::Bypass),
            ("ea.com", Decision::Bypass),
            ("turkiye.gov.tr", Decision::Excluded),
        ] {
            assert_eq!(policy.matcher.decide(host), decision, "{host}");
        }
        // The switch means the same with a profile that has it built in.
        let off = DpiSettings { profile: Profile::TurkeyFakeTtlLow, ..DpiSettings::default() };
        assert_eq!(build(&off, &[]).policy()?.strategy.discord_udp_voice, None);
        Ok(())
    }

    #[test]
    fn the_config_is_replaced_whole_and_a_bad_one_never_written() -> AppResult<()> {
        let root = scratch("dpi-config")?;
        let dir = DataDir::new(root.clone());
        let first = build(&DpiSettings::default(), &rows());
        dir.write_config(&first)?;
        assert_eq!(dir.config(), Some(first.clone()));
        let mut bad = first.clone();
        bad.include.push("not a name".into());
        assert!(dir.write_config(&bad).is_err());
        assert_eq!(dir.config(), Some(first), "the one in place stays");
        assert_eq!(fs::read_dir(&root)?.count(), 1, "no temporary file stays");
        let gone = DataDir::new(root.join("gone")).write_config(&build(&DpiSettings::default(), &[]));
        assert_eq!(gone, Err(DpiSetupError::ConfigNotWritten));
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn a_learned_name_can_be_taken_off_the_file() -> AppResult<()> {
        let root = scratch("dpi-learned")?;
        let dir = DataDir::new(root.clone());
        assert!(dir.learned().domains.is_empty() && dir.status().is_none());
        dir.forget("a.net")?;
        let two = r#"{"domains":[{"domain":"a.net","learnedAt":1,"reason":"tcp_reset"},{"domain":"b.net","learnedAt":2,"reason":"no_answer"}]}"#;
        fs::write(root.join(AUTO_LIST_FILE), two)?;
        dir.forget("a.net")?;
        assert_eq!(dir.learned().domains.iter().map(|d| d.domain.as_str()).collect::<Vec<_>>(), ["b.net"]);
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
