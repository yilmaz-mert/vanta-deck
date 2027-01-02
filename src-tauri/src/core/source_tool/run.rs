//! One command of the tool, from start to end. Blocking.
//!
//! It may be killed at any time: it writes every page as a whole and goes on
//! from there the next time (its contract). So it is, when it gives no sign of
//! life for a while, when the user switches it off and when the app ends.

use std::io::{self, BufRead, BufReader, Read};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStderr, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::Deserialize;

use crate::core::elevate::CREATE_NO_WINDOW;

/// It says something after every page it read; one may take half a minute.
pub const SILENCE: Duration = Duration::from_secs(120);
/// The longest answer has 10 MB.
const ANSWER_LIMIT: usize = 64 * 1024 * 1024;
const LINE_LIMIT: u64 = 64 * 1024;
/// It has closed both its outputs: its end is a matter of milliseconds.
const END_TRIES: u32 = 50;
const END_PAUSE: Duration = Duration::from_millis(100);

/// `{"progress":{"read":100,"total":8493,"found":90,"records":1200}}`.
/// fitgirl-sync, which was there first, calls the first and the third `posts`
/// and `games`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Progress {
    /// Pages read so far.
    #[serde(alias = "posts")]
    pub read: u64,
    /// All of them, if the source said so.
    pub total: Option<u64>,
    /// Entries found so far; not every tool counts them.
    #[serde(alias = "games")]
    pub found: Option<u64>,
    /// Records stored so far (media-sync: releases); not every tool counts them.
    pub records: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The `code` it gave ("blocked", "newer_database"…).
    Said(String),
    /// It did not start, broke off without a word or was silent for too long.
    Broken,
    /// By [`Running::stop`] or [`Running::close`].
    Stopped,
}

/// The process that runs now, for whoever has to end it.
#[derive(Default)]
pub struct Running(Mutex<Slot>);

#[derive(Default)]
struct Slot {
    child: Option<Child>,
    stopped: bool,
    closed: bool,
}

impl Running {
    fn slot(&self) -> MutexGuard<'_, Slot> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends the command that runs now.
    pub fn stop(&self) {
        let mut slot = self.slot();
        slot.stopped = true;
        if let Some(child) = &mut slot.child
            && let Err(err) = child.kill()
        {
            tracing::warn!(error = %err, "a catalog's tool could not be stopped");
        }
    }

    /// Ends it, and none starts any more: the app ends.
    pub fn close(&self) {
        self.slot().closed = true;
        self.stop();
    }

    fn start(&self, command: &mut Command) -> Result<(Option<ChildStdout>, Option<ChildStderr>), Failure> {
        let mut slot = self.slot();
        if slot.closed {
            return Err(Failure::Stopped);
        }
        slot.stopped = false;
        let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).creation_flags(CREATE_NO_WINDOW).spawn().map_err(|err| {
            tracing::warn!(error = %err, "a catalog's tool did not start");
            Failure::Broken
        })?;
        let outputs = (child.stdout.take(), child.stderr.take());
        slot.child = Some(child);
        Ok(outputs)
    }

    /// Whether it was stopped, and its exit code.
    fn end(&self, kill: bool) -> (bool, Option<i32>) {
        let (stopped, child) = {
            let mut slot = self.slot();
            (slot.stopped, slot.child.take())
        };
        let Some(mut child) = child else { return (stopped, None) };
        for _ in 0..if kill { 0 } else { END_TRIES } {
            if let Ok(Some(status)) = child.try_wait() {
                return (stopped, status.code());
            }
            std::thread::sleep(END_PAUSE);
        }
        let _ = child.kill();
        let _ = child.wait();
        (stopped, None)
    }
}

enum Word {
    /// A sign of life.
    Heard,
    Progress(Progress),
    Answer(Vec<u8>),
    /// All it had to say, and the code of its error.
    Over(Option<String>),
}

/// Its answer (stdout) when it went well.
pub fn run(mut command: Command, running: &Running, silence: Duration, progress: &mut dyn FnMut(Progress)) -> Result<Vec<u8>, Failure> {
    let (stdout, stderr) = running.start(&mut command)?;
    let (tell, words) = mpsc::channel();
    let telling = tell.clone();
    let reading = thread("catalog-tool-out", move || {
        let answer = stdout.and_then(|stdout| read_answer(stdout, &tell).ok()).unwrap_or_default();
        let _ = tell.send(Word::Answer(answer));
    })
    .and_then(|()| {
        thread("catalog-tool-log", move || {
            let code = stderr.and_then(|stderr| read_log(stderr, &telling).ok()).flatten();
            let _ = telling.send(Word::Over(code));
        })
    });
    let (mut answer, mut code) = (None, None);
    let mut silent = reading.is_err();
    while !silent && (answer.is_none() || code.is_none()) {
        match words.recv_timeout(silence) {
            Ok(Word::Heard) => {}
            Ok(Word::Progress(at)) => progress(at),
            Ok(Word::Answer(bytes)) => answer = Some(bytes),
            Ok(Word::Over(said)) => code = Some(said),
            Err(_) => silent = true,
        }
    }
    let (stopped, exit) = running.end(silent);
    if stopped {
        return Err(Failure::Stopped);
    }
    if exit == Some(0) {
        return answer.filter(|bytes| !bytes.is_empty()).ok_or(Failure::Broken);
    }
    tracing::info!(silent, exit, code = code.clone().flatten(), "a catalog's tool did not finish");
    Err(code.flatten().map_or(Failure::Broken, Failure::Said))
}

fn thread(name: &str, work: impl FnOnce() + Send + 'static) -> io::Result<()> {
    std::thread::Builder::new().name(name.to_owned()).spawn(work).map(drop)
}

/// Empty when there is more than [`ANSWER_LIMIT`].
fn read_answer(mut stdout: ChildStdout, tell: &Sender<Word>) -> io::Result<Vec<u8>> {
    let (mut answer, mut part) = (Vec::new(), vec![0_u8; 64 * 1024]);
    let mut fits = true;
    loop {
        let read = stdout.read(&mut part)?;
        if read == 0 {
            return Ok(answer);
        }
        // Read on even so: a full pipe would stop it.
        fits &= answer.len() + read <= ANSWER_LIMIT;
        if fits {
            answer.extend_from_slice(part.get(..read).unwrap_or_default());
        } else {
            answer = Vec::new();
        }
        let _ = tell.send(Word::Heard);
    }
}

#[derive(Default, Deserialize)]
struct Line {
    progress: Option<Progress>,
    error: Option<Error>,
}

#[derive(Deserialize)]
struct Error {
    code: String,
}

/// The code of the error in its last line, if it is one.
fn read_log(stderr: ChildStderr, tell: &Sender<Word>) -> io::Result<Option<String>> {
    let mut stderr = BufReader::new(stderr);
    let mut code = None;
    loop {
        let mut line = Vec::new();
        if stderr.by_ref().take(LINE_LIMIT).read_until(b'\n', &mut line)? == 0 {
            return Ok(code);
        }
        // Most lines are for people.
        let said: Line = serde_json::from_slice(&line).unwrap_or_default();
        code = said.error.map(|error| error.code);
        let _ = tell.send(said.progress.map_or(Word::Heard, Word::Progress));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Instant;

    use super::*;
    use crate::core::error::AppResult;
    use crate::core::test_support::{scratch, shell};

    type Said = (Result<Vec<u8>, Failure>, Vec<Progress>);

    /// A batch file in the place of the tool.
    fn says(name: &str, script: &str, silence: Duration, running: &Running) -> AppResult<Said> {
        let dir = scratch(name)?;
        let file = dir.join("tool.cmd");
        std::fs::write(&file, format!("@echo off\r\n{}", script.replace('\n', "\r\n")))?;
        let mut command = Command::new(shell());
        command.arg("/c").arg(&file);
        let mut seen = Vec::new();
        let done = run(command, running, silence, &mut |at| seen.push(at));
        std::fs::remove_dir_all(dir)?;
        Ok((done, seen))
    }

    const LONG: Duration = Duration::from_secs(20);

    #[test]
    fn the_answer_comes_from_stdout_and_the_progress_from_stderr() -> AppResult<()> {
        let script = r#"echo reading page 1 1>&2
echo {"progress":{"posts":100,"total":8493}} 1>&2
echo {"progress":{"read":200,"total":null,"found":180,"records":2400}} 1>&2
echo {"schema_version":1}"#;
        let (done, seen) = says("tool-answer", script, LONG, &Running::default())?;
        assert_eq!(done.map(|answer| String::from_utf8_lossy(&answer).trim().to_owned()), Ok(r#"{"schema_version":1}"#.to_owned()));
        assert_eq!(seen, [Progress { read: 100, total: Some(8493), found: None, records: None }, Progress { read: 200, total: None, found: Some(180), records: Some(2400) }]);
        Ok(())
    }

    #[test]
    fn a_failure_has_the_code_of_the_last_line() -> AppResult<()> {
        let script = "echo {\"progress\":{\"posts\":1,\"total\":2}} 1>&2\necho {\"error\":{\"code\":\"blocked\",\"message\":\"x\"}} 1>&2\nexit /b 1";
        assert_eq!(says("tool-code", script, LONG, &Running::default())?.0, Err(Failure::Said("blocked".into())));
        assert_eq!(says("tool-crash", "echo gone 1>&2\nexit /b 101", LONG, &Running::default())?.0, Err(Failure::Broken));
        assert_eq!(says("tool-mute", "exit /b 0", LONG, &Running::default())?.0, Err(Failure::Broken), "success needs an answer");
        let missing = run(Command::new("C:\\definitely\\not\\there.exe"), &Running::default(), LONG, &mut |_| {});
        assert_eq!(missing, Err(Failure::Broken));
        Ok(())
    }

    const HANG: &str = "echo {\"progress\":{\"posts\":1,\"total\":2}} 1>&2\n:again\ngoto again";

    #[test]
    fn one_that_says_nothing_more_is_ended() -> AppResult<()> {
        let begun = Instant::now();
        // Long enough for a busy computer to start it at all.
        let (done, seen) = says("tool-silent", HANG, Duration::from_secs(2), &Running::default())?;
        assert_eq!((done, seen.len()), (Err(Failure::Broken), 1));
        assert!(begun.elapsed() < LONG);
        Ok(())
    }

    #[test]
    fn it_is_stopped_from_outside_and_none_starts_after_the_end() -> AppResult<()> {
        let running = Arc::new(Running::default());
        let stopper = Arc::clone(&running);
        let stopping = std::thread::spawn(move || {
            while stopper.slot().child.is_none() {
                std::thread::sleep(Duration::from_millis(10));
            }
            stopper.stop();
        });
        assert_eq!(says("tool-stop", HANG, LONG, &running)?.0, Err(Failure::Stopped));
        assert!(stopping.join().is_ok());
        assert!(says("tool-again", "echo {}", LONG, &running)?.0.is_ok(), "stopped once is not for good");
        running.close();
        assert_eq!(says("tool-closed", "echo {}", LONG, &running)?.0, Err(Failure::Stopped));
        Ok(())
    }
}
