//! Moves packets between the driver and the engine. Nothing captured may get
//! lost here: a packet is sent on, replaced by packets that carry the same
//! data, or dropped because the engine said so.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Instant;

use crate::engine::{Engine, Verdict};
use crate::error::{DpiError, DpiResult};
use crate::packet::transform::PacketKind;

/// Larger than any IP packet WinDivert hands out (`WINDIVERT_MTU_MAX`).
const BUFFER_BYTES: usize = 65_575;
/// This many failed reads in a row mean the handle is gone.
const MAX_READ_ERRORS: u32 = 16;

pub struct Captured<A> {
    pub len: usize,
    pub outbound: bool,
    /// The driver's own description of the packet; needed to send it.
    pub address: A,
}

/// A capture handle: WinDivert in the service, a queue in the tests.
pub trait PacketPort {
    type Address;

    /// Waits for a packet. `None` once [`Self::stop_capturing`] was called and
    /// everything captured before it has been read.
    fn receive(&mut self, buffer: &mut [u8]) -> DpiResult<Option<Captured<Self::Address>>>;
    /// Sends a packet exactly as captured.
    fn send_captured(&mut self, bytes: &[u8], address: &Self::Address) -> DpiResult<()>;
    /// Sends a packet of ours; its checksums are final, even a wrong one.
    fn send_built(&mut self, bytes: &[u8], address: &Self::Address) -> DpiResult<()>;
    /// From now on matching packets go their normal way.
    fn stop_capturing(&mut self) -> DpiResult<()>;
}

/// Runs until `retired` is set and the next packet arrives. A retired pump
/// changes nothing any more: it passes on what is queued and returns.
pub fn run<P: PacketPort>(port: &mut P, engine: &Mutex<Engine>, retired: &AtomicBool) -> DpiResult<()> {
    let mut buffer = vec![0; BUFFER_BYTES];
    let mut stopping = false;
    let mut read_errors = 0;
    loop {
        let captured = match port.receive(&mut buffer) {
            Ok(Some(captured)) => captured,
            Ok(None) => return Ok(()),
            Err(_) if stopping => return Ok(()),
            Err(err) => {
                read_errors += 1;
                if read_errors >= MAX_READ_ERRORS {
                    return Err(err);
                }
                continue;
            }
        };
        read_errors = 0;
        let Some(bytes) = buffer.get(..captured.len) else {
            return Err(DpiError::CaptureStopped("geçersiz paket boyutu".into()));
        };
        if !stopping && retired.load(Ordering::Acquire) {
            stopping = true;
            if port.stop_capturing().is_err() {
                // Closing the handle hands the rest back to Windows.
                let _ = port.send_captured(bytes, &captured.address);
                return Ok(());
            }
        }
        let verdict = if stopping {
            Verdict::Pass
        } else {
            engine.lock().unwrap_or_else(PoisonError::into_inner).process(captured.outbound, bytes, Instant::now())
        };
        forward(port, bytes, &captured.address, verdict);
    }
}

/// A failed send (no route, interface gone) is not retried: to TCP and to the
/// application it is an ordinary lost packet.
fn forward<P: PacketPort>(port: &mut P, bytes: &[u8], address: &P::Address, verdict: Verdict) {
    let packets = match verdict {
        Verdict::Drop => return,
        Verdict::Pass => {
            let _ = port.send_captured(bytes, address);
            return;
        }
        Verdict::Replace(packets) => packets,
    };
    for packet in packets {
        if !packet.delay.is_zero() {
            thread::sleep(packet.delay);
        }
        if port.send_built(&packet.bytes, address).is_err() && packet.kind == PacketKind::Segment {
            // The whole original instead; TCP ignores what it already has.
            let _ = port.send_captured(bytes, address);
            return;
        }
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use std::sync::mpsc::{Receiver, Sender, channel};

    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Sent {
        Captured(Vec<u8>),
        Built(Vec<u8>),
    }

    /// The network side of a [`FakePort`].
    pub struct Wire {
        pub arrive: Sender<Vec<u8>>,
        pub sent: Receiver<Sent>,
    }

    pub struct FakePort {
        arriving: Receiver<Vec<u8>>,
        sent: Sender<Sent>,
        stopped: bool,
        pub refuse_built: bool,
    }

    pub fn fake_port() -> (FakePort, Wire) {
        let (arrive, arriving) = channel();
        let (sent, sent_out) = channel();
        (FakePort { arriving, sent, stopped: false, refuse_built: false }, Wire { arrive, sent: sent_out })
    }

    impl PacketPort for FakePort {
        type Address = ();

        fn receive(&mut self, buffer: &mut [u8]) -> DpiResult<Option<Captured<()>>> {
            let packet = if self.stopped { self.arriving.try_recv().ok() } else { self.arriving.recv().ok() };
            let Some(packet) = packet else {
                return if self.stopped { Ok(None) } else { Err(DpiError::CaptureStopped("closed".into())) };
            };
            buffer[..packet.len()].copy_from_slice(&packet);
            Ok(Some(Captured { len: packet.len(), outbound: true, address: () }))
        }

        fn send_captured(&mut self, bytes: &[u8], (): &()) -> DpiResult<()> {
            self.sent.send(Sent::Captured(bytes.to_vec())).map_err(|err| DpiError::CaptureStopped(err.to_string()))
        }

        fn send_built(&mut self, bytes: &[u8], (): &()) -> DpiResult<()> {
            if self.refuse_built {
                return Err(DpiError::CaptureStopped("refused".into()));
            }
            self.sent.send(Sent::Built(bytes.to_vec())).map_err(|err| DpiError::CaptureStopped(err.to_string()))
        }

        fn stop_capturing(&mut self) -> DpiResult<()> {
            self.stopped = true;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{Sent, fake_port};
    use super::*;
    use crate::config::Config;
    use crate::packet::testing::{Tcp, TestResult, client_hello};

    fn engine() -> DpiResult<Mutex<Engine>> {
        Ok(Mutex::new(Engine::new(Config::default().policy()?)))
    }

    fn hello(host: &str) -> Vec<u8> {
        Tcp::default().bytes(&client_hello(host, 0))
    }

    #[test]
    fn everything_captured_is_sent_on_and_a_dead_handle_ends_the_loop() -> TestResult {
        let (mut port, wire) = fake_port();
        let unreadable = vec![0xFF; 33];
        for packet in [unreadable.clone(), hello("example.org"), hello("discord.com")] {
            wire.arrive.send(packet)?;
        }
        drop(wire.arrive);
        assert!(run(&mut port, &engine()?, &AtomicBool::new(false)).is_err());
        let sent: Vec<Sent> = wire.sent.try_iter().collect();
        assert_eq!(sent[..2], [Sent::Captured(unreadable), Sent::Captured(hello("example.org"))]);
        assert_eq!(sent.len(), 5, "fake and two segments for discord.com");
        assert!(sent[2..].iter().all(|packet| matches!(packet, Sent::Built(_))));
        Ok(())
    }

    #[test]
    fn when_our_packets_cannot_be_sent_the_original_is() -> TestResult {
        let (mut port, wire) = fake_port();
        port.refuse_built = true;
        wire.arrive.send(hello("discord.com"))?;
        drop(wire.arrive);
        assert!(run(&mut port, &engine()?, &AtomicBool::new(false)).is_err());
        assert_eq!(wire.sent.try_iter().collect::<Vec<_>>(), [Sent::Captured(hello("discord.com"))]);
        Ok(())
    }

    #[test]
    fn a_retired_pump_passes_on_what_is_queued_unchanged_and_ends() -> TestResult {
        let (mut port, wire) = fake_port();
        wire.arrive.send(hello("discord.com"))?;
        wire.arrive.send(hello("discord.gg"))?;
        run(&mut port, &engine()?, &AtomicBool::new(true))?;
        let sent: Vec<Sent> = wire.sent.try_iter().collect();
        assert_eq!(sent, [Sent::Captured(hello("discord.com")), Sent::Captured(hello("discord.gg"))]);
        Ok(())
    }
}
