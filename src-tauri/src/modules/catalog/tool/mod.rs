//! The catalog's own source: fitgirl-sync, a program of its own
//! (github.com/yilmaz-mert/fitgirl-sync) that reads the site into a database
//! of its own and answers in JSON. Its answer goes into the catalog like any
//! other source. When it runs, and how it is fetched and kept up to date, is
//! `core::source_tool`; here is what is the catalog's: its rows (`repo`) and
//! its words.
//!
//! Inside: `release` (whose program it is) · `read` (its answers, pure) · `model`.

pub mod model;
mod read;
#[cfg(test)]
mod real_tests;
mod release;

use std::path::PathBuf;
use std::sync::Arc;

use rusqlite::Connection;

use super::repo;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::signed_release::Trust;
use crate::core::source_tool::{Machine, Shelf, SourceTool, Standing, Step, Stored, ToolFault};
use model::{CatalogToolState, ToolStep};

pub use crate::core::source_tool::{Outcome, Why, Windows};

/// Stands where the other sources have their address.
const SOURCE: &str = "fitgirl-sync:";
const SOURCE_NAME: &str = "FitGirl Repacks";

type Tell = Box<dyn Fn(Option<ToolStep>) + Send + Sync>;

pub type Tool<M> = SourceTool<M, Games>;

/// Where the tool's answers go.
pub struct Games {
    pub source_id: i64,
    tell: Tell,
}

/// `root`: the folder of the tool's files. Blocking (one row in the database).
pub fn open(db: Db, root: PathBuf, tell: Tell) -> AppResult<Tool<Windows>> {
    open_with(db, Windows::new(&release::SPEC), root, release::signed, tell)
}

fn open_with<M: Machine>(db: Db, machine: M, root: PathBuf, trust: Trust, tell: Tell) -> AppResult<Tool<M>> {
    let now = machine.now();
    let source_id = db.run_blocking(|c| repo::ensure_tool_source(c, SOURCE, SOURCE_NAME, now))?;
    Ok(SourceTool::new(db, machine, Games { source_id, tell }, &release::SPEC, root, trust))
}

pub async fn state<M: Machine>(tool: &Arc<Tool<M>>) -> AppResult<CatalogToolState> {
    let row = tool.db().run(|c| repo::tool_row(c)).await?;
    Ok(CatalogToolState {
        source_id: tool.shelf().source_id,
        step: tool.step().map(Into::into),
        ready: row.first_read_at.is_some(),
        version: tool.version().await?,
        switched_off: row.switched_off,
    })
}

impl Shelf for Games {
    const ANSWERS: &'static [&'static str] = &["list", "magnets"];
    const DATABASE: &'static str = "fitgirl.db";

    fn standing(&self, c: &Connection) -> AppResult<Standing> {
        let row = repo::tool_row(c)?;
        Ok(Standing { enabled: row.enabled, failed: row.failed, first_read_at: row.first_read_at, next_run_at: row.next_run_at })
    }

    fn store(&self, db: &Db, answers: &[Vec<u8>], now: i64, next: i64) -> AppResult<Stored> {
        let [list, magnets] = answers else { return Err(self.words(ToolFault::Failed)) };
        let archive = read::read(list, magnets).map_err(|why| self.words(why.fault()))?;
        let (added, changed) = db.run_blocking(|c| repo::store_tool(c, self.source_id, SOURCE_NAME, &archive.items, &archive.cursor, now, next))?;
        Ok(Stored { added, changed })
    }

    fn failed(&self, c: &Connection, err: &AppError, now: i64, next: i64) -> AppResult<()> {
        repo::set_error(c, self.source_id, &err.to_string(), err.code().as_ref(), now)?;
        repo::set_next_run(c, next)
    }

    fn words(&self, fault: ToolFault) -> AppError {
        model::words(fault)
    }

    fn show(&self, step: Option<Step>) {
        (self.tell)(step.map(Into::into));
    }
}

#[cfg(test)]
mod tests;
