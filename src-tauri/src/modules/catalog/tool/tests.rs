//! The tool against a machine that asks nobody: neither the site nor GitHub.

use std::collections::VecDeque;
use std::fs;
use std::sync::atomic::{AtomicI64, Ordering};

use super::read::tests::{answer, link, post};
use super::release::tests::note;
use super::*;
use crate::core::net::NetError;
use crate::core::released_program::tests::{put, trusting};
use crate::core::test_support::scratch;

const NOW: i64 = 1_800_000_000;

/// `newest`: the version GitHub has. Programs that say `broken` do not run.
struct Fake {
    now: AtomicI64,
    newest: Mutex<Option<(String, u32, &'static str)>>,
    /// What the next `sync`s say; well when there is nothing here.
    syncs: Mutex<VecDeque<Failure>>,
    games: Mutex<(String, Vec<&'static str>)>,
    asked: Mutex<Vec<String>>,
}

fn held<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Machine for Fake {
    async fn newest(&self) -> AppResult<(Vec<u8>, Vec<u8>)> {
        held(&self.asked).push("newest".into());
        let newest = held(&self.newest).clone();
        let (version, contract, program) = newest.ok_or(NetError::Connect)?;
        Ok((note(&version, contract, program.as_bytes()), b"signed".to_vec()))
    }

    async fn fetch(&self, download: &Download) -> AppResult<Vec<u8>> {
        let program = held(&self.newest).as_ref().map(|(_, _, program)| program.as_bytes().to_vec()).unwrap_or_default();
        Ok(if download.name == release::SPEC.program { program } else { download.name.clone().into_bytes() })
    }

    fn run(&self, program: &Path, command: &str, database: &Path, _: &Running, progress: &mut dyn FnMut(Progress)) -> Result<Vec<u8>, Failure> {
        // `0.4.0.new`: it has not proved itself yet.
        let version = program.parent().and_then(Path::file_name).map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        held(&self.asked).push(format!("{version} {command}"));
        if fs::read(program).is_ok_and(|bytes| bytes == b"broken") {
            return Err(Failure::Broken);
        }
        let (cursor, games) = held(&self.games).clone();
        match command {
            "sync" => {
                progress(Progress { posts: 100, total: Some(200), games: Some(90) });
                if let Some(failure) = held(&self.syncs).pop_front() {
                    return Err(failure);
                }
                fs::write(database, "x").map_err(|_| Failure::Broken)?;
                Ok(answer(&cursor, &[]))
            }
            "list" => Ok(answer(&cursor, &(1..).zip(games).map(|(id, title)| post(id, title)).collect::<Vec<_>>())),
            "magnets" => Ok(answer(&cursor, &[link(1, 'c', "")])),
            _ => Err(Failure::Said("no_data".into())),
        }
    }

    fn now(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }
}

struct World {
    root: PathBuf,
    tool: Arc<Tool<Fake>>,
    steps: Arc<Mutex<Vec<Option<ToolStep>>>>,
}

impl World {
    fn new() -> AppResult<Self> {
        let root = scratch("fitgirl-tool")?;
        let fake = Fake {
            now: AtomicI64::new(NOW),
            newest: Mutex::new(Some(("0.3.0".into(), 1, "first"))),
            syncs: Mutex::default(),
            games: Mutex::new(("a:1".into(), vec!["One – v1.0", "Two"])),
            asked: Mutex::default(),
        };
        let steps = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&steps);
        let tool = Arc::new(Tool::new(Db::open_in_memory()?, fake, root.clone(), trusting, Box::new(move |step| held(&seen).push(step)))?);
        Ok(Self { root, tool, steps })
    }

    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *held(&self.tool.machine.asked))
    }

    fn fails(&self, code: &str) {
        held(&self.tool.machine.syncs).push_back(Failure::Said(code.into()));
    }

    fn publishes(&self, version: &str, contract: u32, program: &'static str) {
        *held(&self.tool.machine.newest) = Some((version.into(), contract, program));
    }

    fn later(&self, secs: i64) {
        self.tool.machine.now.fetch_add(secs, Ordering::SeqCst);
    }

    async fn error(&self) -> AppResult<Option<String>> {
        let id = self.tool.source_id;
        Ok(self.tool.db.run(move |c| repo::source(c, id)).await?.last_error_code.map(|code| code.code))
    }

    async fn titles(&self) -> AppResult<Vec<String>> {
        self.tool.db.run(|c| Ok(c.prepare("SELECT title FROM catalog_items ORDER BY item_key")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)).await
    }

    fn end(self) -> AppResult<()> {
        Ok(fs::remove_dir_all(self.root)?)
    }
}

#[tokio::test]
async fn the_first_time_it_is_downloaded_and_reads_everything() -> AppResult<()> {
    let world = World::new()?;
    assert!(world.tool.page_opened().await? && !world.tool.due().await?, "nothing runs by itself before the page was opened");
    assert_eq!(world.tool.run(Why::Page).await, Outcome::Updated(2));
    assert_eq!(world.asked(), ["newest", "0.3.0.new status", "0.3.0 sync", "0.3.0 list", "0.3.0 magnets"]);
    assert_eq!(world.titles().await?, ["One – v1.0", "Two"]);
    let phases: Vec<_> = held(&world.steps).iter().map(|step| step.map(|step| (step.phase, step.posts))).collect();
    let reading = |posts| Some((ToolPhase::Reading, posts));
    assert_eq!(phases, [Some((ToolPhase::Downloading, 0)), Some((ToolPhase::Downloading, 0)), reading(0), reading(100), Some((ToolPhase::Storing, 0)), None]);
    let state = world.tool.state().await?;
    assert_eq!((state.ready, state.step, state.version.as_deref()), (true, None, Some("0.3.0")));
    assert!(!world.tool.page_opened().await? && !world.tool.due().await?);
    world.later(DAY + SPREAD);
    assert!(world.tool.due().await?);

    // The site renames one, which stays the same entry, and has a new one.
    *held(&world.tool.machine.games) = ("a:3".into(), vec!["One – v1.1", "Two", "Three"]);
    assert_eq!(world.tool.run(Why::Daily { may_ask: true }).await, Outcome::Updated(1));
    assert_eq!(world.titles().await?, ["One – v1.1", "Two", "Three"]);
    assert_eq!(world.asked(), ["newest", "0.3.0 sync", "0.3.0 list", "0.3.0 magnets"]);
    assert_eq!(world.tool.run(Why::User).await, Outcome::Unchanged);
    assert_eq!(world.asked().first().map(String::as_str), Some("0.3.0 sync"), "GitHub is not asked when all is well");
    world.end()
}

#[tokio::test]
async fn a_failure_keeps_the_catalog_and_is_tried_again_hours_later() -> AppResult<()> {
    let world = World::new()?;
    world.fails("blocked");
    assert_eq!(world.tool.run(Why::Page).await, Outcome::Failed);
    assert_eq!(world.error().await?.as_deref(), Some("catalogTool.refused"));
    assert!(!world.tool.page_opened().await?, "the page shows what happened instead");
    world.later(AFTER_FAILURE);
    assert!(world.tool.page_opened().await?);
    assert_eq!(world.tool.run(Why::User).await, Outcome::Updated(2));
    assert_eq!(world.error().await?, None);

    world.later(DAY + SPREAD);
    for (code, shown) in [("unreachable", "unreachable"), ("unexpected_answer", "refused"), ("format_changed", "siteChanged"), ("internal", "failed"), ("something new", "failed")] {
        world.fails(code);
        assert_eq!(world.tool.run(Why::Daily { may_ask: false }).await, Outcome::Failed);
        assert_eq!(world.error().await?, Some(format!("catalogTool.{shown}")));
        assert_eq!(world.titles().await?.len(), 2);
    }
    assert!(!world.tool.due().await?);
    world.later(AFTER_FAILURE);
    assert!(world.tool.due().await?);
    world.later(-30 * DAY);
    assert!(world.tool.due().await?, "the clock was wrong and is right again");
    world.end()
}

#[tokio::test]
async fn a_new_version_takes_over_once_it_has_answered() -> AppResult<()> {
    let world = World::new()?;
    world.tool.run(Why::Page).await;
    world.asked();
    world.fails("format_changed");
    world.tool.run(Why::Daily { may_ask: false }).await;
    assert!(!world.asked().contains(&"newest".to_owned()), "the user does not want it to look");

    // It does not run here: the old one goes on, and it is not fetched again.
    world.publishes("0.4.0", 1, "broken");
    world.fails("format_changed");
    assert_eq!(world.tool.run(Why::User).await, Outcome::Failed);
    assert_eq!(world.asked(), ["newest", "0.4.0.new status", "0.3.0 sync"]);
    assert!(!world.root.join("0.4.0").exists() && !world.root.join("0.4.0.new").exists());
    world.fails("format_changed");
    world.tool.run(Why::User).await;
    assert_eq!(world.asked(), ["newest", "0.3.0 sync"]);

    world.publishes("0.4.1", 1, "second");
    assert_eq!(world.tool.run(Why::User).await, Outcome::Unchanged);
    assert_eq!(world.asked(), ["newest", "0.4.1.new status", "0.4.1 sync", "0.4.1 list", "0.4.1 magnets"]);
    assert!(!world.root.join("0.3.0").exists());

    // Never back, and not without a newer Vanta Deck.
    world.publishes("0.3.5", 1, "older");
    world.tool.run(Why::Daily { may_ask: true }).await;
    assert_eq!(world.asked().get(1).map(String::as_str), Some("0.4.1 sync"));
    world.publishes("1.0.0", 2, "third");
    assert_eq!(world.tool.run(Why::Daily { may_ask: true }).await, Outcome::Unchanged, "the one we have still works");
    world.fails("format_changed");
    world.tool.run(Why::Daily { may_ask: true }).await;
    assert_eq!(world.error().await?.as_deref(), Some("catalogTool.needsApp"));
    world.end()
}

#[tokio::test]
async fn without_a_tool_the_reason_is_told() -> AppResult<()> {
    let world = World::new()?;
    *held(&world.tool.machine.newest) = None;
    assert_eq!(world.tool.run(Why::Page).await, Outcome::Failed);
    assert_eq!(world.error().await?.as_deref(), Some("net.connect"));
    world.publishes("1.0.0", 2, "third");
    world.tool.run(Why::User).await;
    assert_eq!(world.error().await?.as_deref(), Some("catalogTool.needsApp"));
    world.publishes("0.3.0", 1, "broken");
    world.tool.run(Why::User).await;
    assert_eq!(world.error().await?.as_deref(), Some("catalogTool.failed"));
    assert!(world.tool.state().await?.version.is_none());
    world.publishes("0.3.0", 1, "first");
    assert_eq!(world.tool.run(Why::User).await, Outcome::Updated(2), "tried again when there is none");
    world.end()
}

/// A virus scanner took the program, and the newer release was withdrawn.
#[tokio::test]
async fn an_older_version_never_takes_the_place_of_a_newer_one() -> AppResult<()> {
    let world = World::new()?;
    put(&world.tool.package, "0.4.0", "second")?;
    fs::remove_file(world.root.join("0.4.0").join(release::SPEC.program))?;
    assert_eq!(world.tool.run(Why::Page).await, Outcome::Failed);
    assert_eq!(world.error().await?.as_deref(), Some("catalogTool.antivirus"));
    assert_eq!(world.asked(), ["newest"]);
    world.publishes("0.4.0", 1, "second");
    assert_eq!(world.tool.run(Why::User).await, Outcome::Updated(2), "the same one may come again");
    world.end()
}

/// Vanta Deck was killed in the middle of a reading, and the tool goes on without it.
#[tokio::test]
async fn a_reading_that_was_left_behind_is_waited_for() -> AppResult<()> {
    let world = World::new()?;
    world.fails("busy");
    world.fails("busy");
    assert_eq!(world.tool.run(Why::Page).await, Outcome::Updated(2));
    assert_eq!(world.asked().iter().filter(|asked| asked.ends_with("sync")).count(), 3);
    for _ in 0..=BUSY_TRIES {
        world.fails("busy");
    }
    assert_eq!(world.tool.run(Why::User).await, Outcome::Failed, "but not for ever");
    world.end()
}

#[tokio::test]
async fn a_database_it_cannot_read_starts_over_once() -> AppResult<()> {
    let world = World::new()?;
    put(&world.tool.package, "0.3.0", "first")?;
    fs::write(&world.tool.database, "damaged")?;
    world.fails("newer_database");
    assert_eq!(world.tool.run(Why::Page).await, Outcome::Updated(2));
    assert_eq!(world.asked(), ["0.3.0 sync", "0.3.0 sync", "0.3.0 list", "0.3.0 magnets"]);
    world.fails("database");
    world.fails("database");
    assert_eq!(world.tool.run(Why::User).await, Outcome::Failed);
    assert_eq!(world.titles().await?.len(), 2);
    world.end()
}

#[test]
fn the_database_goes_with_its_side_files() -> AppResult<()> {
    let root = scratch("fitgirl-database")?;
    for name in ["fitgirl.db", "fitgirl.db-wal", "fitgirl.db-shm", "fitgirl.db.lock"] {
        fs::write(root.join(name), "x")?;
    }
    forget(&root.join(DATABASE))?;
    forget(&root.join(DATABASE))?;
    let left: Vec<_> = fs::read_dir(&root)?.filter_map(Result::ok).map(|e| e.file_name()).collect();
    assert_eq!(left, ["fitgirl.db.lock"], "the lock may be held by another run");
    Ok(fs::remove_dir_all(root)?)
}

#[tokio::test]
async fn switched_off_it_does_nothing_and_a_stop_is_no_failure() -> AppResult<()> {
    let world = World::new()?;
    held(&world.tool.machine.syncs).push_back(Failure::Stopped);
    assert_eq!(world.tool.run(Why::Page).await, Outcome::Stopped);
    assert_eq!(world.error().await?, None);
    assert!(world.tool.page_opened().await?, "it goes on the next time");
    world.asked();
    let id = world.tool.source_id;
    world.tool.db.run(move |c| repo::set_enabled(c, id, false)).await?;
    assert!(!world.tool.page_opened().await?);
    assert_eq!(world.tool.run(Why::User).await, Outcome::Stopped);
    assert!(world.asked().is_empty());
    world.end()
}

#[tokio::test]
async fn whoever_asks_meanwhile_gets_the_same_run() -> AppResult<()> {
    let world = World::new()?;
    let (first, second) = tokio::join!(world.tool.run(Why::Page), world.tool.run(Why::User));
    assert_eq!((first, second), (Outcome::Updated(2), Outcome::Updated(2)));
    assert_eq!(world.asked().iter().filter(|asked| asked.ends_with("sync")).count(), 1);
    world.end()
}
