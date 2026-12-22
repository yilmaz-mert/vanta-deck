//! Snapshot rotation and naming, independent of Google Drive.
//!
//! # Interface
//! - [`SnapshotRemote`] is the seam to the storage backend: upload, list,
//!   delete. Production: `drive::DriveRemote`; tests: an in-memory fake.
//! - [`store`] brings a game's saves there, unless its newest snapshot
//!   already holds exactly these: an identical copy would only push an older,
//!   different version out of the rotation. Packing happens only when needed.
//! - [`upload_then_prune`] uploads, **verifies** the stored copy (size and
//!   SHA-256 as reported by the remote), and only then deletes the oldest
//!   snapshots beyond `keep`. Any upload/verify failure returns an error and
//!   deletes nothing old; a failed delete is logged and skipped.
//! - Both stop at once when their `CancelToken` goes on, until the new copy is
//!   verified: then the backup is done, and a late cancel changes nothing. A
//!   cut upload leaves no file behind (Drive makes one only from a complete
//!   upload); one that was complete in that very moment is deleted again
//!   (`discard`). Old snapshots are not touched by a cancel.
//! - [`plan_prune`] is the pure retention rule.
//! - [`snapshot_name`] / [`folder_name`] / [`utc_stamp`] build Drive names.

use std::collections::HashSet;
use std::future::Future;
use std::path::PathBuf;
use std::time::Duration;

use super::cancel::CancelToken;
use crate::core::error::{AppError, AppResult};

/// How long a cancelled backup looks for a copy to take back.
const DISCARD_LIMIT: Duration = Duration::from_secs(20);

/// A snapshot as the remote sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteSnapshot {
    pub id: String,
    pub name: String,
    pub game_id: String,
    pub created_at: i64,
    pub size: u64,
    /// Remote-computed SHA-256 of the stored bytes, when it reports one.
    pub sha256: Option<String>,
    pub content_hash: String,
    pub file_count: u32,
}

/// An archive on disk, ready to go up.
#[derive(Debug, Clone)]
pub struct PreparedUpload {
    pub folder_id: String,
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub sha256: String,
    pub game_id: String,
    pub created_at: i64,
    pub content_hash: String,
    pub file_count: u32,
}

pub trait SnapshotRemote {
    fn upload(&self, upload: &PreparedUpload) -> impl Future<Output = AppResult<RemoteSnapshot>> + Send;
    fn list(&self, folder_id: &str) -> impl Future<Output = AppResult<Vec<RemoteSnapshot>>> + Send;
    fn delete(&self, id: &str) -> impl Future<Output = AppResult<()>> + Send;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadOutcome {
    pub snapshot: RemoteSnapshot,
    /// Ids actually deleted.
    pub pruned: Vec<String>,
}

/// Ids to delete so that the newest `keep` (at least 1) remain. `protect`
/// (the snapshot just uploaded) is never chosen, and neither is the newest one
/// of any other game id: the folder may have been another PC's, whose game
/// still counts on that version.
pub fn plan_prune(existing: &[RemoteSnapshot], keep: usize, protect: &str) -> Vec<String> {
    let keep = keep.max(1);
    let current = existing.iter().find(|s| s.id == protect).map(|s| s.game_id.as_str());
    let mut ordered: Vec<&RemoteSnapshot> = existing.iter().collect();
    // Newest first; the protected one counts as newest whatever its timestamp says.
    ordered.sort_by(|a, b| (b.id == protect).cmp(&(a.id == protect)).then(b.created_at.cmp(&a.created_at)).then(b.name.cmp(&a.name)));
    let mut seen = HashSet::new();
    let mut doomed = Vec::new();
    for (i, s) in ordered.into_iter().enumerate() {
        let newest_of_another = seen.insert(s.game_id.as_str()) && current != Some(s.game_id.as_str());
        if i >= keep && s.id != protect && !newest_of_another {
            doomed.push(s.id.clone());
        }
    }
    doomed
}

/// What became of a game's saves.
#[derive(Debug)]
pub enum Stored {
    /// The newest snapshot is exactly this already: nothing was uploaded,
    /// nothing deleted. Holds every snapshot of the folder.
    AlreadyThere(Vec<RemoteSnapshot>),
    Uploaded(UploadOutcome),
}

/// Stores the saves with `content_hash` in `folder_id` (see the module docs).
/// `prepare` packs them. `force` uploads even an identical copy.
///
/// This PC forgets what it uploaded when the account is disconnected, also
/// when Google ends the connection; only the remote can tell then.
pub async fn store<R, P, F>(
    remote: &R,
    folder_id: &str,
    content_hash: &str,
    keep: usize,
    force: bool,
    cancel: &CancelToken,
    prepare: P,
) -> AppResult<Stored>
where
    R: SnapshotRemote,
    P: FnOnce() -> F,
    F: Future<Output = AppResult<PreparedUpload>>,
{
    if !force {
        match cancel.run(remote.list(folder_id)).await {
            Ok(stored) if newest(&stored).is_some_and(|s| s.content_hash == content_hash) => return Ok(Stored::AlreadyThere(stored)),
            Ok(_) => {}
            // The upload would fail the same way.
            Err(err @ (AppError::AuthRequired | AppError::GoogleClientMissing | AppError::Cancelled)) => return Err(err),
            // A second copy is better than no backup.
            Err(err) => tracing::warn!(error = %err, "could not look for an identical snapshot; uploading"),
        }
    }
    let upload = prepare().await?;
    Ok(Stored::Uploaded(upload_then_prune(remote, &upload, keep, cancel).await?))
}

fn newest(stored: &[RemoteSnapshot]) -> Option<&RemoteSnapshot> {
    stored.iter().max_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.name.cmp(&b.name)))
}

/// Deletes what a cancelled upload may have left: only the copy with this
/// upload's own name, time and contents. Best effort; one that cannot be taken
/// back is a whole, valid snapshot and is recognised by the next backup.
async fn discard<R: SnapshotRemote>(remote: &R, upload: &PreparedUpload) {
    let is_ours =
        |s: &RemoteSnapshot| s.name == upload.name && s.created_at == upload.created_at && s.content_hash == upload.content_hash;
    let take_back = async {
        for copy in remote.list(&upload.folder_id).await?.iter().filter(|s| is_ours(s)) {
            remote.delete(&copy.id).await?;
        }
        AppResult::Ok(())
    };
    match tokio::time::timeout(DISCARD_LIMIT, take_back).await {
        Ok(Ok(())) => {}
        Ok(Err(err)) => tracing::warn!(error = %err, "could not look for what a cancelled upload left"),
        Err(_) => tracing::warn!("looking for what a cancelled upload left took too long"),
    }
}

pub async fn upload_then_prune<R: SnapshotRemote>(
    remote: &R,
    upload: &PreparedUpload,
    keep: usize,
    cancel: &CancelToken,
) -> AppResult<UploadOutcome> {
    // Nothing was sent yet: nothing to take back.
    cancel.check()?;
    let mut stored = match cancel.run(remote.upload(upload)).await {
        Err(AppError::Cancelled) => {
            discard(remote, upload).await;
            return Err(AppError::Cancelled);
        }
        sent => sent?,
    };
    let sha_ok = stored.sha256.as_deref().is_none_or(|sha| sha.eq_ignore_ascii_case(&upload.sha256));
    if stored.size != upload.size || !sha_ok {
        // The bad copy goes; the old snapshots stay untouched.
        if let Err(err) = remote.delete(&stored.id).await {
            tracing::warn!(error = %err, "could not delete an unverified upload");
        }
        return Err(AppError::Integrity("Yüklenen yedek doğrulanamadı (boyut ya da SHA-256 tutmuyor); eski yedeklere dokunulmadı".into()));
    }
    if stored.sha256.is_none() {
        tracing::warn!("remote reported no checksum; verified by size only");
        stored.sha256 = Some(upload.sha256.clone());
    }
    let existing = match remote.list(&upload.folder_id).await {
        Ok(list) => list,
        Err(err) => {
            tracing::warn!(error = %err, "could not list snapshots; skipping rotation");
            return Ok(UploadOutcome { snapshot: stored, pruned: Vec::new() });
        }
    };
    let mut pruned = Vec::new();
    for id in plan_prune(&existing, keep, &stored.id) {
        match remote.delete(&id).await {
            Ok(()) => pruned.push(id),
            Err(err) => tracing::warn!(error = %err, "could not prune an old snapshot"),
        }
    }
    Ok(UploadOutcome { snapshot: stored, pruned })
}

// ── Names ─────────────────────────────────────────────────────────────────

/// Unix seconds → `YYYYMMDD_HHMMSS` (UTC).
pub fn utc_stamp(unix: i64) -> String {
    let days = unix.div_euclid(86_400);
    let secs = unix.rem_euclid(86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}{month:02}{day:02}_{:02}{:02}{:02}", secs / 3600, secs % 3600 / 60, secs % 60)
}

/// `snapshot_<YYYYMMDD_HHMMSS>_<hash8>.tar.zst`
pub fn snapshot_name(created_at: i64, content_hash: &str) -> String {
    let short: String = content_hash.chars().take(8).collect();
    format!("snapshot_{}_{short}.tar.zst", utc_stamp(created_at))
}

/// Characters that make poor file/folder names on Windows or Drive clients.
fn clean_title(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { ' ' } else { c })
        .collect();
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let cleaned: String = cleaned.chars().take(80).collect();
    let cleaned = cleaned.trim_end_matches(['.', ' ']).to_owned();
    if cleaned.is_empty() { "Oyun".into() } else { cleaned }
}

/// `<Title> [<first 8 of the game id>]`
pub fn folder_name(title: &str, game_id: &str) -> String {
    let short: String = game_id.chars().filter(char::is_ascii_alphanumeric).take(8).collect();
    format!("{} [{short}]", clean_title(title))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Mutex;

    use super::*;

    pub(crate) fn snap(id: &str, created_at: i64) -> RemoteSnapshot {
        RemoteSnapshot {
            id: id.into(),
            name: format!("snapshot_{created_at}"),
            game_id: "g".into(),
            created_at,
            size: 10,
            sha256: Some("aa".into()),
            content_hash: "c".into(),
            file_count: 1,
        }
    }

    fn upload() -> PreparedUpload {
        PreparedUpload {
            folder_id: "folder".into(),
            name: "new".into(),
            path: PathBuf::from("x"),
            size: 10,
            sha256: "AA".into(),
            game_id: "g".into(),
            created_at: 100,
            content_hash: "c".into(),
            file_count: 1,
        }
    }

    #[derive(Default)]
    struct FakeRemote {
        stored: Mutex<Vec<RemoteSnapshot>>,
        fail_upload: bool,
        corrupt: bool,
        fail_list: bool,
        fail_delete: Vec<String>,
        deleted: Mutex<Vec<String>>,
        /// The upload never answers; `true` = although the copy arrived whole.
        hang: Option<bool>,
        hanging: tokio::sync::Notify,
        /// Cancelled in the moment the upload is done.
        then_cancel: CancelToken,
    }

    impl FakeRemote {
        fn with(existing: Vec<RemoteSnapshot>) -> Self {
            Self { stored: Mutex::new(existing), ..Self::default() }
        }
        fn ids(&self) -> Vec<String> {
            self.stored.lock().map(|s| s.iter().map(|x| x.id.clone()).collect()).unwrap_or_default()
        }
    }

    impl SnapshotRemote for FakeRemote {
        async fn upload(&self, upload: &PreparedUpload) -> AppResult<RemoteSnapshot> {
            if self.fail_upload {
                return Err(AppError::Remote("network down".into()));
            }
            let mut s = snap("new", upload.created_at);
            if self.corrupt {
                s.sha256 = Some("bb".into());
            }
            self.then_cancel.cancel();
            if let Some(arrived) = self.hang {
                if arrived {
                    let copy = RemoteSnapshot { name: upload.name.clone(), ..s };
                    self.stored.lock().map_err(|_| AppError::Remote("lock".into()))?.push(copy);
                }
                self.hanging.notify_one();
                return std::future::pending().await;
            }
            self.stored.lock().map_err(|_| AppError::Remote("lock".into()))?.push(s.clone());
            Ok(s)
        }
        async fn list(&self, _folder_id: &str) -> AppResult<Vec<RemoteSnapshot>> {
            if self.fail_list {
                return Err(AppError::Remote("list failed".into()));
            }
            Ok(self.stored.lock().map_err(|_| AppError::Remote("lock".into()))?.clone())
        }
        async fn delete(&self, id: &str) -> AppResult<()> {
            if self.fail_delete.iter().any(|f| f == id) {
                return Err(AppError::Remote("delete failed".into()));
            }
            self.deleted.lock().map_err(|_| AppError::Remote("lock".into()))?.push(id.into());
            self.stored.lock().map_err(|_| AppError::Remote("lock".into()))?.retain(|s| s.id != id);
            Ok(())
        }
    }

    #[test]
    fn plan_keeps_the_newest_and_never_the_protected() {
        let existing = vec![snap("a", 1), snap("b", 2), snap("c", 3), snap("new", 0)];
        assert_eq!(plan_prune(&existing, 2, "new"), vec!["b".to_owned(), "a".to_owned()]);
        assert_eq!(plan_prune(&existing, 0, "new"), vec!["c".to_owned(), "b".to_owned(), "a".to_owned()], "keep is at least 1");
        assert!(plan_prune(&existing, 10, "new").is_empty());
    }

    /// The PC that took another one's folder over used to rotate all of that
    /// PC's versions away, although their game went on elsewhere.
    #[test]
    fn plan_keeps_the_newest_version_of_every_other_game_id() {
        let of = |game: &str, id: &str, at: i64| RemoteSnapshot { game_id: game.into(), ..snap(id, at) };
        let existing = vec![
            of("desktop", "d1", 1),
            of("desktop", "d3", 3),
            of("desktop", "d2", 2),
            of("older", "o1", 0),
            of("laptop", "l1", 4),
            of("laptop", "l2", 5),
            of("laptop", "new", 6),
        ];
        assert_eq!(plan_prune(&existing, 2, "new"), ["l1", "d2", "d1"], "its own old versions go like the others'");
        assert_eq!(plan_prune(&existing, 5, "new"), ["d1"], "one that is among the newest is not kept on top");
    }

    #[tokio::test]
    async fn a_verified_upload_rotates_down_to_keep() -> AppResult<()> {
        let remote = FakeRemote::with((1..=5).map(|i| snap(&format!("s{i}"), i)).collect());
        let outcome = upload_then_prune(&remote, &upload(), 5, &CancelToken::default()).await?;
        assert_eq!(outcome.snapshot.id, "new");
        assert_eq!(outcome.pruned, vec!["s1".to_owned()]);
        assert_eq!(remote.ids(), vec!["s2", "s3", "s4", "s5", "new"]);
        Ok(())
    }

    /// Every reconnect (a "Testing" Google client is cut off after 7 days)
    /// used to upload the unchanged saves again; five of them, and the last
    /// five real versions were gone.
    #[tokio::test]
    async fn saves_the_newest_snapshot_already_holds_are_not_uploaded_again() -> AppResult<()> {
        let go = CancelToken::default();
        let version = |id: &str, at: i64, hash: &str| RemoteSnapshot { content_hash: hash.into(), ..snap(id, at) };
        let history = || vec![version("s2", 2, "older"), version("s3", 3, "now"), version("s1", 1, "oldest")];
        let remote = FakeRemote::with(history());
        for _ in 0..5 {
            let stored = store(&remote, "folder", "now", 3, false, &go, || async { Err(AppError::Remote("must not even be packed".into())) }).await?;
            assert!(matches!(stored, Stored::AlreadyThere(all) if all.len() == 3), "every version is reported back");
        }
        assert_eq!(remote.ids(), ["s2", "s3", "s1"], "nothing uploaded, nothing pruned");

        // The user went back to older saves: the newest snapshot is another one, so they go up.
        let stored = store(&remote, "folder", "older", 3, false, &go, || async { Ok(upload()) }).await?;
        assert!(matches!(stored, Stored::Uploaded(o) if o.pruned == ["s1"]));

        // Asked for explicitly: uploaded although it is there.
        let remote = FakeRemote::with(history());
        assert!(matches!(store(&remote, "folder", "now", 9, true, &go, || async { Ok(upload()) }).await?, Stored::Uploaded(_)));
        assert_eq!(remote.ids().len(), 4);

        // The list cannot be read: the backup matters more than a second copy, and nothing is deleted.
        let remote = FakeRemote { fail_list: true, ..FakeRemote::with(history()) };
        let stored = store(&remote, "folder", "now", 1, false, &go, || async { Ok(upload()) }).await?;
        assert!(matches!(stored, Stored::Uploaded(o) if o.pruned.is_empty()));
        Ok(())
    }

    /// Cancels while the upload hangs. More versions are there than are kept.
    async fn cancelled_while_uploading(arrived: bool) -> AppResult<FakeRemote> {
        let remote = FakeRemote { hang: Some(arrived), ..FakeRemote::with((1..=4).map(|i| snap(&format!("s{i}"), i)).collect()) };
        let cancel = CancelToken::default();
        let upload = upload();
        let stop = async {
            remote.hanging.notified().await;
            cancel.cancel();
        };
        let both = async { tokio::join!(upload_then_prune(&remote, &upload, 2, &cancel), stop).0 };
        let ended = tokio::time::timeout(Duration::from_secs(5), both).await;
        assert!(matches!(ended, Ok(Err(AppError::Cancelled))), "ends at once");
        Ok(remote)
    }

    #[tokio::test]
    async fn a_cancelled_upload_leaves_every_version() -> AppResult<()> {
        assert_eq!(cancelled_while_uploading(false).await?.ids(), ["s1", "s2", "s3", "s4"]);
        Ok(())
    }

    #[tokio::test]
    async fn a_copy_that_arrived_in_the_moment_of_the_cancel_is_taken_back() -> AppResult<()> {
        let remote = cancelled_while_uploading(true).await?;
        assert_eq!(remote.ids(), ["s1", "s2", "s3", "s4"]);
        assert_eq!(remote.deleted.lock().map(|d| d.clone()).unwrap_or_default(), ["new"], "only this upload's own copy");
        Ok(())
    }

    #[tokio::test]
    async fn cancelled_before_the_upload_sends_nothing() {
        let remote = FakeRemote::with(vec![snap("s1", 1)]);
        let cancel = CancelToken::default();
        // While packing: the archive may be whole, it is not sent.
        let packed = store(&remote, "folder", "now", 5, false, &cancel, || async {
            cancel.cancel();
            Ok(upload())
        });
        assert!(matches!(packed.await, Err(AppError::Cancelled)));
        assert_eq!(remote.ids(), ["s1"]);
    }

    /// The new copy is there and verified: the backup is done.
    #[tokio::test]
    async fn a_cancel_after_the_upload_is_too_late() -> AppResult<()> {
        let remote = FakeRemote::with((1..=3).map(|i| snap(&format!("s{i}"), i)).collect());
        let outcome = upload_then_prune(&remote, &upload(), 2, &remote.then_cancel).await?;
        assert!(remote.then_cancel.is_cancelled());
        assert_eq!(outcome.snapshot.id, "new");
        assert_eq!(remote.ids(), ["s3", "new"]);
        Ok(())
    }

    #[tokio::test]
    async fn a_failed_upload_deletes_nothing() {
        let remote = FakeRemote { fail_upload: true, ..FakeRemote::with((1..=6).map(|i| snap(&format!("s{i}"), i)).collect()) };
        assert!(upload_then_prune(&remote, &upload(), 5, &CancelToken::default()).await.is_err());
        assert_eq!(remote.ids().len(), 6);
    }

    #[tokio::test]
    async fn a_corrupt_upload_is_removed_and_old_snapshots_stay() {
        let remote = FakeRemote { corrupt: true, ..FakeRemote::with((1..=5).map(|i| snap(&format!("s{i}"), i)).collect()) };
        let result = upload_then_prune(&remote, &upload(), 5, &CancelToken::default()).await;
        assert!(matches!(result, Err(AppError::Integrity(_))));
        assert_eq!(remote.ids(), vec!["s1", "s2", "s3", "s4", "s5"]);
    }

    #[tokio::test]
    async fn delete_and_list_failures_do_not_fail_the_backup() -> AppResult<()> {
        let remote = FakeRemote { fail_delete: vec!["s1".into()], ..FakeRemote::with((1..=6).map(|i| snap(&format!("s{i}"), i)).collect()) };
        let outcome = upload_then_prune(&remote, &upload(), 5, &CancelToken::default()).await?;
        assert_eq!(outcome.pruned, vec!["s2".to_owned()], "s1 failed and is reported as not pruned");

        let remote = FakeRemote { fail_list: true, ..FakeRemote::with(vec![snap("s1", 1)]) };
        assert!(upload_then_prune(&remote, &upload(), 1, &CancelToken::default()).await?.pruned.is_empty());
        Ok(())
    }

    #[test]
    fn stamps_and_names_are_stable() {
        assert_eq!(utc_stamp(0), "19700101_000000");
        assert_eq!(utc_stamp(951_782_400), "20000229_000000");
        assert_eq!(utc_stamp(1_765_584_245), "20251213_000405");
        assert_eq!(snapshot_name(1_765_584_245, "a1b2c3d4e5f6"), "snapshot_20251213_000405_a1b2c3d4.tar.zst");
        assert_eq!(folder_name("Hades: Battle/Out?", "3f2a9c1e-77aa-4b"), "Hades Battle Out [3f2a9c1e]");
        assert_eq!(folder_name("...", "x"), "Oyun [x]");
    }
}
