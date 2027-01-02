//! The library of films behind its commands: one look after another at what
//! the downloads hold, and what somebody decides in between.

use std::collections::{HashMap, HashSet};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::anime;
use super::group::{Called, Standing, group, told};
use super::model::{FilePlace, Kind, MediaList, MediaRoot, MediaScan, PlaceTo, ScanAdded, ScanGroup, ScanSeen, TitleFacts, TitlePage, VersionState};
use super::repo::{self, AnimeFolder, FileRow, Name, Pack, Root, Title};
use super::scan::{self, Bundle, Group, Known, New, Sorted, base_of, rest_of};
use super::sync::{FOUND, Look, plan};
use super::view::{self, Now};
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult, ErrorCode};
use crate::core::fence::Fence;
use crate::core::folder_move::{drive_is_there, resolved_or_gone};
use crate::core::held_folders::{Held, Hold};
use crate::core::links::is_link;
use crate::core::playable::{Listing, PlayFileState, PlayRole, Playable, PlayableFiles, Shelf};
use crate::core::title::plain_key;
use crate::modules::media::names::{id_of, is_aside};
use crate::modules::media::player::{Place, duration};

/// Where one stands in films, which the player knows. Blocking.
pub trait Stands: Send + Sync + 'static {
    fn places(&self, files: &[String]) -> AppResult<HashMap<String, Place>>;
    /// Somebody says these were watched, or were not.
    fn mark(&self, files: &[String], watched: bool) -> AppResult<()>;
    /// `to` is the same film as `from`; what is known of it itself stays.
    fn carry(&self, from: &str, to: &str) -> AppResult<()>;
}

type Clock = Box<dyn Fn() -> i64 + Send + Sync>;

const LONGEST_NAME: usize = 200;
const YEARS: std::ops::RangeInclusive<u32> = 1880..=2100;
const MOST: u32 = 9999;
/// Files whose length is read before the list is shown again.
const AT_ONCE: usize = 24;
/// Reading a byte of it brings all of it from the cloud (`FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS`).
const IN_THE_CLOUD: u32 = 0x0040_0000;
/// The folders are not read again sooner when the page is opened.
const READ_AGAIN: i64 = 10 * 60;
/// Between two words on how far a look through a folder is.
const TELL_EVERY: Duration = Duration::from_millis(200);
/// Somebody else has the file open in a way that does not go with ours (`ERROR_SHARING_VIOLATION`).
const SHARING: i32 = 32;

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
    /// What must not go along with something else that is deleted.
    held: Vec<Held>,
    /// Nobody could open these to read how long they are. They are tried again
    /// once a look finds them somewhere else, or back after they were away.
    unread: HashSet<PathBuf>,
    /// The downloads' own, as far as the last look knows.
    film_folder: Option<PathBuf>,
    /// The folders are to be read.
    asked: bool,
    reading: bool,
    read_at: Option<i64>,
    /// Videos in each folder that are not called like a film.
    unknown: HashMap<PathBuf, usize>,
    /// The look through a folder that goes on, or whose answer waits, and since when.
    scan: Option<String>,
    scan_at: i64,
    found: Option<Found>,
}

/// What is in a folder, until somebody says what of it comes in.
struct Found {
    root: PathBuf,
    sorted: Sorted,
}

/// A folder that is read, and its row (`None`: the film folder).
type Folder = (Option<i64>, PathBuf);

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
            // A film folder that was just chosen does not wait for its turn.
            live.asked |= (live.read_at.is_some() || live.reading) && live.film_folder != listing.film_folder;
            (live.ready, live.states, live.film_folder) = (listing.ready, changes.states, listing.film_folder);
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
        let (kept, roots) = self.0.db.run_blocking(|c| Ok((repo::kept(c)?, repo::roots(c)?)))?;
        let on_disk: HashMap<&str, &Pack> = kept.packs.iter().filter(|pack| pack.on_disk).map(|pack| (pack.id.as_str(), pack)).collect();
        let files = kept.files.iter().filter(|file| file.gone_at.is_none()).filter_map(|file| Some((file, on_disk.get(file.pack.as_str())?)));
        // What was found holds only itself: the folder around it may be a game's.
        let own: HashSet<PathBuf> = files.filter_map(|(file, pack)| if pack.shares_folder || pack.id.starts_with(FOUND) { Some(file.path.clone()) } else { base_of(&file.path, &file.listed) }).collect();
        let roots = roots.into_iter().map(|root| Held { folder: root.path, hold: Hold::Shared });
        self.live().held = own.into_iter().map(|folder| Held { folder, hold: Hold::Own }).chain(roots).collect();
        Ok(())
    }

    /// From memory: nothing can fail here and stand in the way of every deletion.
    pub fn held(&self) -> Vec<Held> {
        self.live().held.clone()
    }

    /// Looks again soon.
    pub fn look(&self) {
        self.0.films.changed();
    }

    // ── Folders ───────────────────────────────────────────────────────────

    /// The page was opened: what came into the folders meanwhile is looked for,
    /// but not with every step back to the page.
    pub fn visit(&self) {
        {
            let mut live = self.live();
            live.asked |= live.read_at.is_none_or(|at| (self.0.now)() - at >= READ_AGAIN);
        }
        self.look();
    }

    /// Whoever gets `true` calls [`read_folders`](Self::read_folders). Not
    /// before the downloads are known: what they bring is not ours to find. And
    /// not under the eyes of somebody who is choosing what comes in.
    pub fn is_to_read(&self) -> bool {
        let mut live = self.live();
        let chooses = live.scan.is_some() && (self.0.now)() - live.scan_at < READ_AGAIN;
        let due = live.asked && live.ready && !live.reading && !chooses;
        if due {
            (live.asked, live.reading) = (false, true);
        }
        due
    }

    /// Takes in what is new in every folder and is called like a film. Then another look.
    pub async fn read_folders(&self) {
        let read = self.blocking(Self::read_all).await;
        {
            let mut live = self.live();
            live.reading = false;
            // A film that was still being copied is looked for with the next visit.
            live.read_at = if matches!(read, Ok(true)) { Some((self.0.now)()) } else { None };
        }
        if let Err(err) = read {
            tracing::warn!(error = %err, "could not read the folders with films");
        }
        self.look();
    }

    /// `false`: something was left for the next time.
    fn read_all(&self) -> AppResult<bool> {
        let mut all = true;
        for (id, folder) in self.folders()? {
            if !folder.is_dir() {
                continue;
            }
            let Some((sorted, walk)) = self.look_through(&folder, &mut |_, _| true)? else { continue };
            all &= !walk.written;
            let added = self.take_in(&folder, &sorted, id, true, |_, group| (group.sure && !group.unwanted).then_some(true))?;
            if added.files > 0 {
                tracing::info!(files = added.files, "films were found in a folder");
            }
            self.live().unknown.insert(folder, unknown_in(&sorted.groups));
        }
        Ok(all)
    }

    fn folders(&self) -> AppResult<Vec<Folder>> {
        let roots = self.0.db.run_blocking(|c| repo::roots(c))?;
        let films = self.live().film_folder.clone();
        Ok(films.map(|folder| (None, folder)).into_iter().chain(roots.into_iter().map(|root| (Some(root.id), root.path))).collect())
    }

    /// What is in `folder` against what the library knows. `None`: `tell` ended it.
    fn look_through(&self, folder: &Path, tell: &mut dyn FnMut(usize, usize) -> bool) -> AppResult<Option<(Sorted, Walked)>> {
        let listing = self.0.films.all()?;
        if !listing.ready {
            return Err(AppError::ConflictCoded { message: "İndirmeler henüz okunamadı; birazdan yeniden dene".into(), code: ErrorCode::new("media.notReady") });
        }
        let (kept, left) = self.0.db.run_blocking(|c| Ok((repo::kept(c)?, repo::left_out(c)?)))?;
        let places = Places::default();
        let own = places.of_folder(folder);
        let taken: HashSet<String> = listing.taken.iter().map(|folder| places.of_folder(folder)).collect();
        // All of it is a download's: nothing in here is ours to find.
        let is_taken = Path::new(&own).ancestors().any(|at| taken.contains(at.to_string_lossy().as_ref()));
        let below = |below: &str| Path::new(&own).join(below.to_lowercase().replace('/', "\\")).to_string_lossy().into_owned();
        let walk = if is_taken { Some(scan::Walk::default()) } else { scan::walk(folder, &|dir| taken.contains(&below(dir)), tell) };
        let Some(walk) = walk else { return Ok(None) };
        let known = all_known(&kept.files, &left);
        let standing = Standing::of_all(&kept.names, &kept.packs, &known);
        let downloads = of_downloads(&listing);
        let lost = |file: &FileRow| !downloads.contains(file.pack.as_str()) && ((file.whole && file.gone_at.is_some()) || look(&file.path, file.bytes) == Look::Gone);
        let mut sorted = scan::sort(folder, walk.files, &scan::Library { files: &known, place: &|path| places.of(path), lost: &lost, standing: &standing });
        if is_taken {
            sorted.known = known.iter().filter(|(file, how)| *how == Known::Listed && file.role == PlayRole::Video && file.gone_at.is_none() && Path::new(&places.of(&file.path)).starts_with(&own)).count();
        }
        let written = leave_written(&mut sorted);
        Ok(Some((sorted, Walked { discs: walk.discs, cut: walk.cut, written })))
    }

    /// Writes down what was found in `folder`. `wants`: whether a title comes
    /// into the list; `None`: it is left where it was found, and found again.
    /// Somebody may have decided since it was found: with `by_itself` that counts.
    fn take_in(&self, folder: &Path, found: &Sorted, root: Option<i64>, by_itself: bool, wants: impl Fn(usize, &Group) -> Option<bool>) -> AppResult<ScanAdded> {
        let now = (self.0.now)();
        let film_folder = self.live().film_folder.clone();
        let mut same: Vec<(String, String)> = Vec::new();
        let added = self.0.db.run_blocking(|c| {
            let tx = c.transaction()?;
            let kept = repo::kept(&tx)?;
            let left = repo::left_out(&tx)?;
            let here: HashMap<String, &FileRow> = kept.files.iter().filter(|file| file.gone_at.is_none()).map(|file| (lower(&file.path), file)).collect();
            let mut out: HashMap<String, (&FileRow, bool)> = HashMap::new();
            for (file, user) in &left {
                // The one the scan goes by too: a row that is not gone comes first.
                let place = lower(&file.path);
                if out.get(&place).is_none_or(|(other, _)| file.gone_at.is_none() && other.gone_at.is_some()) {
                    out.insert(place, (file, *user));
                }
            }
            let known = if by_itself { Vec::new() } else { all_known(&kept.files, &left) };
            let standing = Standing::of_all(&kept.names, &kept.packs, &known);
            let moved: HashSet<&str> = found.moved.iter().map(|(id, _)| id.as_str()).collect();
            let packs: HashMap<&str, &Pack> = kept.packs.iter().map(|pack| (pack.id.as_str(), pack)).collect();
            for (file, path) in found.moved.iter().filter(|(_, path)| !here.contains_key(&lower(path))) {
                repo::put_path(&tx, file, path)?;
            }
            for (pack, shares) in &found.shares {
                repo::shares_folder(&tx, pack, *shares)?;
            }
            // A download still has its card for a film that somebody put here by hand.
            let of_card = |file: &New| {
                let called = |path: &Path| path.file_name().map(|name| name.to_string_lossy().to_lowercase());
                let is = |row: &&FileRow| row.whole && row.bytes == file.bytes && called(&row.path) == called(&file.path) && packs.get(row.pack.as_str()).is_some_and(|pack| !pack.on_disk) && look(&row.path, row.bytes) == Look::Gone;
                let mut rows = kept.files.iter().filter(|row| row.role == PlayRole::Video).filter(is);
                rows.next().filter(|_| rows.next().is_none())
            };
            let mut put = |bundle: &Bundle, wanted: bool| -> AppResult<usize> {
                let own = bundle.pack.clone().unwrap_or_else(|| format!("{FOUND}{}", uuid::Uuid::new_v4()));
                let mut videos = 0;
                let mut there: HashSet<String> = HashSet::new();
                for file in &bundle.files {
                    let place = lower(&file.path);
                    if let Some(row) = here.get(&place) {
                        // It came in by itself while somebody chose.
                        if !wanted && packs.get(row.pack.as_str()).is_some_and(|pack| pack.on_disk) {
                            repo::unwanted(&tx, &row.id)?;
                        }
                        continue;
                    }
                    let known = out.get(&place);
                    if by_itself && known.is_some_and(|(_, user)| *user) {
                        continue;
                    }
                    let (pack, listed) = known.map_or((&own, &file.listed), |(row, _)| (&row.pack, &row.listed));
                    if !packs.contains_key(pack.as_str()) && there.insert(pack.clone()) {
                        repo::put_pack(&tx, &Pack { id: pack.clone(), on_disk: true, name: bundle.name.clone(), root, shares_folder: bundle.shares_folder })?;
                    }
                    let row = FileRow {
                        id: id_of(pack, listed),
                        pack: pack.clone(),
                        listed: listed.clone(),
                        path: file.path.clone(),
                        bytes: file.bytes,
                        role: file.role,
                        whole: true,
                        added_at: if file.since > 0 { file.since.min(now) } else { now },
                        ..FileRow::default()
                    };
                    repo::put_file(&tx, &row)?;
                    if !wanted {
                        repo::unwanted(&tx, &row.id)?;
                    }
                    if file.role == PlayRole::Video
                        && known.is_none()
                        && let Some(before) = of_card(file)
                    {
                        repo::is_same_film(&tx, &before.id, &row.id)?;
                        same.push((before.id.clone(), row.id.clone()));
                    }
                    videos += usize::from(file.role == PlayRole::Video);
                }
                Ok(videos)
            };
            for bundle in &found.along {
                put(bundle, true)?;
            }
            let mut added = ScanAdded { titles: 0, files: 0 };
            let deleted = |file: &FileRow| !moved.contains(file.id.as_str()) && look(&file.path, file.bytes) == Look::Gone;
            for (at, group) in found.groups.iter().enumerate() {
                let Some(wanted) = wants(at, group) else { continue };
                let files = group.bundles.iter().map(|bundle| put(bundle, wanted)).sum::<AppResult<usize>>()?;
                if wanted && files > 0 {
                    (added.titles, added.files) = (added.titles + 1, added.files + files);
                }
                // Somebody wants the title: what was taken off the list and then deleted bars it no longer.
                for file in standing.of(&group.called()).out.into_iter().filter(|file| wanted && deleted(file)) {
                    repo::wanted_again(&tx, &file.id, now)?;
                }
            }
            // The folder left the list once with what was watched in it and deleted.
            for (file, _) in left.iter().filter(|(file, user)| !user && rest_of(&file.path, folder).is_some() && deleted(file)) {
                repo::wanted_again(&tx, &file.id, now)?;
            }
            take_over_packs(&tx, folder, root, film_folder.as_deref())?;
            tx.commit()?;
            Ok(added)
        })?;
        for (from, to) in same {
            if let Err(err) = self.0.places.carry(&from, &to) {
                tracing::warn!(error = %err, "the place in a film could not go along with it");
            }
        }
        Ok(added)
    }

    /// The folders that are read, the film folder first.
    pub async fn roots(&self) -> AppResult<Vec<MediaRoot>> {
        self.blocking(|library| {
            let (roots, anime) = library.0.db.run_blocking(|c| Ok((repo::roots(c)?, repo::anime_folders(c)?)))?;
            let added: HashMap<i64, i64> = roots.into_iter().map(|root| (root.id, root.added_at)).collect();
            let unknown = library.live().unknown.clone();
            let folders = library.folders()?.into_iter();
            Ok(folders
                .map(|(id, path)| MediaRoot { id, added_at: id.and_then(|id| added.get(&id).copied()), unknown: unknown.get(&path).copied(), missing: !path.is_dir(), anime: anime::holds(&path, &anime), anime_below: anime::below(&path, &anime), path: path.to_string_lossy().into_owned() })
                .collect())
        })
        .await
    }

    /// The folder is not read any more, and what was found in it leaves the
    /// list; no file is touched. Added again, all of it is as it was.
    pub async fn remove_root(&self, id: i64) -> AppResult<()> {
        self.blocking(move |library| {
            let folders = library.folders()?;
            let (_, path) = folders.iter().find(|(own, _)| *own == Some(id)).ok_or_else(|| AppError::NotFound("Klasör".into()))?;
            let heir = covering(path, folders.iter().filter(|(own, _)| *own != Some(id)));
            library.0.db.run_blocking(|c| {
                let tx = c.transaction()?;
                repo::remove_root(&tx, id, heir)?;
                Ok(tx.commit()?)
            })?;
            library.live().unknown.remove(path);
            library.remember_folders()
        })
        .await?;
        // What another folder holds of it comes back.
        self.live().asked = true;
        self.look();
        Ok(())
    }

    /// Looks through a folder and writes nothing down: what there is waits for
    /// [`add_found`](Self::add_found). One at a time: a new one ends the one before.
    /// `token`: what the caller calls it, to end it by.
    pub async fn scan(&self, path: String, token: String, tell: impl Fn(ScanSeen) + Send + 'static) -> AppResult<MediaScan> {
        {
            let mut live = self.live();
            (live.scan, live.scan_at, live.found) = (Some(token.clone()), (self.0.now)(), None);
        }
        let (library, mine) = (self.clone(), token.clone());
        let answer = self.blocking(move |library| {
            let root = checked_folder(&path)?;
            let mut told = Instant::now();
            let goes_on = || library.live().scan.as_deref() == Some(token.as_str());
            let found = library.look_through(&root, &mut |files, videos| {
                if told.elapsed() >= TELL_EVERY {
                    told = Instant::now();
                    tell(ScanSeen { files, videos });
                }
                goes_on()
            })?;
            let (sorted, walk) = found.ok_or(AppError::Cancelled)?;
            let groups = sorted.groups.iter().enumerate().map(|(id, group)| ScanGroup {
                id,
                name: group.name.clone(),
                kind: group.kind,
                year: group.year,
                sure: group.sure,
                unwanted: group.unwanted,
                videos: group.videos(),
                bytes: group.bytes(),
                folder: scan::common(group.bundles.iter().map(|bundle| bundle.home.as_str())),
            });
            let folders = library.folders()?;
            let anime = anime::holds(&spelled(&root, &folders), &library.0.db.run_blocking(|c| repo::anime_folders(c))?);
            let answer = MediaScan { groups: groups.collect(), known: sorted.known, discs: walk.discs, cut: walk.cut, reads: covering(&root, folders.iter()).is_some(), anime, token: token.clone() };
            let mut live = library.live();
            if live.scan.as_deref() != Some(token.as_str()) {
                return Err(AppError::Cancelled);
            }
            live.found = Some(Found { root, sorted });
            Ok(answer)
        })
        .await;
        if answer.is_err() {
            library.cancel_scan(&mine);
        }
        answer
    }

    /// Ends this look through a folder, or forgets what it found; one that came
    /// after it goes on. The folders may wait for its end to be read.
    pub fn cancel_scan(&self, token: &str) {
        let ended = {
            let mut live = self.live();
            let ended = live.scan.as_deref() == Some(token);
            if ended {
                (live.scan, live.found) = (None, None);
            }
            ended && live.asked
        };
        if ended {
            self.look();
        }
    }

    /// `chosen`: the titles that come into the list. Those that are called like
    /// a film and were not chosen are not asked about again. The folder is read
    /// from now on. `anime`: whether what lies in it is anime.
    pub async fn add_found(&self, token: String, chosen: Vec<usize>, anime: bool) -> AppResult<ScanAdded> {
        let added = self
            .blocking(move |library| {
                let found = {
                    let mut live = library.live();
                    if live.scan.as_deref() != Some(token.as_str()) {
                        return Err(AppError::NotFound("Tarama".into()));
                    }
                    live.scan = None;
                    live.found.take().ok_or_else(|| AppError::NotFound("Tarama".into()))?
                };
                let chosen: HashSet<usize> = chosen.into_iter().collect();
                let added = match library.write_found(&found, &chosen, anime) {
                    Ok(added) => added,
                    // Still there for another try, unless another folder is looked at by now.
                    Err(e) => {
                        let mut live = library.live();
                        if live.scan.is_none() {
                            (live.scan, live.found) = (Some(token), Some(found));
                        }
                        return Err(e);
                    }
                };
                let left: Vec<Group> = found.sorted.groups.into_iter().enumerate().filter(|(id, _)| !chosen.contains(id)).map(|(_, group)| group).collect();
                library.live().unknown.insert(found.root, unknown_in(&left));
                library.remember_folders()?;
                Ok(added)
            })
            .await?;
        self.look();
        Ok(added)
    }

    fn write_found(&self, found: &Found, chosen: &HashSet<usize>, anime: bool) -> AppResult<ScanAdded> {
        let folders = self.folders()?;
        self.0.db.run_blocking(|c| {
            let tx = c.transaction()?;
            anime::say(&tx, &spelled(&found.root, &folders), anime)?;
            Ok(tx.commit()?)
        })?;
        let root = match covering(&found.root, folders.iter()) {
            Some(root) => root,
            None => Some(self.0.db.run_blocking(|c| {
                let tx = c.transaction()?;
                let id = repo::add_root(&tx, &found.root, (self.0.now)())?;
                // It holds these now.
                for inner in folders.iter().filter(|(_, folder)| is_in(folder, &found.root)).filter_map(|(id, _)| *id) {
                    repo::remove_root(&tx, inner, Some(Some(id)))?;
                }
                tx.commit()?;
                Ok(id)
            })?),
        };
        // What a download left behind stays as it is until somebody wants it.
        self.take_in(&found.root, &found.sorted, root, false, |id, group| if chosen.contains(&id) { Some(true) } else { (group.sure && !group.half).then_some(false) })
    }

    /// A title leaves the list though its files are there, or comes back.
    pub async fn leave_out(&self, title: String, out: bool) -> AppResult<()> {
        self.blocking(move |library| {
            let changed = library.0.db.run_blocking(|c| repo::leave_out(c, &title, out))?;
            if changed == 0 { Err(AppError::NotFound("Yapım".into())) } else { library.remember_folders() }
        })
        .await?;
        self.look();
        Ok(())
    }

    // ── Showing ───────────────────────────────────────────────────────────

    fn with_now<T>(&self, show: impl FnOnce(&repo::Kept, &Now<'_>) -> T) -> AppResult<T> {
        let (mut kept, folders) = self.0.db.run_blocking(|c| Ok((repo::kept(c)?, repo::anime_folders(c)?)))?;
        anime::by_folder(&mut kept, &folders);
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
                if let Some(anime) = facts.anime {
                    repo::decide_anime(c, &other, anime)?;
                }
                return Ok(other);
            }
            repo::decide_title(c, &Title { kind: facts.kind, name, year, ..title })?;
            if let Some(anime) = facts.anime {
                repo::decide_anime(c, &id, anime)?;
            }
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
                            let title = Title { id: called.title.clone(), kind: *kind, anime: false, anime_by_user: false, name, year, by_user: true, added_at: now };
                            repo::add_title(c, &title)?;
                            // Unless files of this name belong to another one, as somebody wanted.
                            repo::add_name(c, &called, true)?;
                            if let Some(before) = &this.file.title {
                                repo::carry_anime(c, before, &title.id)?;
                            }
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
                if repo::is_empty(c, title)? {
                    // All of it went there: as good as a merge, unless it is only an extra now.
                    if !place.extra {
                        repo::carry_anime(c, title, &to.id)?;
                    }
                    repo::drop_title(c, title)?;
                }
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
    let rest = rest_of(path, from)?;
    Some(if rest.as_os_str().is_empty() { to.to_path_buf() } else { to.join(rest) })
}

fn lower(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// What a look through a folder says beside the films.
struct Walked {
    discs: usize,
    cut: bool,
    /// Something in it is being written: it was left out.
    written: bool,
}

/// Where paths lead, however they are spelled. Every folder is asked about once.
#[derive(Default)]
struct Places(std::cell::RefCell<HashMap<PathBuf, PathBuf>>);

impl Places {
    fn folder(&self, folder: &Path) -> PathBuf {
        self.0.borrow_mut().entry(folder.to_path_buf()).or_insert_with(|| resolved_or_gone(folder)).clone()
    }

    fn of_folder(&self, folder: &Path) -> String {
        lower(&self.folder(folder))
    }

    fn of(&self, path: &Path) -> String {
        match (path.parent(), path.file_name()) {
            (Some(parent), Some(name)) => lower(&self.folder(parent).join(name)),
            _ => lower(path),
        }
    }
}

fn is_in(folder: &Path, around: &Path) -> bool {
    rest_of(&resolved_or_gone(folder), &resolved_or_gone(around)).is_some()
}

/// The folder that is read already and holds `path`; inside, its row.
fn covering<'a>(path: &Path, folders: impl Iterator<Item = &'a Folder>) -> Option<Option<i64>> {
    folders.filter(|(_, folder)| is_in(path, folder)).map(|(id, _)| *id).next()
}

/// `path` as the files the library knows in there are spelled: a folder can be
/// picked by another way to it.
fn spelled(path: &Path, folders: &[Folder]) -> PathBuf {
    let place = resolved_or_gone(path);
    folders.iter().find_map(|(_, folder)| followed(&place, &resolved_or_gone(folder), folder)).unwrap_or_else(|| path.to_path_buf())
}

/// What was found somewhere else once and lies in `folder` now goes with it
/// from now on, unless the folder it counts for still holds it.
fn take_over_packs(c: &rusqlite::Connection, folder: &Path, root: Option<i64>, film_folder: Option<&Path>) -> AppResult<()> {
    let kept = repo::kept(c)?;
    let roots: HashMap<i64, PathBuf> = repo::roots(c)?.into_iter().map(|root| (root.id, root.path)).collect();
    let mut paths: HashMap<&str, Vec<&Path>> = HashMap::new();
    let left = repo::left_out(c)?;
    for file in kept.files.iter().chain(left.iter().map(|(file, _)| file)).filter(|file| file.gone_at.is_none()) {
        paths.entry(&file.pack).or_default().push(&file.path);
    }
    for pack in kept.packs.iter().filter(|pack| pack.on_disk && pack.id.starts_with(FOUND) && pack.root != root) {
        let holder = pack.root.map_or(film_folder, |id| roots.get(&id).map(PathBuf::as_path));
        let files = paths.get(pack.id.as_str()).map(Vec::as_slice).unwrap_or_default();
        let held_by = |folder: &Path| files.iter().any(|path| rest_of(path, folder).is_some());
        if !holder.is_some_and(held_by) && held_by(folder) {
            repo::put_pack_root(c, &pack.id, root)?;
        }
    }
    Ok(())
}

fn of_downloads(listing: &Listing) -> HashSet<&str> {
    listing.films.iter().map(|film| film.info_hash.as_str()).chain(listing.waiting.iter().map(String::as_str)).collect()
}

/// Everything that is known, and how.
fn all_known(listed: &[FileRow], left: &[(FileRow, bool)]) -> Vec<(FileRow, Known)> {
    let half = |file: &FileRow| file.gone_at.is_some() && !file.whole;
    let listed = listed.iter().map(|file| (file.clone(), if half(file) { Known::Half } else { Known::Listed }));
    listed.chain(left.iter().map(|(file, user)| (file.clone(), if *user { Known::Unwanted } else { Known::Left }))).collect()
}

fn unknown_in(groups: &[Group]) -> usize {
    groups.iter().filter(|group| !group.sure && !group.unwanted).map(Group::videos).sum()
}

/// A film that is still being copied has its full length already: it comes in another time.
fn leave_written(sorted: &mut Sorted) -> bool {
    let mut any = false;
    for bundle in sorted.groups.iter_mut().flat_map(|group| &mut group.bundles) {
        let before = bundle.files.len();
        bundle.files.retain(|file| file.role != PlayRole::Video || !is_written(&file.path));
        let written = bundle.files.len() < before;
        any |= written;
        // `01.mkv` is an episode only beside `02.mkv`: a new pack waits until it says so.
        if written && bundle.pack.is_none() && bundle.files.iter().filter(|file| file.role == PlayRole::Video && !is_aside(&file.listed)).count() == 1 {
            bundle.files.clear();
        }
    }
    for group in &mut sorted.groups {
        group.bundles.retain(|bundle| bundle.files.iter().any(|file| file.role == PlayRole::Video));
    }
    sorted.groups.retain(|group| !group.bundles.is_empty());
    any
}

/// Opened and not read: that brings nothing from the cloud.
fn is_written(path: &Path) -> bool {
    const READ_AND_DELETE: u32 = 0x1 | 0x4;
    std::fs::OpenOptions::new().read(true).share_mode(READ_AND_DELETE).open(path).is_err_and(|err| err.raw_os_error() == Some(SHARING))
}

/// The folder somebody picked.
fn checked_folder(path: &str) -> AppResult<PathBuf> {
    let refused = |message: &str, code: &str| AppError::InvalidCoded { message: message.into(), code: ErrorCode::new(code) };
    // Without what a trailing separator leaves.
    let folder: PathBuf = Path::new(path.trim()).components().collect();
    if !folder.is_absolute() || !folder.is_dir() {
        return Err(refused("Klasör bulunamadı", "media.folderMissing"));
    }
    let fence = Fence::of_this_pc();
    if fence.trees.iter().any(|tree| is_in(&folder, tree)) || fence.exactly.iter().any(|place| is_in(&folder, place) && is_in(place, &folder)) {
        return Err(refused("Bu klasör Windows'un ya da programların; içinde film aranmaz", "media.folderSystem"));
    }
    Ok(folder)
}

impl Shelf for Library {
    fn left_behind(&self, rest: &Playable) {
        let now = (self.0.now)();
        let done = self.0.db.run_blocking(|c| {
            let (kept, left) = (repo::kept(c)?, repo::left_out(c)?);
            let tx = c.transaction()?;
            if !kept.packs.iter().any(|pack| pack.id == rest.info_hash) {
                repo::put_pack(&tx, &Pack { id: rest.info_hash.clone(), name: rest.name.clone(), ..Pack::default() })?;
            }
            for file in &rest.files {
                let id = id_of(&rest.info_hash, &file.listed);
                if !kept.files.iter().chain(left.iter().map(|(file, _)| file)).any(|known| known.id == id) {
                    let row = FileRow { id, pack: rest.info_hash.clone(), listed: file.listed.clone(), path: file.path.clone(), bytes: file.bytes, role: file.role, whole: false, added_at: now, gone_at: Some(now), ..FileRow::default() };
                    repo::put_file(&tx, &row)?;
                }
            }
            Ok(tx.commit()?)
        });
        if let Err(err) = done {
            tracing::warn!(error = %err, "the library could not write down what a download left behind");
        }
    }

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
        Ok(view::playable(known, files.into_iter(), state))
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
            let (kept, left, roots, anime) = (repo::kept(c)?, repo::left_out(c)?, repo::roots(c)?, repo::anime_folders(c)?);
            let tx = c.transaction()?;
            for file in kept.files {
                if let Some(path) = followed(&file.path, from, to) {
                    repo::put_file(&tx, &FileRow { path, ..file })?;
                }
            }
            for (file, _) in left {
                if let Some(path) = followed(&file.path, from, to) {
                    repo::put_path(&tx, &file.id, &path)?;
                }
            }
            for root in roots {
                if let Some(path) = followed(&root.path, from, to) {
                    repo::put_root(&tx, &Root { path, ..root })?;
                }
            }
            for AnimeFolder { path: before, anime } in anime {
                if let Some(path) = followed(&before, from, to) {
                    repo::put_anime_folder(&tx, &before, None)?;
                    repo::put_anime_folder(&tx, &path, Some(anime))?;
                }
            }
            Ok(tx.commit()?)
        });
        if let Err(err) = done.and_then(|()| self.remember_folders()) {
            tracing::warn!(error = %err, "the library could not follow a film that was moved");
        }
    }
}
