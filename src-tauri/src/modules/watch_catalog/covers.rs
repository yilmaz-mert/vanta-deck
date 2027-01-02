//! Covers, fetched when a card is on screen and never before.
//!
//! The newest request names the cards that are shown now and takes the place
//! of what still waited. A picture that is not there is asked for again after
//! a week (`repo`), one whose server did not answer after some minutes. They
//! come over `https` from public addresses only (`core::net`); the webview
//! gets the path of the stored copy.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::repo;
use crate::core::clock::unix_now;
use crate::core::cover_file::{MAX_PICTURE_BYTES, file_stem, shrink, write_atomically};
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::net::{self, NetError, Validators};

const AT_ONCE: usize = 6;
const FAILURE_PAUSE: Duration = Duration::from_secs(5 * 60);
/// A picture this old has its row, if it gets one.
const SETTLED: Duration = Duration::from_secs(60 * 60);

/// An entry's id, and where its cover is now (`None`: it has none).
type Tell = Box<dyn Fn(&str, Option<&str>) + Send + Sync>;

#[derive(Clone)]
pub struct Covers(Arc<Inner>);

struct Inner {
    db: Db,
    http: reqwest::Client,
    dir: PathBuf,
    queue: Mutex<Queue>,
    tell: Tell,
}

#[derive(Default)]
pub struct Queue {
    waiting: VecDeque<String>,
    running: HashSet<String>,
    failed: HashMap<String, Instant>,
}

impl Queue {
    pub fn show(&mut self, ids: Vec<String>, now: Instant) {
        self.failed.retain(|_, at| now.saturating_duration_since(*at) < FAILURE_PAUSE);
        self.waiting = ids.into_iter().filter(|id| !self.running.contains(id) && !self.failed.contains_key(id)).collect();
    }

    pub fn next(&mut self) -> Option<String> {
        if self.running.len() >= AT_ONCE {
            return None;
        }
        let id = self.waiting.pop_front()?;
        self.running.insert(id.clone());
        Some(id)
    }

    pub fn finish(&mut self, id: &str, failed: bool, now: Instant) {
        self.running.remove(id);
        if failed {
            self.failed.insert(id.to_owned(), now);
        }
    }
}

impl Covers {
    pub fn new(db: Db, http: reqwest::Client, dir: PathBuf, tell: Tell) -> Self {
        Self(Arc::new(Inner { db, http, dir, queue: Mutex::default(), tell }))
    }

    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.0.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The cards on screen without a cover, from the top.
    pub fn show(&self, ids: Vec<String>) {
        self.queue().show(ids, Instant::now());
        self.start_waiting();
    }

    fn start_waiting(&self) {
        loop {
            let Some(id) = self.queue().next() else { return };
            let covers = self.clone();
            tauri::async_runtime::spawn(async move {
                let found = covers.fetch(&id).await;
                covers.queue().finish(&id, found.is_err(), Instant::now());
                match found {
                    Ok(path) => (covers.0.tell)(&id, path.as_deref()),
                    Err(err) => tracing::debug!(error = %err, "a cover of the watch catalog could not be fetched"),
                }
                covers.start_waiting();
            });
        }
    }

    async fn fetch(&self, id: &str) -> AppResult<Option<String>> {
        let asked = id.to_owned();
        let Some(url) = self.0.db.run(move |c| repo::cover_to_fetch(c, &asked)).await? else { return Ok(None) };
        let bytes = match net::fetch(&self.0.http, &url, MAX_PICTURE_BYTES, &Validators::default()).await {
            Ok(fetched) => fetched.body,
            // Gone for good, or its server will not give it to us.
            Err(AppError::Net(NetError::Status(400..=428 | 430..=499) | NetError::CloudflareChallenge | NetError::TooLarge(_) | NetError::Redirect)) => None,
            Err(err) => return Err(err),
        };
        let small = match bytes {
            Some(bytes) => tauri::async_runtime::spawn_blocking(move || shrink(&bytes)).await?.ok(),
            None => None,
        };
        let path = match small {
            Some(jpeg) => {
                let path = self.0.dir.join(format!("{}.jpg", file_stem(&url)));
                write_atomically(&path, &jpeg).await?;
                Some(path.to_string_lossy().into_owned())
            }
            None => None,
        };
        let (id, stored) = (id.to_owned(), path.clone());
        self.0.db.run(move |c| repo::set_cover(c, &id, &url, stored.as_deref(), unix_now())).await?;
        Ok(path)
    }

    /// Deletes the pictures no entry has any more.
    pub async fn sweep(&self) -> AppResult<()> {
        let used = self.0.db.run(|c| repo::cover_paths(c)).await?;
        let mut files = tokio::fs::read_dir(&self.0.dir).await?;
        while let Some(file) = files.next_entry().await? {
            let path = file.path();
            // A new one is written before its row is.
            let new = file.metadata().await?.modified()?.elapsed().is_ok_and(|age| age < SETTLED);
            if !new && path.extension().is_some_and(|ext| ext == "jpg") && !used.contains(path.to_string_lossy().as_ref()) {
                tokio::fs::remove_file(path).await?;
            }
        }
        Ok(())
    }
}
