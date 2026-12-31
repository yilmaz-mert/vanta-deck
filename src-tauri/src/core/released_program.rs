//! A program Vanta Deck fetches from the signed releases of its own project
//! and runs beside itself (the catalog's tool, the player): its files on this
//! computer and how a newer version takes over. Blocking, but [`update`].
//!
//! # Interface
//! - [`Spec`]: what the program is called, whose signature counts and which
//!   files a release has. The key is compiled in; an empty one trusts nobody.
//! - [`read`]: what a signed note says, if it is what we need. Pure.
//! - [`Package`]: one folder for each version (`0.3.0/`, with its signed note
//!   beside the program). A version is written into `<version>.new` and gets
//!   its own name only once it has answered: until then it does not count,
//!   however the app ends. The one before it stays that long.
//! - [`update`]: from the note of the newest release to a version that counts.
//!   The network and the proof that it runs come from the module ([`Source`]).
//! - [`Fault`]: what went wrong; every module has its own words for it.
//!
//! Signature and SHA-256 are checked again at every start
//! ([`Package::installed`]), and the program is held meanwhile.

use std::fs;
use std::future::Future;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde::Deserialize;

use super::error::{AppError, AppResult};
use super::net::NetError;
use super::setup_files::BLOCKED_CODES;
use super::sidecar::{LockedBinary, PinnedBinary};
use super::signed_release::{Download, Trust, belong_to, newer, number, signed_by};

/// A virus scan gets the time to let go of a file.
const TRIES: u32 = 10;
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 500 });
/// Windows' words for a file somebody else holds right now.
const HELD_CODES: [i32; 3] = [5, 32, 33];
const NEW: &str = ".new";

#[derive(Debug)]
pub struct Spec {
    /// Its name, for messages and the log.
    pub label: &'static str,
    /// The public half of its developer's key; empty as long as there is none.
    pub key: &'static str,
    /// The file name of the signed note; its signature has `.sig` behind it.
    pub note: &'static str,
    /// Where the newest release is; GitHub sends us on to it. Ends with a slash.
    pub newest: &'static str,
    /// Where all of them are. Ends with a slash.
    pub releases: &'static str,
    pub program: &'static str,
    /// Its own licence, which comes with us: name and text.
    pub licence: (&'static str, &'static str),
    /// The licences of what is inside it, which come with the release.
    pub licences: &'static [&'static str],
    /// How this Vanta Deck and the program talk. One with another number needs a newer Vanta Deck.
    pub contract: u32,
    /// The first version we can use.
    pub oldest: &'static str,
}

impl Spec {
    fn signature(&self) -> String {
        format!("{}.sig", self.note)
    }

    /// Whether there is anybody whose releases we trust.
    pub fn is_published(&self) -> bool {
        !self.key.trim().is_empty()
    }

    /// By the key that is compiled in.
    pub fn signed(&self, note: &[u8], signature: &[u8]) -> bool {
        signed_by(self.key, note, signature)
    }
}

#[derive(Debug)]
pub enum Fault {
    /// Not what its developer signed.
    Signature,
    /// Something on this computer takes the program away or does not let it start.
    Antivirus,
    /// It talks to a newer Vanta Deck, and there is none here that does not.
    NeedsApp,
    Other(AppError),
}

impl From<AppError> for Fault {
    fn from(err: AppError) -> Self {
        Self::Other(err)
    }
}

impl From<io::Error> for Fault {
    fn from(err: io::Error) -> Self {
        let blocked = err.raw_os_error().is_some_and(|code| BLOCKED_CODES.contains(&code));
        if blocked { Self::Antivirus } else { Self::Other(err.into()) }
    }
}

/// A release that was signed and fits, and the two files that say so.
#[derive(Debug, Clone)]
pub struct Release {
    pub version: String,
    /// The program last: with it the version counts as installed.
    pub files: Vec<Download>,
    pub note: Vec<u8>,
    pub signature: Vec<u8>,
}

#[derive(Debug, Clone)]
pub enum Found {
    Fits(Release),
    /// It talks to a newer Vanta Deck.
    NeedsApp { version: String },
}

/// What comes first: the rest of a later contract may look different.
#[derive(Deserialize)]
struct Head {
    contract: u32,
    version: String,
}

#[derive(Deserialize)]
struct Files {
    program: Download,
    licences: Vec<Download>,
}

/// `trust` is [`Spec::signed`], but in tests.
pub fn read(spec: &Spec, note: Vec<u8>, signature: Vec<u8>, trust: Trust) -> Result<Found, &'static str> {
    if !trust(&note, &signature) {
        return Err("the signature is not its developer's");
    }
    let head: Head = serde_json::from_slice(&note).map_err(|_| "it has no contract or version")?;
    if number(&head.version).is_none() {
        return Err("the version is not x.y.z");
    }
    if head.contract != spec.contract {
        return Ok(Found::NeedsApp { version: head.version });
    }
    if newer(spec.oldest, &head.version) {
        return Err("it is older than what we can use");
    }
    let Files { program, licences } = serde_json::from_slice(&note).map_err(|_| "a field is missing")?;
    let files: Vec<Download> = licences.into_iter().chain([program]).collect();
    if !files.iter().map(|file| file.name.as_str()).eq(spec.licences.iter().copied().chain([spec.program])) {
        return Err("the files have other names");
    }
    belong_to(&files, spec.releases, &head.version)?;
    Ok(Found::Fits(Release { version: head.version, files, note, signature }))
}

pub struct Package {
    spec: &'static Spec,
    root: PathBuf,
    trust: Trust,
    /// A version that did not work here; it is not downloaded again before the next start.
    refused: Mutex<Option<String>>,
}

/// A version whose signature and bytes were checked, held so that it cannot change.
#[derive(Debug)]
pub struct Installed {
    pub version: String,
    pub program: LockedBinary,
}

impl Package {
    pub fn new(spec: &'static Spec, root: PathBuf, trust: Trust) -> Self {
        Self { spec, root, trust, refused: Mutex::default() }
    }

    /// The versions there are, the newest first. Whether they are whole says [`Self::installed`].
    fn versions(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.root).into_iter().flatten().filter_map(Result::ok);
        let mut versions: Vec<_> = entries.filter_map(|entry| entry.file_name().into_string().ok()).filter_map(|name| Some((number(&name)?, name))).collect();
        versions.sort_by(|a, b| b.cmp(a));
        versions.into_iter().map(|(_, name)| name).collect()
    }

    /// Only the name of the newest folder: for the page.
    pub fn version(&self) -> Option<String> {
        self.versions().into_iter().next()
    }

    /// The newest version that is whole and signed.
    pub fn installed(&self) -> Option<Installed> {
        self.versions().into_iter().find_map(|version| match self.open_in(&self.root.join(&version), &version) {
            Ok(program) => Some(Installed { version, program }),
            Err(err) => {
                tracing::warn!(program = self.spec.label, version, error = ?err, "a version of an outside program cannot be used");
                None
            }
        })
    }

    /// The newest version that was signed for us, also if its program is gone
    /// or held: no older one may take its place.
    fn floor(&self) -> Option<String> {
        self.versions().into_iter().find(|version| self.noted(&self.root.join(version), version).is_ok())
    }

    /// The signed note beside the program of `version` in `dir`.
    fn noted(&self, dir: &Path, version: &str) -> Result<Release, Fault> {
        let (note, signature) = (fs::read(dir.join(self.spec.note))?, fs::read(dir.join(self.spec.signature()))?);
        match read(self.spec, note, signature, self.trust) {
            Ok(Found::Fits(release)) if release.version == version => Ok(release),
            _ => Err(Fault::Signature),
        }
    }

    fn open_in(&self, dir: &Path, version: &str) -> Result<LockedBinary, Fault> {
        let release = self.noted(dir, version)?;
        let program = release.files.last().ok_or(Fault::Signature)?;
        Ok(LockedBinary::open(&PinnedBinary::new(dir.join(self.spec.program), self.spec.label, program.pin()?))?)
    }

    fn new_of(&self, version: &str) -> PathBuf {
        self.root.join(format!("{version}{NEW}"))
    }

    /// Writes the downloaded files of `release` to try them. All of them are
    /// checked before the first one is written. It counts after [`Self::accept`].
    fn place(&self, release: &Release, files: &[Vec<u8>]) -> Result<Installed, Fault> {
        if files.len() != release.files.len() || !release.files.iter().zip(files).all(|(file, bytes)| file.matches(bytes)) {
            return Err(Fault::Signature);
        }
        let new = self.new_of(&release.version);
        self.clear(&new)?;
        let written = (|| -> io::Result<()> {
            fs::create_dir_all(&new)?;
            write(&new.join(self.spec.licence.0), self.spec.licence.1.as_bytes())?;
            write(&new.join(self.spec.note), &release.note)?;
            write(&new.join(self.spec.signature()), &release.signature)?;
            release.files.iter().zip(files).try_for_each(|(file, bytes)| write(&new.join(&file.name), bytes))
        })();
        if let Err(err) = written {
            // What was written of it only takes room.
            let _ = self.clear(&new);
            return Err(err.into());
        }
        // Read back: a virus scanner may have taken it out of the folder at once.
        match self.open_in(&new, &release.version) {
            Ok(program) => Ok(Installed { version: release.version.clone(), program }),
            Err(err) => {
                tracing::warn!(program = self.spec.label, error = ?err, "an outside program that was just written cannot be opened");
                Err(Fault::Antivirus)
            }
        }
    }

    /// The version that was placed has answered: from now on it counts.
    /// Nobody may hold its program any more.
    fn accept(&self, version: &str) -> Result<(), Fault> {
        let dir = self.root.join(version);
        self.clear(&dir)?;
        Ok(patiently(|| fs::rename(self.new_of(version), &dir))?)
    }

    /// Every other version goes, whole or not.
    fn keep_only(&self, version: &str) {
        let names = fs::read_dir(&self.root).into_iter().flatten().filter_map(Result::ok).filter_map(|entry| entry.file_name().into_string().ok());
        for name in names.filter(|name| name != version && number(name.trim_end_matches(NEW)).is_some()) {
            if let Err(err) = self.clear(&self.root.join(&name)) {
                tracing::warn!(program = self.spec.label, version = name, error = %err, "an older version of an outside program is still there");
            }
        }
    }

    /// Deletes the files a version has, by name, and its folder. The program goes
    /// first: without it the version does not count.
    fn clear(&self, dir: &Path) -> io::Result<()> {
        for name in [self.spec.program, self.spec.note, &self.spec.signature(), self.spec.licence.0].into_iter().chain(self.spec.licences.iter().copied()) {
            delete(&dir.join(name))?;
        }
        absent(patiently(|| fs::remove_dir(dir)))
    }

    fn refused(&self) -> std::sync::MutexGuard<'_, Option<String>> {
        self.refused.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What [`update`] needs from the module whose program it is.
pub trait Source: Sync {
    /// The note of the newest release and its signature.
    fn newest(&self) -> impl Future<Output = AppResult<(Vec<u8>, Vec<u8>)>> + Send;
    fn fetch(&self, download: &Download) -> impl Future<Output = AppResult<Vec<u8>>> + Send;
    /// There is something to download, and it starts now.
    fn downloading(&self);
    /// Whether a version that was just written runs here.
    /// [`AppError::Cancelled`] says nothing about it.
    fn prove(&self, placed: Installed) -> impl Future<Output = AppResult<()>> + Send;
}

/// Installs the newest version if it is newer than `current` and runs.
/// `true`: there is one, but it needs a newer Vanta Deck. Without `current`
/// that, too, is a [`Fault`]. Nobody may hold the installed one meanwhile.
pub async fn update(package: &Arc<Package>, current: Option<&str>, source: &impl Source) -> Result<bool, Fault> {
    let label = package.spec.label;
    let (note, signature) = source.newest().await?;
    let release = match read(package.spec, note, signature, package.trust) {
        Ok(Found::Fits(release)) => release,
        Ok(Found::NeedsApp { version }) => {
            tracing::info!(program = label, version, "the newest version of an outside program needs a newer Vanta Deck");
            return if current.is_some() { Ok(true) } else { Err(Fault::NeedsApp) };
        }
        Err(why) => {
            tracing::warn!(program = label, why, "the note of a newest release does not count");
            return Err(Fault::Signature);
        }
    };
    if current.is_none() && blocking(package, |package| package.floor()).await?.is_some_and(|floor| newer(&floor, &release.version)) {
        tracing::warn!(program = label, version = release.version, "an outside program cannot be opened, and the newest release is older than it");
        return Err(Fault::Antivirus);
    }
    if current.is_some_and(|current| !newer(&release.version, current) || package.refused().as_ref() == Some(&release.version)) {
        return Ok(false);
    }
    source.downloading();
    let mut files = Vec::with_capacity(release.files.len());
    for file in &release.files {
        files.push(source.fetch(file).await.map_err(|err| match err {
            // More than the pinned size: another file.
            AppError::Net(NetError::TooLarge(_)) => Fault::Signature,
            err => err.into(),
        })?);
    }
    let version = release.version.clone();
    let placed = match blocking(package, move |package| package.place(&release, &files)).await? {
        Ok(placed) => source.prove(placed).await.map_err(Fault::from),
        Err(fault) => Err(fault),
    };
    let accepted = version.clone();
    let placed = match placed {
        Ok(()) => blocking(package, move |package| package.accept(&accepted)).await?,
        Err(fault) => Err(fault),
    };
    match placed {
        Ok(()) => {
            tracing::info!(program = label, version, "an outside program was installed");
            blocking(package, move |package| package.keep_only(&version)).await?;
            Ok(false)
        }
        Err(fault) => {
            if !matches!(fault, Fault::Other(AppError::Cancelled)) {
                *package.refused() = Some(version.clone());
            }
            // What stays of it does not count.
            if let Err(left) = blocking(package, move |package| package.clear(&package.new_of(&version))).await? {
                tracing::warn!(program = label, error = %left, "a version of an outside program that does not work is still there");
            }
            Err(fault)
        }
    }
}

async fn blocking<T: Send + 'static>(package: &Arc<Package>, work: impl FnOnce(&Package) -> T + Send + 'static) -> AppResult<T> {
    let package = Arc::clone(package);
    Ok(tauri::async_runtime::spawn_blocking(move || work(&package)).await?)
}

/// Deletes a file that may be held for a moment or gone already.
pub fn delete(file: &Path) -> io::Result<()> {
    absent(patiently(|| fs::remove_file(file)))
}

fn absent(done: io::Result<()>) -> io::Result<()> {
    done.or_else(|err| if err.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(err) })
}

fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Again and again while somebody else holds the file.
fn patiently<T>(mut work: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut left = TRIES;
    loop {
        left -= 1;
        match work() {
            Err(err) if left > 0 && err.raw_os_error().is_some_and(|code| HELD_CODES.contains(&code)) => std::thread::sleep(PAUSE),
            done => return done,
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::core::setup_files::sha256_hex;
    use crate::core::test_support::scratch;

    static SPEC: Spec = Spec {
        label: "a tool",
        key: "",
        note: "tool.json",
        newest: "https://example.org/newest/",
        releases: "https://example.org/download/",
        program: "tool.exe",
        licence: ("LICENSE.txt", "MIT"),
        licences: &["THIRD.txt"],
        contract: 1,
        oldest: "0.3.0",
    };

    /// `signed` is the signature of everything in the tests.
    pub fn trusting(_: &[u8], signature: &[u8]) -> bool {
        signature == b"signed"
    }

    /// A release of `spec` whose program is `program` and whose licences are their own names.
    pub fn note(spec: &Spec, version: &str, contract: u32, program: &[u8]) -> Vec<u8> {
        let file = |name: &str, bytes: &[u8]| serde_json::json!({ "name": name, "url": format!("{}v{version}/{name}", spec.releases), "sha256": sha256_hex(bytes), "size": bytes.len() });
        let licences: Vec<_> = spec.licences.iter().map(|name| file(name, name.as_bytes())).collect();
        serde_json::json!({ "contract": contract, "version": version, "program": file(spec.program, program), "licences": licences, "later": 1 }).to_string().into_bytes()
    }

    fn release(spec: &Spec, version: &str, program: &str) -> AppResult<(Release, Vec<Vec<u8>>)> {
        let files = spec.licences.iter().map(|name| name.as_bytes().to_vec()).chain([program.into()]).collect();
        match read(spec, note(spec, version, 1, program.as_bytes()), b"signed".to_vec(), trusting) {
            Ok(Found::Fits(release)) => Ok((release, files)),
            other => Err(io::Error::other(format!("{other:?}")).into()),
        }
    }

    fn well<T>(done: Result<T, Fault>) -> AppResult<T> {
        done.map_err(|fault| io::Error::other(format!("{fault:?}")).into())
    }

    /// Placed, and it has answered.
    pub fn put(package: &Package, version: &str, program: &str) -> AppResult<()> {
        let (release, files) = release(package.spec, version, program)?;
        drop(well(package.place(&release, &files))?);
        well(package.accept(version))
    }

    fn names(dir: &Path) -> AppResult<Vec<String>> {
        let mut names: Vec<String> = fs::read_dir(dir)?.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        Ok(names)
    }

    #[test]
    fn without_a_key_nobody_is_trusted() {
        assert!(!SPEC.is_published() && !SPEC.signed(b"x", b"") && !SPEC.signed(b"", b""));
    }

    #[test]
    fn signed_is_not_enough() {
        let read = |note: String| read(&SPEC, note.into_bytes(), b"signed".to_vec(), trusting);
        let good = String::from_utf8(note(&SPEC, "0.4.0", 1, b"program")).unwrap_or_default();
        assert!(matches!(read(good.clone()), Ok(Found::Fits(_))));
        for (from, to) in [
            ("download/v0.4.0/tool", "download/v0.3.0/tool"),
            ("download/v0.4.0/tool", "download/v0.4.0/../tool"),
            ("https://example.org/", "https://example.com/"),
            ("\"name\":\"tool.exe\"", "\"name\":\"..\\\\cmd.exe\""),
            ("\"version\":\"0.4.0\"", "\"version\":\"0.4.0-rc\""),
            ("\"contract\":1,", ""),
            ("\"size\":7", "\"size\":99999999999"),
        ] {
            assert!(good.contains(from), "{from}");
            assert!(read(good.replace(from, to)).is_err(), "{from} -> {to}");
        }
        assert!(read(good.replace("0.4.0", "0.2.0")).is_err(), "too old for us");
        assert!(matches!(read(r#"{"contract":2,"version":"1.0.0"}"#.into()), Ok(Found::NeedsApp { version }) if version == "1.0.0"));
    }

    #[test]
    fn a_version_is_placed_whole_beside_the_one_before() -> AppResult<()> {
        let root = scratch("released-program")?;
        let package = Package::new(&SPEC, root.join("tool"), trusting);
        assert!(package.installed().is_none() && package.version().is_none());
        put(&package, "0.3.0", "first")?;
        put(&package, "0.10.0", "second")?;
        assert_eq!(package.installed().map(|i| i.version).as_deref(), Some("0.10.0"), "compared as numbers");
        assert_eq!(names(&root.join("tool"))?, ["0.10.0", "0.3.0"]);
        assert_eq!(names(&root.join("tool").join("0.3.0"))?, ["LICENSE.txt", "THIRD.txt", "tool.exe", "tool.json", "tool.json.sig"]);
        package.keep_only("0.10.0");
        assert_eq!(names(&root.join("tool"))?, ["0.10.0"]);
        Ok(fs::remove_dir_all(root)?)
    }

    #[test]
    fn a_download_that_broke_off_is_never_a_version() -> AppResult<()> {
        let root = scratch("released-program")?;
        let package = Package::new(&SPEC, root.join("tool"), trusting);
        let (first, mut files) = release(&SPEC, "0.3.0", "first")?;
        assert!(package.place(&first, &files[..1]).is_err());
        if let Some(program) = files.last_mut() {
            program.push(0);
        }
        assert!(package.place(&first, &files).is_err());
        assert!(!root.join("tool").exists());

        // The app was closed in the middle of writing it.
        let half = root.join("tool").join("0.3.0.new");
        fs::create_dir_all(&half)?;
        fs::write(half.join(SPEC.program), "fir")?;
        assert!(package.installed().is_none() && package.version().is_none());
        files.last_mut().map(Vec::pop);
        drop(well(package.place(&first, &files))?);
        assert!(package.installed().is_none() && package.version().is_none(), "whole, but it has not answered yet");
        well(package.accept("0.3.0"))?;
        assert_eq!(names(&root.join("tool"))?, ["0.3.0"]);
        Ok(fs::remove_dir_all(root)?)
    }

    #[test]
    fn a_version_that_was_changed_does_not_run_and_the_one_before_does() -> AppResult<()> {
        let root = scratch("released-program")?;
        let package = Package::new(&SPEC, root.join("tool"), trusting);
        for version in ["0.3.0", "0.4.0"] {
            put(&package, version, version)?;
        }
        let of = |file: &str| root.join("tool").join("0.4.0").join(file);
        fs::write(of(SPEC.program), "0.4.1")?;
        assert_eq!(package.installed().map(|i| i.version).as_deref(), Some("0.3.0"));
        assert_eq!(package.floor().as_deref(), Some("0.4.0"), "it was here, and nothing older takes its place");
        fs::write(of(SPEC.program), "0.4.0")?;
        assert_eq!(package.installed().map(|i| i.version).as_deref(), Some("0.4.0"));
        fs::write(of(&SPEC.signature()), "forged")?;
        assert_eq!(package.installed().map(|i| i.version).as_deref(), Some("0.3.0"));
        assert_eq!(package.floor().as_deref(), Some("0.3.0"));
        // A signed note of another version under this name.
        fs::write(of(&SPEC.signature()), "signed")?;
        fs::write(of(SPEC.note), note(&SPEC, "0.5.0", 1, b"0.4.0"))?;
        assert_eq!(package.installed().map(|i| i.version).as_deref(), Some("0.3.0"));
        Ok(fs::remove_dir_all(root)?)
    }
}
