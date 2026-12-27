//! The engine with the real, pinned ClawdStage: what a fake cannot show.
//!
//! Ignored unless asked for: `VANTA_TEST_CLAWDSTAGE` names a folder with the
//! three files of its release (CI downloads them), then
//! `cargo test -p vanta-deck --lib clawdstage::real_tests -- --ignored`.
//!
//! Nothing of the user's is touched: every folder the program knows is a
//! temporary one, its hook port is any free one, and it never looks for
//! Discord: no event is ever reported to it, and whoever opens a session in
//! its folder of Claude Code pauses it first. `hooks uninstall` is NOT run:
//! it deletes ClawdStage's start with Windows from the registry, which no
//! environment variable keeps apart from the user's real one.

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::lock::{Download, Lock};
use super::model::{CardChanges, CardSettings, ClawdstageState, Live, Phase};
use super::package::Package;
use super::package::tests::trusting;
use super::release;
use super::service::{Engine, LIMITS, Machine};
use crate::core::busy::Busy;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::test_support::{scratch, shell};

/// With a hook of the user's own, and a layout nobody would write twice the same way.
const CLAUDE: &str = "{\n   \"model\": \"opus\",\n   \"hooks\": {\"PreToolUse\": [{\"matcher\": \"Bash\",\n      \"hooks\": [{\"type\": \"command\", \"command\": \"mine\"}]}]}\n}\n";

struct Apart {
    root: PathBuf,
    release: PathBuf,
}

impl Machine for Apart {
    async fn fetch(&self, download: &Download) -> AppResult<Vec<u8>> {
        let name = download.url.rsplit('/').next().unwrap_or_default();
        Ok(std::fs::read(self.release.join(name))?)
    }

    /// The same files under a later version.
    async fn newest(&self) -> AppResult<(Vec<u8>, Vec<u8>)> {
        Ok((release::tests::note(&Lock::load()?, "9.0.0", 1), b"signed".to_vec()))
    }

    fn command(&self, program: &Path, args: &[&str]) -> Command {
        if args.first() != Some(&"managed") {
            // Never the real one, see above.
            let mut command = Command::new(shell());
            command.args(["/D", "/C", "exit 1"]);
            return command;
        }
        let mut command = Command::new(program);
        command
            .args(args)
            .env("APPDATA", self.root.join("roaming"))
            .env("LOCALAPPDATA", self.root.join("local"))
            .env("USERPROFILE", self.root.join("user"))
            .env("CLAUDE_CONFIG_DIR", self.root.join("claude"))
            // Without the user's PATH there is no Claude Code to ask for its version.
            .env("PATH", shell().parent().map_or_else(PathBuf::new, Path::to_path_buf))
            .env_remove("RUST_LOG");
        command
    }
}

struct Home {
    root: PathBuf,
    engine: Arc<Engine<Apart>>,
}

impl Home {
    /// Installed and switched on, with these settings of ClawdStage's own.
    async fn on(ours: &str) -> AppResult<Self> {
        let release = std::env::var_os("VANTA_TEST_CLAWDSTAGE").map(PathBuf::from).ok_or_else(|| AppError::Io(std::io::Error::other("VANTA_TEST_CLAWDSTAGE is not set")))?;
        let root = scratch("clawd-real")?;
        let settings = root.join("roaming").join("ClawdStage");
        for folder in [settings.clone(), root.join("claude"), root.join("local"), root.join("user")] {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(settings.join("settings.json"), ours)?;
        std::fs::write(root.join("claude").join("settings.json"), CLAUDE)?;
        let package = Package::new(root.join("VantaDeck").join("modules").join("clawdstage"), Lock::load()?, trusting);
        let machine = Apart { root: root.clone(), release };
        let engine = Arc::new(Engine::new(Db::open_in_memory()?, Busy::default(), package, settings, machine, LIMITS));
        engine.install().await?;
        engine.switch(true, true).await?;
        Ok(Self { root, engine })
    }

    fn claude(&self) -> AppResult<String> {
        Ok(std::fs::read_to_string(self.root.join("claude").join("settings.json"))?)
    }

    fn ours(&self) -> AppResult<String> {
        Ok(std::fs::read_to_string(self.root.join("roaming").join("ClawdStage").join("settings.json"))?)
    }

    async fn running(&self) -> AppResult<ClawdstageState> {
        let state = self.engine.state().await?;
        assert_eq!((state.phase, &state.problem), (Phase::Running, &None));
        Ok(state)
    }

    /// An open Claude Code, as far as ClawdStage can tell: its process is this
    /// test. Its card would go to the Discord of whoever runs it.
    async fn open(&self, project: &str) -> AppResult<()> {
        assert!(self.running().await?.live.is_some_and(|live| live.paused), "pause it first");
        let sessions = self.root.join("claude").join("sessions");
        std::fs::create_dir_all(&sessions)?;
        let said = serde_json::json!({ "sessionId": project, "cwd": format!(r"C:\made-up\{project}"), "status": "idle", "entrypoint": "cli" });
        Ok(std::fs::write(sessions.join(format!("{}.json", std::process::id())), said.to_string())?)
    }

    /// The projects it knows. A changed setting makes it look around at once, if it looks at all.
    async fn projects(&self, wanted: &[&str], report_seconds: u32) -> AppResult<Vec<String>> {
        self.engine.change(&CardChanges { report_seconds: Some(report_seconds), ..CardChanges::default() }).await?;
        let until = Instant::now() + if wanted.is_empty() { Duration::from_millis(1_500) } else { Duration::from_secs(20) };
        loop {
            let known: Vec<String> = self.running().await?.live.map(|live| live.projects.into_iter().map(|project| project.name).collect()).unwrap_or_default();
            // For none to be there it has to stay so.
            if Instant::now() > until || (!wanted.is_empty() && known == wanted) {
                return Ok(known);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn done(self) -> AppResult<()> {
        self.engine.shutdown().await;
        assert_eq!(self.claude()?, CLAUDE, "Claude Code's settings are as they were, to the byte");
        Ok(std::fs::remove_dir_all(&self.root)?)
    }
}

#[tokio::test]
#[ignore = "needs the real ClawdStage (VANTA_TEST_CLAWDSTAGE)"]
async fn it_runs_adds_its_hooks_and_takes_them_out_when_its_input_closes() -> AppResult<()> {
    let home = Home::on(r#"{"port":0}"#).await?;
    let live = home.running().await?.live;
    assert!(live.as_ref().is_some_and(|live| live.hooks_agreed && live.hooks_installed && live.card.is_none() && live.problems.is_empty()));
    assert!(home.claude()?.contains("/clawdstage/hook"));

    // An idle card stays by default; the other value is saved, and 0 leads back.
    let idle = |live: Option<Live>| live.map(|live| live.card_settings.hide_idle_minutes);
    assert_eq!(idle(live), Some(0));
    for minutes in [30, 0] {
        home.engine.change(&CardChanges { hide_idle_minutes: Some(minutes), ..CardChanges::default() }).await?;
        assert_eq!(idle(home.running().await?.live), Some(minutes));
        // With the name in it, versions up to 0.0.3 do not start.
        assert_eq!(home.ours()?.contains("hideIdleMinutes"), minutes != 0);
    }

    home.engine.pause(true).await?;
    home.engine.change(&CardChanges { show_file: Some(true), report_seconds: Some(60), ..CardChanges::default() }).await?;
    home.engine.hide(r"C:\work\client", true).await?;
    let live = home.running().await?.live;
    assert!(live.as_ref().is_some_and(|live| live.paused && live.card_settings.show_file && live.card_settings.report_seconds == 60));
    assert_eq!(live.map(|live| live.hidden), Some(vec![r"C:\work\client".to_owned()]));
    home.engine.hide(r"C:\work\client", false).await?;
    assert!(home.running().await?.live.is_some_and(|live| live.hidden.is_empty()));

    let refused = |result: AppResult<()>| result.err().and_then(|err| err.code()).map(|code| code.code);
    assert_eq!(refused(home.engine.hide("src/app", true).await).as_deref(), Some("clawdstage.nothingToHide"));
    let wrong = CardChanges { discord_client_id: Some("12".into()), ..CardChanges::default() };
    assert_eq!(refused(home.engine.change(&wrong).await).as_deref(), Some("clawdstage.badApplicationId"));

    // All we do when the app ends; the same happens when it crashes.
    home.engine.close_input();
    home.engine.shutdown().await;
    assert_eq!(home.claude()?, CLAUDE);
    let state = home.engine.state().await?;
    assert_eq!((state.phase, state.hooks_may_remain), (Phase::Off, false));
    home.done().await
}

/// Paused all the time: nothing of it is to reach the Discord of whoever runs it.
#[tokio::test]
#[ignore = "needs the real ClawdStage (VANTA_TEST_CLAWDSTAGE)"]
async fn the_buttons_are_saved_refused_and_deleted() -> AppResult<()> {
    let home = Home::on(r#"{"port":0}"#).await?;
    home.engine.pause(true).await?;
    let settings = async || -> AppResult<Option<CardSettings>> { Ok(home.running().await?.live.map(|live| live.card_settings)) };
    let own = |on: bool, label: &str, url: &str| CardChanges { custom_button: Some(on), custom_button_label: Some(label.into()), custom_button_url: Some(url.into()), ..CardChanges::default() };
    let shown = |card: Option<CardSettings>| card.map(|card| (card.custom_button, card.custom_button_label.unwrap_or_default(), card.custom_button_url.unwrap_or_default()));
    let is = |on: bool, label: &str, url: &str| Some((on, label.to_owned(), url.to_owned()));

    let card = settings().await?;
    assert!(card.as_ref().is_some_and(|card| !card.clawdstage_button && !card.project_button));
    assert_eq!(shown(card), is(false, "", ""));

    let page = "https://xn--rnek-4qa.example/%C3%A7?a=1#b";
    home.engine.change(&own(true, "My website", page)).await?;
    home.engine.change(&CardChanges { clawdstage_button: Some(true), project_button: Some(true), ..CardChanges::default() }).await?;
    let card = settings().await?;
    assert!(card.as_ref().is_some_and(|card| card.clawdstage_button && card.project_button));
    assert_eq!(shown(card), is(true, "My website", page));
    assert!(home.running().await?.live.is_some_and(|live| live.project_page.is_none()), "no card, so nothing is asked");

    // Refused also while the button is off, and nothing of the request is kept.
    let long = format!("https://github.com/{}", "a".repeat(512));
    let wide = "🙂".repeat(17);
    for (on, label, url) in [(true, "", page), (true, "My website", ""), (false, "x", page), (false, "My website", "http://github.com/me"), (false, "My website", "https://me:secret@github.com/"), (true, "My website", long.as_str()), (true, wide.as_str(), page)] {
        let refused = home.engine.change(&own(on, label, url)).await.err().and_then(|err| err.code()).map(|code| code.code);
        assert_eq!(refused.as_deref(), Some("clawdstage.badButton"), "{on} {label} {url}");
    }
    assert_eq!(shown(settings().await?), is(true, "My website", page));

    // Off it keeps what was written; deleted, its names leave the file and older versions start again.
    home.engine.change(&CardChanges { custom_button: Some(false), ..CardChanges::default() }).await?;
    assert_eq!(shown(settings().await?), is(false, "My website", page));
    home.engine.change(&own(false, "", "")).await?;
    home.engine.change(&CardChanges { clawdstage_button: Some(false), project_button: Some(false), ..CardChanges::default() }).await?;
    assert_eq!(shown(settings().await?), is(false, "", ""));
    assert!(!home.ours()?.contains("Button"));
    home.done().await
}

/// Up to 0.0.4 the card stayed, and even new sessions were added to it.
#[tokio::test]
#[ignore = "needs the real ClawdStage (VANTA_TEST_CLAWDSTAGE)"]
async fn without_the_yes_it_forgets_the_open_sessions_and_looks_for_none() -> AppResult<()> {
    const NOBODY: [&str; 0] = [];
    let home = Home::on(r#"{"port":0}"#).await?;
    home.engine.pause(true).await?;
    home.open("first").await?;
    assert_eq!(home.projects(&["first"], 30).await?, ["first"]);

    home.engine.set_hooks(false).await?;
    assert_eq!(home.claude()?, CLAUDE);
    home.open("second").await?;
    assert_eq!(home.projects(&NOBODY, 40).await?, NOBODY);
    let state = home.running().await?;
    assert!(!state.agreed && state.live.is_some_and(|live| !live.hooks_agreed && !live.hooks_installed && live.card.is_none()));

    // Given again, and taken back while Claude Code's settings cannot be read: refused, and gone all the same.
    home.engine.set_hooks(true).await?;
    assert_eq!(home.projects(&["second"], 50).await?, ["second"]);
    let with_hooks = home.claude()?;
    let settings = home.root.join("claude").join("settings.json");
    std::fs::write(&settings, "{ // mine\n}")?;
    let refused = home.engine.set_hooks(false).await.err().and_then(|err| err.code()).map(|code| code.code);
    assert_eq!(refused.as_deref(), Some("clawdstage.hooksNotChanged"));
    assert_eq!(home.projects(&NOBODY, 60).await?, NOBODY);
    assert!(!home.running().await?.agreed);
    // Its end tries the hooks again.
    std::fs::write(&settings, with_hooks)?;
    home.done().await
}

#[tokio::test]
#[ignore = "needs the real ClawdStage (VANTA_TEST_CLAWDSTAGE)"]
async fn a_taken_port_and_settings_it_refuses_are_told_apart() -> AppResult<()> {
    let taken = TcpListener::bind(("127.0.0.1", 0))?;
    let home = Home::on(&format!(r#"{{"port":{}}}"#, taken.local_addr()?.port())).await?;
    let state = home.engine.state().await?;
    assert_eq!((state.phase, state.problem.map(|problem| problem.code.code).as_deref()), (Phase::Failed, Some("clawdstage.portTaken")));
    home.done().await?;

    // Taken for a misspelt `stealth`: what it was to hide would be published.
    let home = Home::on(r#"{"port":0,"stelth":[]}"#).await?;
    let problem = home.engine.state().await?.problem;
    assert_eq!(problem.as_ref().map(|problem| problem.code.code.as_str()), Some("clawdstage.startFailed"));
    assert!(problem.and_then(|problem| problem.detail).is_some_and(|said| !said.is_empty()));
    home.done().await
}

/// One that is installed apart may be newer and share the file.
#[tokio::test]
#[ignore = "needs the real ClawdStage (VANTA_TEST_CLAWDSTAGE)"]
async fn a_setting_of_a_later_version_is_kept_and_does_not_keep_it_from_starting() -> AppResult<()> {
    let home = Home::on(r#"{"port":0,"fromTheFuture":{"deep":["kept"]}}"#).await?;
    home.running().await?;
    home.engine.change(&CardChanges { show_file: Some(true), ..CardChanges::default() }).await?;
    let ours: serde_json::Value = serde_json::from_str(&home.ours()?).map_err(std::io::Error::from)?;
    assert_eq!((&ours["showFile"], &ours["fromTheFuture"]), (&true.into(), &serde_json::json!({ "deep": ["kept"] })));
    home.done().await
}

#[tokio::test]
#[ignore = "needs the real ClawdStage (VANTA_TEST_CLAWDSTAGE)"]
async fn an_update_ends_the_real_one_and_starts_the_new() -> AppResult<()> {
    let home = Home::on(r#"{"port":0}"#).await?;
    home.running().await?;
    home.engine.look_for_update().await?;
    assert!(home.running().await?.update.is_some());
    home.engine.update().await?;
    let state = home.running().await?;
    assert_eq!((state.version.as_str(), state.update), ("9.0.0", None));
    assert!(state.live.is_some_and(|live| live.hooks_agreed && live.hooks_installed));
    let dir = home.root.join("VantaDeck").join("modules").join("clawdstage");
    let left = std::fs::read_dir(&dir)?.filter_map(Result::ok).any(|file| file.file_name().to_string_lossy().ends_with(".old"));
    assert!(!left && dir.join(release::NOTE).exists());
    home.done().await
}

#[tokio::test]
#[ignore = "needs the real ClawdStage (VANTA_TEST_CLAWDSTAGE)"]
async fn removing_it_leaves_nothing_but_its_settings() -> AppResult<()> {
    let home = Home::on(r#"{"port":0}"#).await?;
    home.running().await?;
    home.engine.remove(false).await?;
    assert_eq!(home.claude()?, CLAUDE);
    assert!(!home.root.join("VantaDeck").exists());
    let ours = home.ours()?;
    assert!(ours.contains("\"manageHooks\": false") || !ours.contains("manageHooks"), "the consent is taken back: {ours}");
    home.done().await
}
