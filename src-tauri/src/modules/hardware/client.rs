//! This side of the service's pipe: one connection per request, one line each
//! way. Blocking, but never for longer than [`PATIENCE`].

use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::sync::mpsc::sync_channel;
use std::thread;
use std::time::{Duration, Instant};

use vanta_hw_service::protocol::{MAX_RESPONSE_BYTES, PIPE_CLIENT_ACCESS, Request, Response, Snapshot, to_line};

use super::model::HardwareError;

/// The service answers within ten seconds or says that it cannot.
const PATIENCE: Duration = Duration::from_secs(12);
/// Every end of the pipe is in use. Short: each of them answers at once.
const ERROR_PIPE_BUSY: i32 = 231;
const BUSY_FOR: Duration = Duration::from_secs(1);
const BUSY_PAUSE: Duration = Duration::from_millis(20);
/// The service may see who is asking, not act as them.
const SECURITY_IDENTIFICATION: u32 = 0x0001_0000;

/// Ask only while Windows says that the service runs: the name alone proves
/// nothing.
pub fn ask(pipe: &'static str, request: &Request) -> Result<Snapshot, HardwareError> {
    let line = to_line(request)?;
    let (answer, answered) = sync_channel(1);
    // A file read cannot be given up; a thread that waits for one can.
    let asking = thread::Builder::new().name("hw-pipe".into()).spawn(move || drop(answer.send(converse(pipe, &line))));
    asking.map_err(|_| HardwareError::Unreachable)?;
    let response = answered.recv_timeout(PATIENCE).map_err(|_| HardwareError::Timeout)?.map_err(|err| {
        tracing::debug!(error = %err, "the hardware service's pipe did not answer");
        HardwareError::Unreachable
    })?;
    Ok(Response::parse(&response)?.into_result()?)
}

fn converse(pipe: &str, line: &[u8]) -> io::Result<Vec<u8>> {
    let connection = connect(pipe)?;
    (&connection).write_all(line)?;
    let mut answer = Vec::new();
    BufReader::new(&connection).take(MAX_RESPONSE_BYTES as u64 + 1).read_until(b'\n', &mut answer)?;
    if answer.ends_with(b"\n") { Ok(answer) } else { Err(io::ErrorKind::UnexpectedEof.into()) }
}

fn connect(pipe: &str) -> io::Result<File> {
    let deadline = Instant::now() + BUSY_FOR;
    loop {
        // Not `.read(true).write(true)`: that would ask for more than the pipe grants.
        match OpenOptions::new().access_mode(PIPE_CLIENT_ACCESS).security_qos_flags(SECURITY_IDENTIFICATION).open(pipe) {
            Err(err) if err.raw_os_error() == Some(ERROR_PIPE_BUSY) && Instant::now() < deadline => thread::sleep(BUSY_PAUSE),
            result => return result,
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::windows::named_pipe::ServerOptions;

    use super::*;
    use crate::core::error::{AppError, AppResult};

    /// A stand-in for the service, under a name of its own: the real one may
    /// be running. Answers one request with `answer`.
    async fn exchange(name: &'static str, request: Request, answer: &'static [u8]) -> AppResult<(String, Result<Snapshot, HardwareError>)> {
        let mut server = ServerOptions::new().first_pipe_instance(true).create(name)?;
        let asking = tokio::task::spawn_blocking(move || ask(name, &request));
        server.connect().await?;
        let mut line = String::new();
        BufReader::new(&mut server).read_line(&mut line).await?;
        server.write_all(answer).await?;
        server.flush().await?;
        let result = asking.await.map_err(|e| AppError::Remote(e.to_string()))?;
        Ok((line, result))
    }

    #[tokio::test]
    async fn one_line_goes_there_and_one_comes_back() -> AppResult<()> {
        let request = Request::SetProfile { profile: "gaming".into() };
        let (line, answer) = exchange(r"\\.\pipe\vanta-deck-test-ok", request, b"{\"status\":{\"profile\":\"gaming\"}}\n").await?;
        assert_eq!(line, "{\"cmd\":\"set_profile\",\"profile\":\"gaming\"}\n");
        assert_eq!(answer.map(|s| s.profile), Ok("gaming".into()));
        Ok(())
    }

    #[tokio::test]
    async fn the_services_own_reason_arrives_and_half_an_answer_is_none() -> AppResult<()> {
        let refused = b"{\"error\":{\"code\":\"hardware.tooHot\",\"message\":\"x\"}}\n";
        let (_, answer) = exchange(r"\\.\pipe\vanta-deck-test-error", Request::Calibrate { fans: vec!["a/1".into()] }, refused).await?;
        assert_eq!(answer.map_err(|e| e.code().code).err().as_deref(), Some("hardware.tooHot"));

        let name = r"\\.\pipe\vanta-deck-test-half";
        let mut server = ServerOptions::new().first_pipe_instance(true).create(name)?;
        let asking = tokio::task::spawn_blocking(move || ask(name, &Request::Status));
        server.connect().await?;
        server.write_all(b"{\"status\":").await?;
        drop(server);
        let answer = asking.await.map_err(|e| AppError::Remote(e.to_string()))?;
        assert_eq!(answer.map(|_| ()), Err(HardwareError::Unreachable));
        Ok(())
    }

    #[test]
    fn a_pipe_that_is_not_there_is_no_answer() {
        assert_eq!(ask(r"\\.\pipe\vanta-deck-test-nobody", &Request::Status).map(|_| ()), Err(HardwareError::Unreachable));
    }
}
