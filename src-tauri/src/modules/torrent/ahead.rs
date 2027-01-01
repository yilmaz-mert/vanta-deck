//! Which part of a file is there, and which place of a download is fetched
//! first (Stage 3 of films and series: watching while it arrives).
//!
//! # Interface
//! - [`whole_parts`]: the checked parts of one file, from the engine's pieces.
//! - [`Pointer::point`]: the one place that comes before all others.
//!
//! The engine gives priority to what somebody reads through one of its
//! streams: the next 256 MiB from the stream's place. [`Pointer`] owns the only
//! stream there ever is and never reads from it, it only moves it. Every
//! stream keeps one of the engine's few blocking threads for itself: with
//! eight of them nothing would be written any more, so there is one, however
//! many connections the player opens. Which files are downloaded is never
//! changed: a torrent that has all of its chosen files counts as finished,
//! and the rest would be deleted.

use std::io::SeekFrom;
use std::ops::Range;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use librqbit::api::{Api, TorrentIdOrHash};
use librqbit::{ManagedTorrent, Session, TorrentStatsState};
use tokio::io::AsyncSeek;

use super::service::relative_path;

/// The engine answers at once, or it is busy with something that takes long.
const WITHIN: Duration = Duration::from_secs(5);
/// A download that failed and was started again has forgotten its streams, and
/// says nothing about it: after this time a new one is taken.
const RENEW: Duration = Duration::from_secs(30);

struct Pointed {
    torrent: usize,
    file: usize,
    at: u64,
    since: Instant,
    stream: Pin<Box<dyn AsyncSeek + Send>>,
}

#[derive(Default)]
pub struct Pointer {
    held: Option<Pointed>,
}

impl Pointer {
    /// `at` of the file `listed` first; without a download that runs or is
    /// paused, or without `wish`, nothing is.
    pub async fn point(&mut self, wish: Option<(&Arc<ManagedTorrent>, &str, u64)>) {
        let place = wish.and_then(|(handle, listed, at)| {
            let stats = handle.stats();
            let ready = !stats.finished && matches!(stats.state, TorrentStatsState::Live | TorrentStatsState::Paused);
            let file = ready.then(|| file_of(handle, listed)).flatten()?;
            (at < file.1.end - file.1.start).then_some((handle, file.0, at))
        });
        let Some((handle, file, at)) = place else {
            self.held = None;
            return;
        };
        let known = self.held.as_mut().filter(|held| (held.torrent, held.file) == (handle.id(), file) && held.since.elapsed() < RENEW);
        if let Some(held) = known {
            if held.at != at && held.stream.as_mut().start_seek(SeekFrom::Start(at)).is_ok() {
                held.at = at;
            }
            return;
        }
        // Its thread goes back first.
        self.held = None;
        match tokio::time::timeout(WITHIN, handle.clone().stream(file)).await {
            Ok(Ok(stream)) => {
                let mut stream: Pin<Box<dyn AsyncSeek + Send>> = Box::pin(stream);
                if stream.as_mut().start_seek(SeekFrom::Start(at)).is_ok() {
                    self.held = Some(Pointed { torrent: handle.id(), file, at, since: Instant::now(), stream });
                }
            }
            // The engine's words may name a file.
            Ok(Err(_)) => tracing::debug!(torrent_id = handle.id(), "the engine did not take a place to fetch first"),
            Err(_) => tracing::debug!(torrent_id = handle.id(), "the engine was too busy for a place to fetch first"),
        }
    }
}

/// Its number and its bytes in the torrent.
fn file_of(handle: &ManagedTorrent, listed: &str) -> Option<(usize, Range<u64>)> {
    let found = handle.with_metadata(|meta| {
        let mut files = meta.file_infos.iter().enumerate();
        files.find(|(_, file)| !file.attrs.padding && relative_path(&file.relative_filename) == listed).map(|(index, file)| (index, file.offset_in_torrent..file.offset_in_torrent + file.len))
    });
    found.ok().flatten()
}

/// How long the file `listed` is, and which parts of it were checked; `None`
/// for those while the engine cannot tell. `None` altogether: there is no such file.
pub fn whole_parts(session: Arc<Session>, handle: &ManagedTorrent, listed: &str) -> Option<(u64, Option<Vec<Range<u64>>>)> {
    let (_, file) = file_of(handle, listed)?;
    let piece = handle.with_metadata(|meta| u64::from(meta.lengths().default_piece_length())).ok()?;
    let have = Api::new(session, None).api_dump_haves(TorrentIdOrHash::Id(handle.id())).ok();
    let whole = have.map(|(have, _)| parts(|index| have.get(index).is_some_and(|bit| *bit), piece, &file));
    Some((file.end - file.start, whole))
}

/// The bytes of `file` (a part of the torrent) whose pieces are there, counted from its start.
fn parts(have: impl Fn(usize) -> bool, piece: u64, file: &Range<u64>) -> Vec<Range<u64>> {
    let mut parts: Vec<Range<u64>> = Vec::new();
    if piece == 0 || file.is_empty() {
        return parts;
    }
    for index in file.start / piece..=(file.end - 1) / piece {
        if !usize::try_from(index).is_ok_and(&have) {
            continue;
        }
        let start = (index * piece).max(file.start) - file.start;
        let end = ((index + 1) * piece).min(file.end) - file.start;
        match parts.last_mut().filter(|last| last.end == start) {
            Some(last) => last.end = end,
            None => parts.push(start..end),
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;
    use std::path::Path;

    use super::*;
    use crate::core::error::{AppError, AppResult};
    use crate::core::test_support::scratch;

    #[test]
    fn a_file_has_what_its_pieces_have() {
        let of = |have: &[usize], file: Range<u64>| parts(|index| have.contains(&index), 100, &file);
        assert_eq!(of(&[0, 1, 3], 0..400), [0..200, 300..400]);
        // It begins and ends in the middle of pieces it shares with its neighbours.
        assert_eq!(of(&[1, 2, 4], 150..430), [0..150, 250..280]);
        assert_eq!(of(&[0, 1, 2, 3, 4], 150..430), std::slice::from_ref(&(0..280)));
        assert_eq!(of(&[1], 110..120), std::slice::from_ref(&(0..10)));
        assert!(of(&[], 0..400).is_empty() && of(&[0], 5..5).is_empty() && parts(|_| true, 0, &(0..9)).is_empty());
    }

    /// With the real engine and a second session on this computer that shares
    /// the file (127.0.0.1, no DHT, no tracker): what is pointed at comes
    /// before the rest, also after it was pointed elsewhere.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_place_somebody_watches_comes_first() -> AppResult<()> {
        use librqbit::spawn_utils::BlockingSpawner;
        use librqbit::{AddTorrent, AddTorrentOptions, AddTorrentResponse, CreateTorrentOptions, ListenerMode, ListenerOptions, SessionOptions, create_torrent};

        const PIECE: u32 = 64 * 1024;
        const SIZE: u64 = PIECE as u64 * 256;
        let failed = |err: anyhow::Error| AppError::Remote(err.to_string());
        let alone = || SessionOptions { dht: None, persistence: None, listen: None, disable_trackers: true, disable_local_service_discovery: true, ..SessionOptions::default() };
        let add = |dir: &Path| AddTorrentOptions { output_folder: Some(dir.to_string_lossy().into_owned()), overwrite: true, ..AddTorrentOptions::default() };
        let base = scratch("torrent-ahead")?;
        let (shared, to) = (base.join("shared"), base.join("to"));
        std::fs::create_dir_all(&shared)?;
        std::fs::create_dir_all(&to)?;
        let bytes: Vec<u8> = (0..PIECE * 256).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        std::fs::write(shared.join("film.mkv"), bytes)?;
        let options = CreateTorrentOptions { piece_length: Some(PIECE), ..CreateTorrentOptions::default() };
        let torrent = create_torrent(&shared, options, &BlockingSpawner::new(2)).await.and_then(|torrent| torrent.as_bytes()).map_err(failed)?;
        let listen = ListenerOptions { mode: ListenerMode::TcpOnly, listen_addr: ([127, 0, 0, 1], 0).into(), ..ListenerOptions::default() };
        let sharer = Session::new_with_opts(shared.clone(), SessionOptions { listen: Some(listen), ..alone() }).await.map_err(failed)?;
        sharer.add_torrent(AddTorrent::from_bytes(torrent.clone()), Some(add(&shared))).await.map_err(failed)?;
        let port = sharer.listen_addr().map(|address| address.port()).ok_or_else(|| AppError::NotFound("port".into()))?;

        let getter = Session::new_with_opts(to.clone(), alone()).await.map_err(failed)?;
        // All of it takes eight seconds; what is pointed at is there long before.
        getter.ratelimits.set_download_bps(NonZeroU32::new(PIECE * 32));
        let options = AddTorrentOptions { initial_peers: Some(vec![([127, 0, 0, 1], port).into()]), paused: true, ..add(&to) };
        let AddTorrentResponse::Added(_, handle) = getter.add_torrent(AddTorrent::from_bytes(torrent), Some(options)).await.map_err(failed)? else { return Err(AppError::Conflict("added".into())) };
        let parts = || whole_parts(getter.clone(), &handle, "film.mkv").and_then(|(_, whole)| whole).unwrap_or_default();
        let deadline = Instant::now() + Duration::from_secs(30);
        let has = async |part: Range<u64>| {
            while !parts().iter().any(|whole| whole.start <= part.start && whole.end >= part.end) {
                assert!(Instant::now() < deadline, "{part:?} did not come");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        let there = || parts().iter().map(|part| part.end - part.start).sum::<u64>();

        let mut pointer = Pointer::default();
        while !matches!(handle.stats().state, TorrentStatsState::Paused) {
            assert!(Instant::now() < deadline, "it was never checked");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        for place in [SIZE / 4 * 3, SIZE / 2] {
            pointer.point(Some((&handle, "film.mkv", place))).await;
            if handle.is_paused() {
                getter.unpause(&handle).await.map_err(failed)?;
            }
            has(place..place + u64::from(PIECE) * 16).await;
        }
        assert!(there() < SIZE, "the rest is still on its way");
        pointer.point(None).await;
        assert!(pointer.held.is_none(), "its thread goes back to the engine");
        getter.stop().await;
        sharer.stop().await;
        Ok(std::fs::remove_dir_all(base)?)
    }
}
