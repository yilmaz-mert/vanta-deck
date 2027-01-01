//! The library of films behind its commands: one look after another at what
//! the downloads hold, and what somebody decides in between.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::group::{Called, group, told};
use super::model::{FilePlace, Kind, MediaList, PlaceTo, TitleFacts, TitlePage, VersionState};
use super::repo::{self, FileRow, Name, Title};
use super::sync::{Look, plan};
use super::view::{self, Now};
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::folder_move::{drive_is_there, resolved_or_gone};
use crate::core::held_folders::{Held, Hold};
use crate::core::links::is_link;
use crate::core::playable::{PlayFileState, PlayRole, Playable, PlayableFiles, Shelf};
use crate::core::title::plain_key;
use crate::modules::media::player::{Place, duration};

/// Where one stands in films, which the player knows. Blocking.
pub trait Stands: Send + Sync + 'static {
    fn places(&self, files: &[String]) -> AppResult<HashMap<String, Place>>;
    /// Somebody says these were watched, or were not.
    fn mark(&self, files: &[String], watched: bool) -> AppResult<()>;
}

type Clock = Box<dyn Fn() -> i64 + Send + Sync>;

const LONGEST_NAME: usize = 200;
const YEARS: std::ops::RangeInclusive<u32> = 1880..=2100;
const MOST: u32 = 9999;
/// Files whose length is read before the list is shown again.
const AT_ONCE: usize = 24;
/// Reading a byte of it brings all of it from the cloud (`FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS`).
const IN_THE_CLOUD: u32 = 0x0040_0000;

#[derive(Clone)]
pub struct Library(Arc<Inner>);

struct Inner {
    db: Db,
    films: PlayableFiles,
    places: Box<dyn Stands>,
    now: Clock,
    live: Mutex<Live>,
}

/// What the last look saw.
#[derive(Default)]
struct Live {
    ready: bool,
    states: HashMap<String, VersionState>,
    /// The folders of what is in no download.
    folders: Vec<PathBuf>,
    /// Nobody could open these to read how long they are. They are tried again
    /// once a look finds them somewhere else, or back after they were away.
    unread: HashSet<PathBuf>,
}

impl Library {
    /// Blocking (reads what is known).
    pub fn open(db: Db, films: PlayableFiles, places: impl Stands, now: Clock) -> AppResult<Self> {
        let library = Self(Arc::new(Inner { db, films, places: Box::new(places), now, live: Mutex::default() }));
        library.remember_folders()?;
        Ok(library)
    }

    fn live(&self) -> MutexGuard<'_, Live> {
        self.0.live.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn blocking<T: Send + 'static>(&self, work: impl FnOnce(&Self) -> AppResult<T> + Send + 'static) -> AppResult<T> {
        let library = self.clone();
        tauri::async_runtime::spawn_blocking(move || work(&library)).await?
    }

    // ── Looking ───────────────────────────────────────────────────────────

    /// Takes over what the downloads hold now. `missing`: files that were not
    /// there at the look before; gives those that were not there at this one
    /// for the first time. When it fails, everything stays as it was.
    pub async fn sync(&self, missing: Vec<String>) -> Vec<String> {
        let looked = self.blocking(move |library| library.take_over(&missing.into_iter().collect())).await;
        looked.unwrap_or_else(|err| {
            tracing::warn!(error = %err, "could not look at the films");
            Vec::new()
        })
    }

    fn take_over(&self, missing: &HashSet<String>) -> AppResult<Vec<String>> {
        let (films, now) = (&self.0.films, (self.0.now)());
        let listing = films.all()?;
        let kept = self.0.db.run_blocking(|c| repo::kept(c))?;
        let changes = plan(&kept, &listing, missing, &look, now);
        let (new_files, new_titles) = self.0.db.run_blocking(|c| {
            let tx = c.transaction()?;
            for pack in &changes.packs {
                repo::put_pack(&tx, pack)?;
            }
            for file in &changes.files {
                repo::put_file(&tx, file)?;
            }
            let grouped = group(&repo::kept(&tx)?, now, || uuid::Uuid::new_v4().to_string());
            for (title, name) in &grouped.titles {
                repo::add_title(&tx, title)?;
                repo::add_name(&tx, name, false)?;
            }
            for (file, title) in &grouped.placed {
                repo::belongs(&tx, file, title)?;
            }
            tx.commit()?;
            Ok((grouped.placed.len(), grouped.titles.len()))
        })?;
        if new_files > 0 {
            tracing::info!(files = new_files, titles = new_titles, "films came into the library");
        }
        {
            let mut live = self.live();
            if !live.unread.is_empty() {
                let paths = kept.files.iter().filter(|file| changes.states.get(&file.id) == Some(&VersionState::Ready)).map(|file| file.path.as_path());
                let ready: HashSet<&Path> = paths.collect();
                live.unread.retain(|path| ready.contains(path.as_path()));
            }
            (live.ready, live.states) = (listing.ready, changes.states);
        }
        self.remember_folders()?;
        Ok(changes.missing)
    }

    /// Reads how long some of the films are that nobody measured; `false`:
    /// there were none. Every file is read once, whatever it says; one that
    /// cannot be read now waits for another day.
    pub async fn measure(&self) -> bool {
        let measured = self.blocking(|library| {
            let kept = library.0.db.run_blocking(|c| repo::kept(c))?;
            let (ready, unread) = {
                let live = library.live();
                (live.states.iter().filter(|(_, state)| **state == VersionState::Ready).map(|(id, _)| id.clone()).collect::<HashSet<_>>(), live.unread.clone())
            };
            let read: Vec<(FileRow, Option<u32>)> = kept
                .files
                .into_iter()
                .filter(|file| file.role == PlayRole::Video && file.whole && file.seconds.is_none() && ready.contains(&file.id) && !unread.contains(&file.path))
                .take(AT_ONCE)
                .map(|file| {
                    let seconds = seconds_of(&file.path, file.bytes);
                    (file, seconds)
                })
                .collect();
            library.0.db.run_blocking(|c| {
                let tx = c.transaction()?;
                for (file, seconds) in read.iter().filter_map(|(file, seconds)| Some((file, (*seconds)?))) {
                    repo::measured(&tx, &file.id, seconds)?;
                }
                Ok(tx.commit()?)
            })?;
            let any = !read.is_empty();
            library.live().unread.extend(read.into_iter().filter(|(_, seconds)| seconds.is_none()).map(|(file, _)| file.path));
            Ok(any)
        });
        measured.await.unwrap_or_else(|err| {
            tracing::warn!(error = %err, "could not read how long the films are");
            false
        })
    }

    fn remember_folders(&self) -> AppResult<()> {
        let kept = self.0.db.run_blocking(|c| repo::kept(c))?;
        let on_disk: HashSet<&str> = kept.packs.iter().filter(|pack| pack.on_disk).map(|pack| pack.id.as_str()).collect();
        let files = kept.files.iter().filter(|file| file.gone_at.is_none() && on_disk.contains(file.pack.as_str()));
        let folders: HashSet<PathBuf> = files.filter_map(|file| Some(file.path.ancestors().nth(file.listed.split('/').count())?.to_path_buf())).collect();
        self.live().folders = folders.into_iter().collect();
        Ok(())
    }

    /// From memory: nothing can fail here and stand in the way of every deletion.
    pub fn held(&self) -> Vec<Held> {
        self.live().folders.iter().map(|folder| Held { folder: folder.clone(), hold: Hold::Own }).collect()
    }

    /// Looks again soon.
    pub fn look(&self) {
        self.0.films.changed();
    }

    // ── Showing ───────────────────────────────────────────────────────────

    fn with_now<T>(&self, show: impl FnOnce(&repo::Kept, &Now<'_>) -> T) -> AppResult<T> {
        let kept = self.0.db.run_blocking(|c| repo::kept(c))?;
        let videos: Vec<String> = kept.files.iter().filter(|file| file.role == PlayRole::Video).map(|file| file.id.clone()).collect();
        let places = self.0.places.places(&videos)?;
        let (ready, states) = {
            let live = self.live();
            (live.ready, live.states.clone())
        };
        Ok(show(&kept, &Now { ready, states: &states, places: &places }))
    }

    pub async fn list(&self) -> AppResult<MediaList> {
        self.blocking(|library| library.with_now(view::list)).await
    }

    pub async fn title(&self, id: String) -> AppResult<TitlePage> {
        self.blocking(move |library| library.with_now(|kept, now| view::page(kept, now, &id))?.ok_or_else(|| AppError::NotFound("Yapım".into()))).await
    }

    pub async fn path_of(&self, file: String) -> AppResult<PathBuf> {
        self.blocking(move |library| {
            let kept = library.0.db.run_blocking(|c| repo::kept(c))?;
            kept.files.into_iter().find(|known| known.id == file).map(|file| file.path).ok_or_else(|| AppError::NotFound("Dosya".into()))
        })
        .await
    }

    // ── What somebody decides ─────────────────────────────────────────────

    /// All or nothing, and then another look.
    async fn decide(&self, change: impl FnOnce(&rusqlite::Connection, i64) -> AppResult<String> + Send + 'static) -> AppResult<String> {
        let title = self
            .blocking(move |library| {
                let now = (library.0.now)();
                library.0.db.run_blocking(|c| {
                    let tx = c.transaction()?;
                    let title = change(&tx, now)?;
                    tx.commit()?;
                    Ok(title)
                })
            })
            .await?;
        self.look();
        Ok(title)
    }

    pub async fn rename(&self, id: String, facts: TitleFacts) -> AppResult<String> {
        let name = checked_name(&facts.name)?;
        let year = checked_year(facts.year)?;
        self.decide(move |c, _| {
            let title = repo::title(c, &id)?;
            let called = Name { key: plain_key(&name), kind: facts.kind, year, title: id.clone() };
            // There is one that is called so already: then it is that one.
            if let Some(other) = repo::called(c, &called.key, called.kind, called.year)?.filter(|other| *other != id)
                && is_that(&repo::title(c, &other)?, &called)
            {
                repo::merge(c, &id, &other)?;
                return Ok(other);
            }
            repo::decide_title(c, &Title { kind: facts.kind, anime: facts.anime, name, year, ..title })?;
            repo::add_name(c, &called, true)?;
            Ok(id)
        })
        .await
    }

    /// Somebody has seen these already, or not yet.
    pub async fn mark(&self, files: Vec<String>, watched: bool) -> AppResult<()> {
        self.blocking(move |library| {
            let kept = library.0.db.run_blocking(|c| repo::kept(c))?;
            let asked = view::with_gone(&kept, &files.into_iter().collect());
            let known: Vec<String> = kept.files.into_iter().filter(|file| file.role == PlayRole::Video && asked.contains(&file.id)).map(|file| file.id).collect();
            if known.is_empty() {
                return Err(AppError::NotFound("Dosya".into()));
            }
            library.0.places.mark(&known, watched)
        })
        .await?;
        self.look();
        Ok(())
    }

    pub async fn merge(&self, id: String, into: String) -> AppResult<String> {
        self.decide(move |c, _| {
            let (title, other) = (repo::title(c, &id)?, repo::title(c, &into)?);
            if title.id == other.id || title.kind != other.kind {
                return Err(AppError::InvalidInput("Bu iki yapım birleştirilemez".into()));
            }
            repo::merge(c, &id, &into)?;
            Ok(into)
        })
        .await
    }

    pub async fn place(&self, file: String, place: FilePlace) -> AppResult<String> {
        if place.season.into_iter().chain(place.episode).any(|number| number > MOST) {
            return Err(AppError::InvalidInput("Sezon ya da bölüm numarası geçersiz".into()));
        }
        self.decide(move |c, now| {
            let kept = repo::kept(c)?;
            let told = told(&kept);
            let told = || told.iter().flatten();
            let this = told().find(|told| told.file.id == file).ok_or_else(|| AppError::NotFound("Dosya".into()))?;
            let to = match &place.to {
                PlaceTo::Title { id } => repo::title(c, id)?,
                PlaceTo::New { name, year, title: kind } => {
                    let (name, year) = (checked_name(name)?, checked_year(*year)?);
                    let called = Name { key: plain_key(&name), kind: *kind, year, title: uuid::Uuid::new_v4().to_string() };
                    let known = repo::called(c, &called.key, called.kind, called.year)?.map(|id| repo::title(c, &id)).transpose()?;
                    match known.filter(|known| is_that(known, &called)) {
                        Some(known) => known,
                        None => {
                            let title = Title { id: called.title.clone(), kind: *kind, anime: false, name, year, by_user: true, added_at: now };
                            repo::add_title(c, &title)?;
                            // Unless files of this name belong to another one, as somebody wanted.
                            repo::add_name(c, &called, true)?;
                            title
                        }
                    }
                }
            };
            let (season, episode) = if to.kind == Kind::Series && !place.extra { (place.season.filter(|_| place.episode.is_some()), place.episode) } else { (None, None) };
            repo::decide_file(c, &file, &to.id, season, episode, place.extra)?;
            let mut left: HashSet<&str> = this.file.title.as_deref().into_iter().collect();
            if place.alike {
                let called = this.called();
                for other in told().filter(|other| other.file.id != file && !other.extra && other.called() == called) {
                    left.extend(other.file.title.as_deref());
                    repo::goes_along(c, &other.file.id, &to.id)?;
                }
                let Called { key, kind, year } = called;
                repo::decide_name(c, &Name { key, kind, year, title: to.id.clone() })?;
            }
            for title in left.into_iter().filter(|title| *title != to.id) {
                repo::drop_if_empty(c, title)?;
            }
            Ok(to.id)
        })
        .await
    }
}

/// Its name leads here because it is called so, not because somebody sent files of that name here.
fn is_that(title: &Title, called: &Name) -> bool {
    title.kind == called.kind && title.year == called.year && plain_key(&title.name) == called.key
}

fn checked_name(name: &str) -> AppResult<String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || plain_key(&name).is_empty() || name.chars().count() > LONGEST_NAME {
        return Err(AppError::InvalidInput("Yapımın adı boş ya da çok uzun".into()));
    }
    Ok(name)
}

fn checked_year(year: Option<u32>) -> AppResult<Option<u32>> {
    if year.is_some_and(|year| !YEARS.contains(&year)) { Err(AppError::InvalidInput("Yıl geçersiz".into())) } else { Ok(year) }
}

/// 0: it says nothing; `None`: nobody can read it now.
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a length is above 0 and below a few days")]
fn seconds_of(path: &Path, bytes: u64) -> Option<u32> {
    use std::os::windows::fs::MetadataExt;
    if std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_attributes() & IN_THE_CLOUD != 0) {
        return None;
    }
    match duration::of(bytes, duration::reader(path)) {
        Some(seconds) => Some(seconds.round().max(1.0) as u32),
        None => std::fs::File::open(path).ok().map(|_| 0),
    }
}

fn look(path: &Path, bytes: u64) -> Look {
    match std::fs::symlink_metadata(path).ok().filter(|meta| meta.is_file() && !is_link(meta) && meta.len() > 0) {
        Some(meta) if meta.len() == bytes => Look::There,
        Some(meta) => Look::Other(meta.len()),
        None if drive_is_there(path) => Look::Gone,
        None => Look::Away,
    }
}

/// `path` once `from` is `to`; `None`: it lies somewhere else.
fn followed(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    let same = |a: Component<'_>, b: Component<'_>| a.as_os_str().to_string_lossy().to_lowercase() == b.as_os_str().to_string_lossy().to_lowercase();
    let mut rest = path.components();
    for part in from.components() {
        if !rest.next().is_some_and(|own| same(own, part)) {
            return None;
        }
    }
    Some(if rest.as_path().as_os_str().is_empty() { to.to_path_buf() } else { to.join(rest.as_path()) })
}

impl Shelf for Library {
    fn of(&self, pack: &str) -> AppResult<Playable> {
        let kept = self.0.db.run_blocking(|c| repo::kept(c))?;
        let gone = || AppError::NotFound("İndirme".into());
        let known = kept.packs.iter().find(|known| known.id == pack).ok_or_else(gone)?;
        let files: Vec<&FileRow> = kept.files.iter().filter(|file| file.pack == pack && file.gone_at.is_none()).collect();
        if files.is_empty() {
            return Err(gone());
        }
        let state = |file: &FileRow| match (file.whole, look(&file.path, file.bytes)) {
            (true, Look::There | Look::Other(_)) => PlayFileState::Ready,
            (true, _) => PlayFileState::Missing,
            (false, _) => PlayFileState::Checking,
        };
        Ok(view::playable(pack, known.name.clone(), files.into_iter(), state))
    }

    fn spellings(&self, folder: &Path) -> Vec<(PathBuf, PathBuf)> {
        let kept = self.0.db.run_blocking(|c| repo::kept(c)).unwrap_or_else(|err| {
            tracing::warn!(error = %err, "the library could not say where its films are");
            repo::Kept::default()
        });
        let parents: HashSet<&Path> = kept.files.iter().filter_map(|file| file.path.parent()).filter(|parent| followed(parent, folder, folder).is_none()).collect();
        parents.into_iter().filter_map(|parent| Some((parent.to_path_buf(), resolved_or_gone(parent).strip_prefix(folder).ok()?.to_path_buf()))).collect()
    }

    fn moved(&self, from: &Path, to: &Path) {
        let done = self.0.db.run_blocking(|c| {
            let kept = repo::kept(c)?;
            let tx = c.transaction()?;
            for file in kept.files {
                if let Some(path) = followed(&file.path, from, to) {
                    repo::put_file(&tx, &FileRow { path, ..file })?;
                }
            }
            Ok(tx.commit()?)
        });
        if let Err(err) = done.and_then(|()| self.remember_folders()) {
            tracing::warn!(error = %err, "the library could not follow a film that was moved");
        }
    }
}
