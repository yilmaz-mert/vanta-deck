//! Whose program fills the watch catalog, and where its answer goes.
//!
//! To connect it (`docs/watch-source.md`): its repository in [`repo!`], its
//! public key in `sidecars/watch-source.pub`, its licence in
//! `sidecars/watch-source.LICENSE.txt`. Until the key is there nobody is
//! trusted and nothing is fetched.

use rusqlite::Connection;

use super::read;
use super::repo;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult, ErrorCode};
use crate::core::released_program::Spec;
use crate::core::source_tool::{Machine, Shelf, SourceTool, Standing, Step, Stored, ToolFault, Windows};

/// The repository of the program on GitHub.
macro_rules! repo {
    () => {
        "yilmaz-mert/watch-source"
    };
}

pub static SPEC: Spec = Spec {
    label: "watch-source",
    key: include_str!("../../../sidecars/watch-source.pub"),
    note: "watch-source.json",
    newest: concat!("https://github.com/", repo!(), "/releases/latest/download/"),
    releases: concat!("https://github.com/", repo!(), "/releases/download/"),
    program: "watch-source.exe",
    licence: ("LICENSE.txt", include_str!("../../../sidecars/watch-source.LICENSE.txt")),
    licences: &["THIRD-PARTY-LICENSES.txt", "RUST-STANDARD-LIBRARY-LICENSES.html"],
    contract: 1,
    oldest: "0.1.0",
};

/// By the key that is compiled in.
pub fn signed(note: &[u8], signature: &[u8]) -> bool {
    SPEC.signed(note, signature)
}

/// In debug builds the program named by `VANTA_WATCH_SOURCE` runs instead of a
/// release, to try it before it has one.
pub fn machine() -> Windows {
    let machine = Windows::new(&SPEC);
    #[cfg(debug_assertions)]
    let machine = machine.or_beside(|| std::env::var_os("VANTA_WATCH_SOURCE").map(std::path::PathBuf::from).filter(|path| path.is_file()));
    machine
}

pub type Source<M> = SourceTool<M, Titles>;

/// Where its answer goes.
pub struct Titles {
    pub tell: Box<dyn Fn(Option<Step>) + Send + Sync>,
}

pub fn open<M: Machine>(db: Db, machine: M, root: std::path::PathBuf, trust: crate::core::signed_release::Trust, tell: Box<dyn Fn(Option<Step>) + Send + Sync>) -> Source<M> {
    SourceTool::new(db, machine, Titles { tell }, &SPEC, root, trust)
}

impl Shelf for Titles {
    const ANSWERS: &'static [&'static str] = &["list"];
    const DATABASE: &'static str = "watch.db";

    fn standing(&self, c: &Connection) -> AppResult<Standing> {
        let row = repo::source_row(c)?;
        Ok(Standing { enabled: true, failed: row.last_error.is_some(), first_read_at: row.first_read_at, next_run_at: row.next_run_at })
    }

    fn store(&self, db: &Db, answers: &[Vec<u8>], now: i64, next: i64) -> AppResult<Stored> {
        let [list] = answers else { return Err(self.words(ToolFault::Failed)) };
        let list = read::read(list, now).map_err(|why| self.words(why.fault()))?;
        db.run_blocking(|c| repo::store(c, &list, now, next))
    }

    fn failed(&self, c: &Connection, err: &AppError, _now: i64, next: i64) -> AppResult<()> {
        repo::set_error(c, &err.to_string(), err.code().as_ref(), next)
    }

    fn words(&self, fault: ToolFault) -> AppError {
        let (code, message) = match fault {
            ToolFault::Unreachable => ("watchSource.unreachable", "İzleme Kataloğu'nun kaynağına ulaşılamadı"),
            ToolFault::Refused => ("watchSource.refused", "İzleme Kataloğu'nun kaynağı isteği yanıtlamadı"),
            ToolFault::SiteChanged => ("watchSource.siteChanged", "İzleme Kataloğu'nun kaynağı değişti; programının yeni sürümü gerekiyor"),
            ToolFault::Signature => ("watchSource.signature", "İzleme Kataloğu'nun indirilen programı doğrulanamadı"),
            ToolFault::Antivirus => ("watchSource.antivirus", "Virüs programı İzleme Kataloğu'nun programını engelledi"),
            ToolFault::NeedsApp => ("watchSource.needsApp", "İzleme Kataloğu'nun programı daha yeni bir Vanta Deck istiyor"),
            ToolFault::Failed => ("watchSource.failed", "İzleme Kataloğu'nun programı çalışmadı"),
        };
        AppError::RemoteCoded { message: message.into(), code: ErrorCode::new(code) }
    }

    fn show(&self, step: Option<Step>) {
        (self.tell)(step);
    }
}
