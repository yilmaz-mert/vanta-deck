//! One thread per client and pipe end; each request goes to the runtime's loop
//! and waits for its answer. The threads end with the process: there is
//! nothing in them to save.

#![forbid(unsafe_code)]

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::sync::mpsc::{Sender, sync_channel};
use std::thread;
use std::time::Duration;

use vanta_hw_service::error::{HwError, HwResult};
use vanta_hw_service::protocol::{MAX_REQUEST_BYTES, Request, Response, pipe_sddl, to_line};
use vanta_hw_service::runtime::Message;

use super::ffi;
use crate::pawnio::ffi::Security;

/// Vanta Deck needs one; a second for its restart, the rest for a developer.
const CLIENTS: u32 = 4;
/// A tick may be writing to a slow chip.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);
/// After a failed pipe call, so that it does not become a busy loop.
const PAUSE: Duration = Duration::from_millis(500);

/// Returns once the pipe exists. `user`: the SID that may use it besides
/// administrators.
pub fn listen(name: &str, user: Option<&str>, inbox: &Sender<Message>) -> HwResult<()> {
    open(name, user, CLIENTS, inbox)
}

fn open(name: &str, user: Option<&str>, clients: u32, inbox: &Sender<Message>) -> HwResult<()> {
    let sddl = pipe_sddl(user)?;
    let failed = |err: io::Error| HwError::Pipe(err.to_string());
    let security = Security::new(&sddl).map_err(failed)?;
    let ends = (0..clients).map(|i| ffi::create(name, &security, clients, i == 0)).collect::<io::Result<Vec<File>>>().map_err(failed)?;
    for end in ends {
        let inbox = inbox.clone();
        thread::Builder::new().name("pipe".into()).spawn(move || serve(&end, &inbox)).map_err(failed)?;
    }
    Ok(())
}

fn serve(end: &File, inbox: &Sender<Message>) {
    loop {
        if ffi::connect(end).is_err() {
            thread::sleep(PAUSE);
        } else {
            // A client that goes away in the middle is nothing to report.
            let _ = converse(end, inbox);
        }
        ffi::disconnect(end);
    }
}

fn converse(end: &File, inbox: &Sender<Message>) -> io::Result<()> {
    let mut reader = BufReader::new(end);
    let mut line = Vec::new();
    loop {
        line.clear();
        // One more than allowed, to notice it.
        let limit = MAX_REQUEST_BYTES as u64 + 1;
        reader.by_ref().take(limit).read_until(b'\n', &mut line)?;
        if line.is_empty() {
            return Ok(());
        }
        let whole = line.ends_with(b"\n");
        let response = if whole { ask(&line, inbox) } else { Err(HwError::BadRequest("satır sonu yok".into())) };
        let response = response.unwrap_or_else(|err| Response::Error { error: err.report() });
        let mut writer = end;
        writer.write_all(&to_line(&response).map_err(io::Error::other)?)?;
        writer.flush()?;
        // What follows in the pipe is the rest of that line.
        if !whole {
            return Ok(());
        }
    }
}

fn ask(line: &[u8], inbox: &Sender<Message>) -> HwResult<Response> {
    let request = Request::parse(line.trim_ascii_end())?;
    let stopping = || HwError::Pipe("servis kapanıyor".into());
    let (answer, answered) = sync_channel(1);
    inbox.send(Message::Ask(request, answer)).map_err(|_| stopping())?;
    answered.recv_timeout(ANSWER_TIMEOUT).map_err(|_| stopping())
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;
    use std::sync::mpsc::channel;

    use vanta_hw_service::protocol::{PIPE_CLIENT_ACCESS, Snapshot};

    use super::*;

    /// Under names of their own: the real service may be running.
    fn name(test: &str) -> String {
        format!(r"\\.\pipe\vanta-hw-test-{test}-{}", std::process::id())
    }

    /// The pipe is for administrators and one user: the one running this.
    fn own_sid() -> Option<String> {
        let output = std::process::Command::new("whoami").args(["/user", "/fo", "csv", "/nh"]).output().ok()?;
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        Some(text.rsplit(',').next()?.trim().trim_matches('"').to_owned())
    }

    /// One end: only administrators may add another, and tests are not one.
    fn listen(name: &str, inbox: &Sender<Message>) -> HwResult<()> {
        open(name, own_sid().as_deref(), 1, inbox)
    }

    fn answer_everything() -> Sender<Message> {
        let (inbox, messages) = channel();
        thread::spawn(move || {
            for message in messages {
                if let Message::Ask(request, answer) = message {
                    let status = Snapshot { profile: format!("{request:?}"), ..Snapshot::default() };
                    let _ = answer.send(Response::Status { status: Box::new(status) });
                }
            }
        });
        inbox
    }

    /// Like the app's client (`modules/hardware/client.rs`): a busy pipe is
    /// waited for. The one test end is busy until the server has let the
    /// previous client go, which on a slow machine takes a moment.
    fn client(name: &str) -> io::Result<File> {
        const ERROR_PIPE_BUSY: i32 = 231;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            match OpenOptions::new().access_mode(PIPE_CLIENT_ACCESS).open(name) {
                Err(err) if err.raw_os_error() == Some(ERROR_PIPE_BUSY) && std::time::Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(20));
                }
                result => return result,
            }
        }
    }

    fn say(client: &File, line: &[u8]) -> io::Result<Response> {
        let mut writer = client;
        writer.write_all(line)?;
        let mut answer = Vec::new();
        BufReader::new(client).read_until(b'\n', &mut answer)?;
        Response::parse(&answer).map_err(io::Error::other)
    }

    #[test]
    fn a_client_asks_again_and_again_over_one_connection() -> io::Result<()> {
        let name = name("ask");
        listen(&name, &answer_everything()).map_err(io::Error::other)?;
        let client = client(&name)?;
        for (line, expected) in [(&b"{\"cmd\":\"status\"}\n"[..], "Status"), (b"{\"cmd\":\"boost\",\"seconds\":60}\r\n", "Boost { seconds: 60 }")] {
            assert_eq!(say(&client, line)?.into_result().map(|s| s.profile), Ok(expected.into()));
        }
        let refused = say(&client, b"{\"cmd\":\"format\"}\n")?.into_result().map_err(|e| e.code);
        assert_eq!(refused.map(|_| ()), Err("hardware.badRequest".into()));
        assert!(say(&client, b"{\"cmd\":\"status\"}\n")?.into_result().is_ok(), "and goes on");
        Ok(())
    }

    #[test]
    fn an_endless_line_ends_the_conversation_but_not_the_service() -> io::Result<()> {
        let name = name("long");
        listen(&name, &answer_everything()).map_err(io::Error::other)?;
        {
            let client = client(&name)?;
            let answer = say(&client, &vec![b'x'; MAX_REQUEST_BYTES + 1])?.into_result().map_err(|e| e.code);
            assert_eq!(answer.map(|_| ()), Err("hardware.badRequest".into()));
        }
        assert!(say(&client(&name)?, b"{\"cmd\":\"status\"}\n")?.into_result().is_ok());
        Ok(())
    }

    #[test]
    fn nobody_can_open_the_same_pipe_first() {
        let name = name("first");
        let inbox = answer_everything();
        assert!(listen(&name, &inbox).is_ok());
        assert!(matches!(listen(&name, &inbox), Err(HwError::Pipe(_))));
    }
}
