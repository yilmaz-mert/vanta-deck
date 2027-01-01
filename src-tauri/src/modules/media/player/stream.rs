//! A film that is still arriving, read by mpv over `http://127.0.0.1`: a small
//! server for this one file, for as long as [`Stream`] lives.
//!
//! It hands out nothing but bytes that were checked. Where some are missing
//! the connection stays open and silent, and mpv waits. What the server has to
//! do is in Emaki's `docs/managed-api.md` ("What a server of films must do"),
//! measured with the real mpv.
//!
//! Other programs on this computer can reach the port, and so can a web page:
//! a request needs the secret in its header and our own address as `Host`.
//! Neither the secret nor the address is ever logged.

use std::collections::BTreeMap;
use std::io;
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, SeekFrom};
use tokio::net::tcp::OwnedReadHalf;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

use crate::core::error::{AppError, AppResult};
use crate::core::playable::Arrival;

const PATH: &str = "/film";
pub const HEADER: &str = "X-Emaki";
const HEAD_LIMIT: usize = 8 * 1024;
const HEAD_WITHIN: Duration = Duration::from_secs(10);
const CHUNK: u64 = 256 * 1024;
/// So long somebody who has just gone elsewhere may still be read to the hole.
/// Longer than the player waits before it says so again.
const CUT_FOR: Duration = Duration::from_secs(4);
/// mpv has one or two; more are somebody else's, or left over from seeking.
const MOST: usize = 32;

/// Dropping it closes every connection and the port.
pub struct Stream {
    url: String,
    secret: String,
    shared: Arc<Shared>,
}

struct Shared {
    arrival: watch::Sender<Arc<Arrival>>,
    cut: watch::Sender<Option<Cut>>,
    stop: watch::Sender<bool>,
    readers: Mutex<Readers>,
}

/// Connections that wait for missing bytes and are older than `before` are closed.
#[derive(Clone, Copy)]
struct Cut {
    before: Instant,
    said: Instant,
}

impl Cut {
    /// One that comes to a hole much later has been read all the time: it is
    /// the one the player wants.
    fn means(&self, since: Instant, waits_since: Instant) -> bool {
        since < self.before && waits_since <= self.said + CUT_FOR
    }
}

#[derive(Default)]
struct Readers {
    next: u64,
    /// By age, the youngest last.
    open: BTreeMap<u64, Reader>,
    /// Where the last one was when it closed: mpv closes it when its memory is full.
    last: u64,
    /// When the last one came in.
    asked: Option<Instant>,
}

#[derive(Clone, Copy)]
struct Reader {
    at: u64,
    waits: bool,
}

impl Shared {
    fn readers(&self) -> MutexGuard<'_, Readers> {
        self.readers.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One connection, for as long as it is served.
struct Seat {
    shared: Arc<Shared>,
    number: u64,
}

impl Seat {
    /// `None`: there are too many.
    fn take(shared: &Arc<Shared>, at: u64) -> Option<Self> {
        let mut readers = shared.readers();
        if readers.open.len() >= MOST {
            return None;
        }
        readers.next += 1;
        let number = readers.next;
        readers.open.insert(number, Reader { at, waits: false });
        readers.asked = Some(Instant::now());
        Some(Self { shared: shared.clone(), number })
    }

    fn is(&self, at: u64, waits: bool) {
        if let Some(reader) = self.shared.readers().open.get_mut(&self.number) {
            *reader = Reader { at, waits };
        }
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let mut readers = self.shared.readers();
        if let Some(reader) = readers.open.remove(&self.number)
            && readers.open.is_empty()
        {
            readers.last = reader.at;
        }
    }
}

impl Stream {
    pub async fn open(first: Arrival) -> AppResult<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = listener.local_addr()?.port();
        let mut random = [0_u8; 32];
        getrandom::fill(&mut random).map_err(|_| AppError::Remote("Windows rastgele sayı vermedi".into()))?;
        let secret: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        let shared = Arc::new(Shared {
            arrival: watch::Sender::new(Arc::new(first)),
            cut: watch::Sender::new(None),
            stop: watch::Sender::new(false),
            readers: Mutex::default(),
        });
        let served = shared.clone();
        let door = Arc::new(Door { host: format!("127.0.0.1:{port}"), secret: secret.clone() });
        tauri::async_runtime::spawn(async move {
            let mut stop = served.stop.subscribe();
            loop {
                let asked = tokio::select! {
                    asked = listener.accept() => asked,
                    _ = stop.wait_for(|stop| *stop) => return,
                };
                let Ok((client, _)) = asked else {
                    // Out of handles or memory: not again at once.
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                };
                let (shared, door) = (served.clone(), door.clone());
                tauri::async_runtime::spawn(async move {
                    let mut stop = shared.stop.subscribe();
                    tokio::select! {
                        done = answer(client, &shared, &door) => if let Err(err) = done {
                            tracing::debug!(kind = ?err.kind(), "a connection of the player ended");
                        },
                        _ = stop.wait_for(|stop| *stop) => {}
                    }
                });
            }
        });
        Ok(Self { url: format!("http://127.0.0.1:{port}{PATH}"), secret, shared })
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn secret(&self) -> &str {
        &self.secret
    }

    pub fn arrival(&self) -> Arc<Arrival> {
        self.shared.arrival.borrow().clone()
    }

    /// What is there now.
    pub fn arrived(&self, arrival: Arrival) {
        self.shared.arrival.send_replace(Arc::new(arrival));
    }

    /// Somebody went elsewhere in the film `age` seconds before `said`: whoever
    /// waited before that waits for what nobody wants to see now.
    pub fn cut(&self, age: f64, said: Instant) {
        let age = Duration::try_from_secs_f64(age.max(0.0)).unwrap_or(Duration::ZERO);
        self.shared.cut.send_replace(said.checked_sub(age).map(|before| Cut { before, said }));
    }

    /// Where the film is read: by the youngest connection, which mpv opened last.
    pub fn reading(&self) -> u64 {
        let readers = self.shared.readers();
        readers.open.last_key_value().map_or(readers.last, |(_, reader)| reader.at)
    }

    /// Whether the player waits for bytes that are not there: the connection
    /// it opened last does.
    pub fn waits(&self) -> bool {
        self.shared.readers().open.last_key_value().is_some_and(|(_, reader)| reader.waits)
    }

    /// When the player asked for something last.
    pub fn asked(&self) -> Option<Instant> {
        self.shared.readers().asked
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.shared.stop.send_replace(true);
    }
}

/// Who may come in.
struct Door {
    host: String,
    secret: String,
}

struct Asked {
    /// `HEAD`: how long it is, and nothing of it.
    only_head: bool,
    range: Option<(u64, Option<u64>)>,
}

impl Door {
    /// `Err`: the status it is refused with.
    fn ask(&self, head: &str) -> Result<Asked, &'static str> {
        let mut lines = head.split("\r\n");
        let mut first = lines.next().unwrap_or_default().split(' ');
        let (method, path) = (first.next().unwrap_or_default(), first.next().unwrap_or_default());
        let headers: Vec<(&str, &str)> = lines.filter_map(|line| line.split_once(':')).map(|(name, value)| (name.trim(), value.trim())).collect();
        let only = |wanted: &str| {
            let mut found = headers.iter().filter(|(name, _)| name.eq_ignore_ascii_case(wanted)).map(|(_, value)| *value);
            found.next().filter(|_| found.next().is_none())
        };
        if only("host") != Some(&self.host) || !same(only(HEADER).unwrap_or_default(), &self.secret) || path != PATH {
            return Err("403 Forbidden");
        }
        if !matches!(method, "GET" | "HEAD") {
            return Err("405 Method Not Allowed");
        }
        Ok(Asked { only_head: method == "HEAD", range: only("range").and_then(range) })
    }
}

/// Without telling by its time how much of it was right.
fn same(given: &str, secret: &str) -> bool {
    given.len() == secret.len() && given.bytes().zip(secret.bytes()).fold(0, |differs, (a, b)| differs | (a ^ b)) == 0
}

/// `bytes=a-` or `bytes=a-b`. Anything else is ignored, as the standard has it.
fn range(value: &str) -> Option<(u64, Option<u64>)> {
    let (from, to) = value.strip_prefix("bytes=")?.split_once('-')?;
    let from = from.parse().ok()?;
    let to = if to.is_empty() { None } else { Some(to.parse().ok().filter(|to| *to >= from)?) };
    Some((from, to))
}

async fn answer(client: TcpStream, shared: &Arc<Shared>, door: &Door) -> io::Result<()> {
    client.set_nodelay(true)?;
    let (mut read, mut write) = client.into_split();
    let head = tokio::time::timeout(HEAD_WITHIN, head_of(&mut read)).await.map_err(|_| io::ErrorKind::TimedOut)??;
    let refuse = |status: &str| format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    let asked = match door.ask(&head) {
        Ok(asked) => asked,
        Err(status) => return write.write_all(refuse(status).as_bytes()).await,
    };
    // Its age counts from here: the request was there when it was read.
    let since = Instant::now();
    let bytes = shared.arrival.borrow().bytes;
    let part = match asked.range {
        Some((from, _)) if from >= bytes => {
            let head = format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{bytes}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            return write.write_all(head.as_bytes()).await;
        }
        Some((from, to)) => from..to.map_or(bytes, |to| to.saturating_add(1).min(bytes)),
        None => 0..bytes,
    };
    let Some(seat) = Seat::take(shared, part.start) else { return write.write_all(refuse("503 Service Unavailable").as_bytes()).await };
    let status = match asked.range {
        Some(_) => format!("206 Partial Content\r\nContent-Range: bytes {}-{}/{bytes}", part.start, part.end - 1),
        None => "200 OK".into(),
    };
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", part.end - part.start);
    write.write_all(head.as_bytes()).await?;
    if asked.only_head {
        return Ok(());
    }
    // Nobody reads the answer any more once the other side says something, or goodbye.
    let mut nothing = [0_u8; 1];
    tokio::select! {
        done = send(&mut write, shared, &seat, part, since) => done,
        _ = read.read(&mut nothing) => Ok(()),
    }
}

async fn head_of(read: &mut OwnedReadHalf) -> io::Result<String> {
    let mut head = Vec::new();
    let mut some = [0_u8; 1024];
    loop {
        let count = read.read(&mut some).await?;
        head.extend_from_slice(some.get(..count).unwrap_or_default());
        if let Some(end) = head.windows(4).position(|four| four == b"\r\n\r\n") {
            head.truncate(end);
            return String::from_utf8(head).map_err(|_| io::ErrorKind::InvalidData.into());
        }
        if count == 0 || head.len() > HEAD_LIMIT {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
}

/// `part` of the film, as it arrives.
async fn send(write: &mut (impl AsyncWriteExt + Unpin), shared: &Shared, seat: &Seat, part: Range<u64>, since: Instant) -> io::Result<()> {
    let mut arrivals = shared.arrival.subscribe();
    let mut cuts = shared.cut.subscribe();
    let path = arrivals.borrow_and_update().path.clone();
    let mut file = tokio::fs::File::open(path).await?;
    let mut at = part.start;
    let mut buffer = Vec::new();
    let mut waits_since = None;
    while at < part.end {
        let there = arrivals.borrow_and_update().whole_to(at).min(part.end);
        if there <= at {
            let waits_since = *waits_since.get_or_insert_with(Instant::now);
            seat.is(at, true);
            tokio::select! {
                changed = arrivals.changed() => changed.map_err(|_| io::ErrorKind::ConnectionAborted)?,
                _ = cuts.wait_for(|cut| cut.is_some_and(|cut| cut.means(since, waits_since))) => return Ok(()),
            }
            continue;
        }
        waits_since = None;
        let len = (there - at).min(CHUNK);
        file.seek(SeekFrom::Start(at)).await?;
        buffer.resize(usize::try_from(len).map_err(|_| io::ErrorKind::InvalidInput)?, 0);
        // A file that is shorter than it says is broken: an error, not zeros.
        file.read_exact(&mut buffer).await?;
        write.write_all(&buffer).await?;
        at += len;
        seat.is(at, false);
    }
    write.flush().await?;
    write.shutdown().await
}

#[cfg(test)]
#[expect(clippy::single_range_in_vec_init, reason = "the one part that is there")]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::core::playable::Fetch;
    use crate::core::test_support::scratch;

    const SOON: Duration = Duration::from_secs(5);
    /// Nothing comes in this time, so nothing comes.
    const QUIET: Duration = Duration::from_millis(80);

    /// A file whose missing bytes are zeros on the disk, as the engine leaves them.
    struct Film {
        root: PathBuf,
        bytes: Vec<u8>,
        stream: Stream,
    }

    fn arrival(root: &std::path::Path, bytes: usize, whole: Vec<Range<u64>>) -> Arrival {
        Arrival { path: root.join("film.mkv"), bytes: bytes as u64, whole, speed: 0, limit: None, fetch: Fetch::Arriving { peers: 1 } }
    }

    async fn film(whole: Vec<Range<u64>>) -> AppResult<Film> {
        let root = scratch("stream")?;
        let bytes: Vec<u8> = (0..600_000_u32).map(|i| (i % 251) as u8 + 1).collect();
        let film = Film { stream: Stream::open(arrival(&root, bytes.len(), whole.clone())).await?, bytes, root };
        film.arrive(whole)?;
        Ok(film)
    }

    impl Film {
        fn arrive(&self, whole: Vec<Range<u64>>) -> AppResult<()> {
            let mut there = vec![0; self.bytes.len()];
            for part in &whole {
                let part = part.start as usize..part.end as usize;
                if let (Some(to), Some(from)) = (there.get_mut(part.clone()), self.bytes.get(part)) {
                    to.copy_from_slice(from);
                }
            }
            std::fs::write(self.root.join("film.mkv"), there)?;
            self.stream.arrived(arrival(&self.root, self.bytes.len(), whole));
            Ok(())
        }

        async fn ask(&self, head: &str) -> AppResult<TcpStream> {
            let host = self.host();
            let mut client = TcpStream::connect(&host).await?;
            client.write_all(head.replace("HOST", &host).replace("SECRET", self.stream.secret()).as_bytes()).await?;
            Ok(client)
        }

        async fn from(&self, at: u64) -> AppResult<TcpStream> {
            self.ask(&format!("GET /film HTTP/1.1\r\nHost: HOST\r\nx-emaki: SECRET\r\nRange: bytes={at}-\r\n\r\n")).await
        }

        fn host(&self) -> String {
            self.stream.url().trim_start_matches("http://").trim_end_matches(PATH).to_owned()
        }

        /// Until the server has noticed.
        async fn until(&self, is: impl Fn(&Stream) -> bool) -> AppResult<()> {
            let waited = tokio::time::timeout(SOON, async {
                while !is(&self.stream) {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            });
            waited.await.map_err(|_| AppError::NotFound("a state of the server".into()))
        }
    }

    /// What it says before the film, in small letters.
    async fn head(client: &mut TcpStream) -> AppResult<String> {
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(tokio::time::timeout(SOON, client.read_u8()).await.map_err(|_| AppError::NotFound("answer".into()))??);
        }
        Ok(String::from_utf8_lossy(&head).to_lowercase())
    }

    /// What comes until nothing does; and whether that is because it was closed.
    async fn body(client: &mut TcpStream) -> AppResult<(Vec<u8>, bool)> {
        let mut body = Vec::new();
        let mut some = vec![0; 64 * 1024];
        while let Ok(count) = tokio::time::timeout(QUIET, client.read(&mut some)).await {
            match count {
                Ok(0) | Err(_) => return Ok((body, true)),
                Ok(count) => body.extend_from_slice(some.get(..count).unwrap_or_default()),
            }
        }
        Ok((body, false))
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn it_never_gives_a_byte_that_is_missing_and_goes_on_when_it_comes() -> AppResult<()> {
        let film = film(vec![0..100_000, 500_000..600_000]).await?;
        let mut client = film.from(90_000).await?;
        let said = head(&mut client).await?;
        assert!(said.starts_with("http/1.1 206") && said.contains("content-range: bytes 90000-599999/600000") && said.contains("content-length: 510000"), "{said}");
        let (got, closed) = body(&mut client).await?;
        assert!(got == film.bytes[90_000..100_000] && !closed, "{} bytes, and then it is silent", got.len());
        assert!(film.stream.waits() && film.stream.reading() == 100_000);

        film.arrive(vec![0..300_000, 500_000..600_000])?;
        let (got, closed) = body(&mut client).await?;
        assert!(got == film.bytes[100_000..300_000] && !closed);
        film.arrive(vec![0..600_000])?;
        let (got, closed) = body(&mut client).await?;
        assert!(got == film.bytes[300_000..] && closed, "to its end, and then goodbye");
        film.until(|stream| !stream.waits()).await?;
        assert_eq!(film.stream.reading(), 600_000, "where the last one was");
        Ok(std::fs::remove_dir_all(film.root)?)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn strangers_get_nothing() -> AppResult<()> {
        let film = film(vec![0..600_000]).await?;
        let get = "GET /film HTTP/1.1\r\nHost: HOST\r\nX-Emaki: SECRET\r\n";
        let wrong = "0".repeat(64);
        for (request, status) in [
            (format!("{get}\r\n"), "200"),
            (format!("{get}Range: bytes=10-19\r\n\r\n"), "206"),
            (format!("{get}Range: bytes=600000-\r\n\r\n"), "416"),
            (get.replace("GET", "HEAD") + "\r\n", "200"),
            (get.replace("X-Emaki: SECRET\r\n", "") + "\r\n", "403"),
            (get.replace("SECRET", &wrong) + "\r\n", "403"),
            (format!("{get}X-Emaki: {wrong}\r\n\r\n"), "403"),
            (get.replace("HOST", "evil.test") + "\r\n", "403"),
            (get.replace("Host: HOST\r\n", "") + "\r\n", "403"),
            (get.replace("/film", "/film?SECRET") + "\r\n", "403"),
            (get.replace("GET", "POST") + "\r\n", "405"),
        ] {
            let mut client = film.ask(&request).await?;
            let said = head(&mut client).await?;
            assert!(said.starts_with(&format!("http/1.1 {status}")), "{status}: {said}");
            let (got, closed) = body(&mut client).await?;
            let expected = match (status, request.contains("10-19")) {
                _ if request.starts_with("HEAD") => 0,
                ("200", _) => 600_000,
                ("206", true) => 10,
                _ => 0,
            };
            assert!(got.len() == expected && closed, "{status}: {} bytes", got.len());
        }
        let mut client = film.ask(&"x".repeat(HEAD_LIMIT + 2000)).await?;
        assert!(body(&mut client).await?.0.is_empty(), "no end of the head");
        assert!(!film.stream.url().contains(film.stream.secret()));
        Ok(std::fs::remove_dir_all(film.root)?)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn after_a_seek_only_the_older_ones_that_wait_are_closed() -> AppResult<()> {
        let film = film(vec![0..1000, 300_000..300_100]).await?;
        let mut old = film.from(500).await?;
        assert_eq!(body(&mut old).await?.0.len() - head_len(&film, 500), 500);
        tokio::time::sleep(Duration::from_millis(300)).await;
        let mut young = film.from(300_050).await?;
        film.until(|stream| stream.reading() == 300_100).await?;
        film.stream.cut(0.2, Instant::now());
        assert!(body(&mut old).await?.1, "it waited for what nobody wants to see now");
        assert!(!body(&mut young).await?.1);
        // One that is read the whole time and comes to a hole long after the seek is not meant.
        tokio::time::sleep(CUT_FOR).await;
        film.stream.cut(0.0, Instant::now());
        assert!(body(&mut young).await?.1);
        Ok(std::fs::remove_dir_all(film.root)?)
    }

    fn head_len(film: &Film, at: u64) -> usize {
        let bytes = film.bytes.len() as u64;
        format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {at}-{}/{bytes}\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes - 1, bytes - at).len()
    }

    #[test]
    fn a_hole_reached_long_after_a_seek_is_waited_at() {
        let begun = Instant::now();
        let later = |ms| begun + Duration::from_millis(ms);
        let cut = Cut { before: later(5_000), said: later(5_200) };
        assert!(cut.means(begun, later(100)) && cut.means(begun, later(9_000)));
        assert!(!cut.means(begun, later(60_000)), "it plays on from there");
        assert!(!cut.means(later(5_100), later(5_150)), "that is the new place");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn it_goes_with_the_film_and_with_the_reader() -> AppResult<()> {
        let film = film(vec![0..1000]).await?;
        let mut client = film.from(0).await?;
        head(&mut client).await?;
        film.until(Stream::waits).await?;
        drop(client);
        film.until(|stream| !stream.waits()).await?;

        let mut client = film.from(0).await?;
        head(&mut client).await?;
        let (host, Film { root, stream, .. }) = (film.host(), film);
        drop(stream);
        assert!(body(&mut client).await?.1);
        tokio::time::sleep(QUIET).await;
        assert!(TcpStream::connect(host).await.is_err(), "nobody is at the door any more");
        Ok(std::fs::remove_dir_all(root)?)
    }
}
