//! Runs the capture session and replaces it when a new config needs another
//! kernel filter.
//!
//! A thread that waits for a packet cannot be interrupted: `windivert` 0.6
//! offers no safe way to do so from another thread. A session is therefore
//! *retired*: at its next packet it closes itself, and until then it has
//! nothing in hand. When the process ends first, Windows closes the handle and
//! the driver re-injects what was queued (WinDivert ≥ 1.4), so nothing is lost
//! that way either.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::error::{DpiError, DpiResult};
use crate::pump::{self, PacketPort};
use crate::runtime::Runtime;

pub const TICK: Duration = Duration::from_secs(1);
/// `status.json` every second tick.
const TICKS_PER_STATUS: u32 = 2;
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);

pub trait OpenPort {
    type Port: PacketPort + Send + 'static;

    fn open(&self, filter: &str) -> DpiResult<Self::Port>;
}

struct Session {
    filter: String,
    retired: Arc<AtomicBool>,
    thread: JoinHandle<DpiResult<()>>,
}

impl Session {
    fn start(opener: &impl OpenPort, runtime: &Runtime) -> DpiResult<Self> {
        let filter = runtime.filter();
        let mut port = opener.open(&filter)?;
        let engine = runtime.engine();
        let retired = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&retired);
        let thread = thread::Builder::new()
            .name("capture".into())
            .spawn(move || pump::run(&mut port, &engine, &flag))
            .map_err(|err| DpiError::CaptureStopped(err.to_string()))?;
        Ok(Self { filter, retired, thread })
    }

    fn retire(&self) {
        self.retired.store(true, Ordering::Release);
    }

    /// Why a session that should be running is not.
    fn failure(self) -> DpiError {
        match self.thread.join() {
            Ok(Err(err)) => err,
            Ok(Ok(())) => DpiError::CaptureStopped("beklenmedik şekilde sonlandı".into()),
            Err(_) => DpiError::CaptureStopped("iç hata".into()),
        }
    }
}

/// Returns `Ok` after `stop` (a message, or its sender gone). An error means
/// packets are no longer captured: the caller must end the process, so that
/// the handle closes and traffic flows on its own again.
pub fn run<O: OpenPort>(
    runtime: &mut Runtime,
    opener: &O,
    stop: &Receiver<()>,
    tick: Duration,
    on_ready: impl FnOnce() -> DpiResult<()>,
) -> DpiResult<()> {
    let result = supervise(runtime, opener, stop, tick, on_ready);
    runtime.set_capture_error(result.as_ref().err());
    runtime.tick(Instant::now(), unix_now());
    runtime.write_status();
    result
}

fn supervise<O: OpenPort>(
    runtime: &mut Runtime,
    opener: &O,
    stop: &Receiver<()>,
    tick: Duration,
    on_ready: impl FnOnce() -> DpiResult<()>,
) -> DpiResult<()> {
    let mut session = Session::start(opener, runtime)?;
    runtime.write_status();
    on_ready()?;
    let mut ticks = 0u32;
    while let Err(RecvTimeoutError::Timeout) = stop.recv_timeout(tick) {
        if session.thread.is_finished() {
            return Err(session.failure());
        }
        let config_changed = runtime.tick(Instant::now(), unix_now());
        if runtime.filter() != session.filter {
            // Both run for a moment; the old one changes nothing any more.
            match Session::start(opener, runtime) {
                Ok(next) => {
                    session.retire();
                    session = next;
                    runtime.set_capture_error(None);
                }
                Err(err) => runtime.set_capture_error(Some(&err)),
            }
        } else {
            runtime.set_capture_error(None);
        }
        ticks = ticks.wrapping_add(1);
        // A new config is confirmed at once: Vanta Deck waits for it.
        if config_changed || ticks.is_multiple_of(TICKS_PER_STATUS) {
            runtime.write_status();
        }
    }
    session.retire();
    let deadline = Instant::now() + CLOSE_TIMEOUT;
    while !session.thread.is_finished() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

pub fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::mpsc::{Sender, channel};

    use super::*;
    use crate::packet::testing::{Tcp, TestResult, client_hello};
    use crate::pump::testing::{FakePort, Sent, Wire, fake_port};
    use crate::runtime::testing::TestDir;

    const WAIT: Duration = Duration::from_secs(5);
    const FAST: Duration = Duration::from_millis(5);

    /// Hands every opened session's other end to the test.
    struct FakeDriver(Sender<(String, Wire)>);

    impl OpenPort for FakeDriver {
        type Port = FakePort;

        fn open(&self, filter: &str) -> DpiResult<FakePort> {
            let (port, wire) = fake_port();
            self.0.send((filter.to_owned(), wire)).map_err(|err| DpiError::DriverOpen(err.to_string()))?;
            Ok(port)
        }
    }

    struct NoDriver;

    impl OpenPort for NoDriver {
        type Port = FakePort;

        fn open(&self, _: &str) -> DpiResult<FakePort> {
            Err(DpiError::DriverMissing("WinDivert.dll".into()))
        }
    }

    fn hello() -> Vec<u8> {
        Tcp::default().bytes(&client_hello("discord.com", 0))
    }

    #[test]
    fn a_new_filter_gets_a_new_session_and_the_old_one_steps_aside() -> TestResult {
        let dir = TestDir::new()?;
        let mut runtime = Runtime::open(&dir.config(), 1)?;
        let (opened, sessions) = channel();
        let (stop, stopped) = channel();
        let service = thread::spawn(move || run(&mut runtime, &FakeDriver(opened), &stopped, FAST, || Ok(())));

        let (first_filter, first) = sessions.recv_timeout(WAIT)?;
        first.arrive.send(hello())?;
        assert!(matches!(first.sent.recv_timeout(WAIT)?, Sent::Built(_)));

        fs::write(dir.config(), r#"{"quicDropMode":"all_443"}"#)?;
        let (second_filter, second) = sessions.recv_timeout(WAIT)?;
        assert_ne!(first_filter, second_filter);
        second.arrive.send(hello())?;
        assert!(matches!(second.sent.recv_timeout(WAIT)?, Sent::Built(_)));

        stop.send(())?;
        // Wakes the waiting session, as any packet does; it may be gone already.
        let _ = second.arrive.send(hello());
        service.join().map_err(|_| "the supervisor panicked")??;
        assert_eq!(dir.json("status.json")?["lastError"], serde_json::Value::Null);
        assert_eq!(dir.json("status.json")?["bypassedConnections"], 1);
        Ok(())
    }

    #[test]
    fn a_driver_that_does_not_open_is_an_error_the_ui_can_read() -> TestResult {
        let dir = TestDir::new()?;
        let mut runtime = Runtime::open(&dir.config(), 1)?;
        let (_stop, stopped) = channel();
        let mut ready = false;
        let result = run(&mut runtime, &NoDriver, &stopped, FAST, || {
            ready = true;
            Ok(())
        });
        assert!(matches!(result, Err(DpiError::DriverMissing(_))));
        assert!(!ready);
        assert_eq!(dir.json("status.json")?["lastError"]["code"], "dpi.driverMissing");
        Ok(())
    }

    #[test]
    fn a_session_that_dies_ends_the_service_with_an_error() -> TestResult {
        let dir = TestDir::new()?;
        let mut runtime = Runtime::open(&dir.config(), 1)?;
        let (opened, sessions) = channel();
        let (_stop, stopped) = channel();
        let service = thread::spawn(move || run(&mut runtime, &FakeDriver(opened), &stopped, FAST, || Ok(())));
        drop(sessions.recv_timeout(WAIT)?);
        let result = service.join().map_err(|_| "the supervisor panicked")?;
        assert!(matches!(result, Err(DpiError::CaptureStopped(_))));
        assert_eq!(dir.json("status.json")?["lastError"]["code"], "dpi.captureStopped");
        Ok(())
    }
}
