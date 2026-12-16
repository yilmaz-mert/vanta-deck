//! One measurement a second, for as long as somebody looks at it.
//!
//! The latest one lies in a `tokio::sync::watch` channel; nothing goes over
//! the event bus, nothing is kept. A page asks with [`Feed::next`], which
//! waits for a measurement it has not seen. The thread that measures starts
//! with the first question and ends when nobody has asked for a few seconds:
//! a closed page costs nothing.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tokio::sync::watch;

use vanta_hw_service::protocol::Snapshot;

use super::model::{HardwareError, LiveService, Telemetry, Volume};
use vanta_hw_service::model::Readings;

pub const TICK: Duration = Duration::from_secs(1);
/// Between two questions nobody listens for a moment; this many ticks in a
/// row mean that the page is gone.
const IDLE_TICKS: u32 = 3;
/// The first measurement has to load the graphics library; a service that
/// hangs is given up after twelve seconds.
const PATIENCE: Duration = Duration::from_secs(20);

/// What one look at the hardware brings.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Measured {
    pub readings: Readings,
    pub volumes: Vec<Volume>,
    pub service: Option<LiveService>,
}

/// Where measurements come from. Blocking; lives and dies on the thread that
/// measures, as Windows' performance counters want it.
pub trait Source {
    fn measure(&mut self) -> Measured;
}

/// Cheap `Clone` handle; all clones share the channel.
#[derive(Clone)]
pub struct Feed {
    shared: Arc<Shared>,
    source: Arc<dyn Fn() -> Box<dyn Source> + Send + Sync>,
    tick: Duration,
}

struct Shared {
    latest: watch::Sender<Option<Arc<Telemetry>>>,
    seq: AtomicU64,
    sampler: Mutex<Option<JoinHandle<()>>>,
}

impl Shared {
    fn sampler(&self) -> MutexGuard<'_, Option<JoinHandle<()>>> {
        self.sampler.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn numbered(&self, measured: Measured) -> Arc<Telemetry> {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        Arc::new(Telemetry { seq, readings: measured.readings, volumes: measured.volumes, service: measured.service })
    }
}

impl From<Snapshot> for LiveService {
    fn from(snapshot: Snapshot) -> Self {
        Self { profile: snapshot.profile, engine: snapshot.engine, driver: snapshot.driver, calibrations: snapshot.calibrations, control_error: snapshot.control_error }
    }
}

impl Feed {
    /// `source` is made anew each time somebody starts looking, and let go of
    /// with the last one who does.
    pub fn new(tick: Duration, source: impl Fn() -> Box<dyn Source> + Send + Sync + 'static) -> Self {
        let shared = Shared { latest: watch::Sender::new(None), seq: AtomicU64::new(0), sampler: Mutex::default() };
        Self { shared: Arc::new(shared), source: Arc::new(source), tick }
    }

    /// The latest measurement, once it is another one than `after`.
    pub async fn next(&self, after: Option<u64>) -> Result<Arc<Telemetry>, HardwareError> {
        // Listening first: the sampler only ends while nobody does.
        let mut latest = self.shared.latest.subscribe();
        self.start();
        let unseen = latest.wait_for(|now| now.as_ref().is_some_and(|now| Some(now.seq) != after));
        match tokio::time::timeout(PATIENCE, unseen).await {
            Ok(Ok(now)) => now.clone().ok_or(HardwareError::Timeout),
            _ => Err(HardwareError::Timeout),
        }
    }

    /// Shows what the service just answered to a command, instead of leaving
    /// the page with the second before. Only while somebody looks.
    pub fn show(&self, snapshot: Snapshot) {
        self.shared.latest.send_if_modified(|latest| {
            let Some(before) = latest.as_ref() else { return false };
            let measured = Measured { volumes: before.volumes.clone(), readings: snapshot.readings.clone(), service: Some(snapshot.into()) };
            *latest = Some(self.shared.numbered(measured));
            true
        });
    }

    fn start(&self) {
        let mut sampler = self.shared.sampler();
        if sampler.as_ref().is_some_and(|running| !running.is_finished()) {
            return;
        }
        let (shared, source, tick) = (Arc::clone(&self.shared), Arc::clone(&self.source), self.tick);
        match thread::Builder::new().name("hw-telemetry".into()).spawn(move || run(&shared, source().as_mut(), tick)) {
            Ok(thread) => *sampler = Some(thread),
            Err(err) => tracing::warn!(error = %err, "could not start measuring"),
        }
    }
}

fn run(shared: &Shared, source: &mut dyn Source, tick: Duration) {
    let mut unheard = 0;
    loop {
        let started = Instant::now();
        let now = shared.numbered(source.measure());
        shared.latest.send_replace(Some(now));
        thread::sleep(tick.saturating_sub(started.elapsed()));
        unheard = if shared.latest.receiver_count() == 0 { unheard + 1 } else { 0 };
        if unheard >= IDLE_TICKS {
            let mut sampler = shared.sampler();
            if shared.latest.receiver_count() == 0 {
                // Under the lock: whoever asks now starts a new one.
                *sampler = None;
                shared.latest.send_replace(None);
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAST: Duration = Duration::from_millis(10);

    /// Counts how often it is made, asked and let go of.
    #[derive(Default)]
    struct Counts {
        made: AtomicU64,
        read: AtomicU64,
        gone: AtomicU64,
    }

    struct Counting(Arc<Counts>);

    impl Source for Counting {
        fn measure(&mut self) -> Measured {
            let read = self.0.read.fetch_add(1, Ordering::SeqCst) + 1;
            let mut measured = Measured::default();
            measured.readings.memory.used_bytes = read;
            measured
        }
    }

    impl Drop for Counting {
        fn drop(&mut self) {
            self.0.gone.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn counting(tick: Duration) -> (Feed, Arc<Counts>) {
        let counts = Arc::new(Counts::default());
        let seen = Arc::clone(&counts);
        (Feed::new(tick, move || {
            seen.made.fetch_add(1, Ordering::SeqCst);
            Box::new(Counting(Arc::clone(&seen)))
        }), counts)
    }

    async fn until(what: impl Fn() -> bool) -> bool {
        for _ in 0..200 {
            if what() {
                return true;
            }
            tokio::time::sleep(FAST).await;
        }
        false
    }

    #[tokio::test]
    async fn nothing_is_measured_until_somebody_asks_and_each_answer_is_a_new_one() -> Result<(), HardwareError> {
        let (feed, counts) = counting(FAST);
        tokio::time::sleep(FAST * 3).await;
        assert_eq!(counts.made.load(Ordering::SeqCst), 0);
        let first = feed.next(None).await?;
        let second = feed.next(Some(first.seq)).await?;
        assert!(second.seq > first.seq && second.readings.memory.used_bytes > first.readings.memory.used_bytes);
        assert_eq!(counts.made.load(Ordering::SeqCst), 1, "one sampler for everybody");
        Ok(())
    }

    #[tokio::test]
    async fn it_ends_with_the_last_listener_and_starts_again_with_the_next() -> Result<(), HardwareError> {
        let (feed, counts) = counting(FAST);
        let last = feed.next(None).await?;
        assert!(until(|| counts.gone.load(Ordering::SeqCst) == 1).await, "the source is let go of");
        let read = counts.read.load(Ordering::SeqCst);
        tokio::time::sleep(FAST * 5).await;
        assert_eq!(counts.read.load(Ordering::SeqCst), read, "and nothing is measured any more");
        // Not the minutes-old one from before.
        let fresh = feed.next(None).await?;
        assert!(fresh.seq > last.seq && counts.made.load(Ordering::SeqCst) == 2);
        Ok(())
    }

    #[tokio::test]
    async fn two_pages_share_one_measurement() -> Result<(), HardwareError> {
        let (feed, counts) = counting(FAST * 5);
        let (a, b) = tokio::join!(feed.next(None), feed.next(None));
        assert_eq!(a?.seq, b?.seq);
        assert_eq!(counts.made.load(Ordering::SeqCst), 1);
        Ok(())
    }

    #[tokio::test]
    async fn the_services_answer_is_shown_at_once_but_only_to_somebody() -> Result<(), HardwareError> {
        let (feed, _) = counting(Duration::from_secs(1));
        let boosted = || {
            let mut snapshot = Snapshot { profile: "silent".into(), ..Snapshot::default() };
            snapshot.engine.boost_secs_left = 60;
            snapshot
        };
        feed.show(boosted());
        assert!(feed.shared.latest.borrow().is_none());
        let first = feed.next(None).await?;
        feed.show(boosted());
        let second = feed.next(Some(first.seq)).await?;
        assert_eq!(second.service.as_ref().map(|s| (s.profile.as_str(), s.engine.boost_secs_left)), Some(("silent", 60)));
        Ok(())
    }
}
