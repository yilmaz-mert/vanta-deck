//! ClawdStage as a child process ("managed" mode, `docs/managed-api.md` of its
//! repository).
//!
//! Its standard input is what keeps it alive: closed by us, or by Windows when
//! we are gone, it takes its hooks out of Claude Code's settings and ends. So
//! it is never killed and in no job object, and nobody but [`Input`] holds
//! that end. (`Child::wait` would close it: it is taken out of the child at once.)
//!
//! What it writes is read to the end, or a full pipe would stop it. The first
//! line on stdout is the greeting with the API's token; it and the log on
//! stderr are never logged.

use std::io::{self, BufRead, BufReader, Read};
use std::os::windows::process::CommandExt;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::Duration;

use serde::Deserialize;
use tokio::sync::{oneshot, watch};

use crate::core::elevate::CREATE_NO_WINDOW;
use crate::core::error::AppResult;

/// The longest line looked at; the greeting has about 150 bytes.
const MAX_LINE: u64 = 4096;
/// The last words may still be on their way when the process has ended. Not
/// waited for longer: a program it started can hold the pipe open.
const LAST_WORDS: Duration = Duration::from_millis(500);

/// The one line on stdout. No `Debug`: it carries the token.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Greeting {
    pub api_port: u16,
    pub api_token: String,
    pub version: String,
}

/// How the process ended.
#[derive(Clone, PartialEq, Eq)]
pub struct Ended {
    pub code: Option<i32>,
    /// The last line of its log.
    pub said: Option<String>,
}

/// Our end of its standard input. Closing it asks ClawdStage to end; closing
/// it twice is fine.
#[derive(Clone, Default)]
pub struct Input(Arc<Mutex<Option<ChildStdin>>>);

impl Input {
    pub fn close(&self) {
        drop(self.0.lock().unwrap_or_else(PoisonError::into_inner).take());
    }
}

pub struct Started {
    pub input: Input,
    pub ended: Ending,
    /// The greeting, or an error once there can be none any more.
    pub greeting: oneshot::Receiver<Greeting>,
}

#[derive(Clone)]
pub struct Ending(watch::Receiver<Option<Ended>>);

impl Ending {
    pub async fn wait(&mut self) -> Ended {
        match self.0.wait_for(Option::is_some).await {
            Ok(ended) => ended.clone(),
            Err(_) => None,
        }
        .unwrap_or(Ended { code: None, said: None })
    }

    /// `None` when it still runs after `limit`.
    pub async fn within(&mut self, limit: Duration) -> Option<Ended> {
        tokio::time::timeout(limit, self.wait()).await.ok()
    }
}

/// Starts `command` without a window. Blocking (Windows looks at the file).
pub fn start(mut command: Command) -> AppResult<Started> {
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).creation_flags(CREATE_NO_WINDOW).spawn()?;
    // From here on a failure drops this, and with it the child ends by itself.
    let input = Input(Arc::new(Mutex::new(child.stdin.take())));
    let (tell, greeting) = oneshot::channel();
    if let Some(stdout) = child.stdout.take() {
        thread("clawdstage-out", move || {
            let mut stdout = BufReader::new(stdout);
            if let Some(hello) = line(&mut stdout).and_then(|line| serde_json::from_slice::<Greeting>(&line).ok()) {
                let _ = tell.send(hello);
            } else {
                drop(tell);
            }
            let _ = io::copy(&mut stdout, &mut io::sink());
        })?;
    }
    let last = Arc::new(Mutex::new(None));
    let (all_read, read) = mpsc::channel::<()>();
    if let Some(stderr) = child.stderr.take() {
        let last = Arc::clone(&last);
        thread("clawdstage-log", move || {
            let mut stderr = BufReader::new(stderr);
            while let Some(line) = line(&mut stderr) {
                let text = String::from_utf8_lossy(&line).trim().to_owned();
                if !text.is_empty() {
                    *last.lock().unwrap_or_else(PoisonError::into_inner) = Some(text);
                }
            }
            drop(all_read);
        })?;
    }
    let (done, ended) = watch::channel(None);
    thread("clawdstage-end", move || {
        let code = child.wait().ok().and_then(|status| status.code());
        // Answers at once when the reader is done: its end of the channel is gone.
        let _ = read.recv_timeout(LAST_WORDS);
        let said = last.lock().unwrap_or_else(PoisonError::into_inner).take();
        done.send_replace(Some(Ended { code, said }));
    })?;
    Ok(Started { input, ended: Ending(ended), greeting })
}

/// A thread, not a task: these reads last as long as ClawdStage does.
fn thread(name: &str, work: impl FnOnce() + Send + 'static) -> io::Result<()> {
    std::thread::Builder::new().name(name.to_owned()).spawn(work).map(drop)
}

/// The next line, cut at [`MAX_LINE`] bytes; `None` at the end.
fn line(from: &mut impl BufRead) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    match from.by_ref().take(MAX_LINE).read_until(b'\n', &mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line),
    }
}

/// `2026-12-25T10:00:00.1Z ERROR port 47650 is taken` → what comes after the
/// level: that is for people.
pub fn words(line: &str) -> &str {
    line.split_once(" ERROR ").map_or(line, |(_, text)| text).trim()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::test_support::shell;

    /// `cmd /C script`, a stand-in for the program: `set /p x=` waits for the
    /// end of the input, as ClawdStage does.
    fn script(script: &str) -> Command {
        let mut command = Command::new(shell());
        command.raw_arg("/D /C").raw_arg(format!("\"{script}\""));
        command
    }

    const HELLO: &str = r#"{"apiPort":5123,"apiToken":"abc","hookPort":47650,"version":"0.0.3","new":1}"#;
    const SOON: Duration = Duration::from_secs(10);

    #[tokio::test]
    async fn it_says_hello_and_lives_until_its_input_closes() -> AppResult<()> {
        let mut started = start(script(&format!("echo {HELLO}& set /p x=& exit 0")))?;
        let hello = started.greeting.await.map_err(|_| crate::core::error::AppError::Cancelled)?;
        assert_eq!((hello.api_port, hello.api_token.as_str(), hello.version.as_str()), (5123, "abc", "0.0.3"));
        assert!(started.ended.within(Duration::from_millis(300)).await.is_none(), "waiting for the end must not end it");
        started.input.close();
        started.input.close();
        assert_eq!(started.ended.within(SOON).await.and_then(|e| e.code), Some(0));
        Ok(())
    }

    #[tokio::test]
    async fn a_failed_start_gives_no_greeting_and_its_last_words() -> AppResult<()> {
        let mut started = start(script("echo first>&2& echo 2026-12-25T10:00:00Z ERROR port 47650 is taken>&2& exit 1"))?;
        assert!(started.greeting.await.is_err());
        let ended = started.ended.wait().await;
        assert_eq!(ended.code, Some(1));
        assert_eq!(ended.said.as_deref().map(words), Some("port 47650 is taken"));
        Ok(())
    }

    #[tokio::test]
    async fn a_first_line_that_is_no_greeting_is_none() -> AppResult<()> {
        for other in ["hello", "{}", r#"{"apiPort":99999,"apiToken":"a","version":"1"}"#] {
            let mut started = start(script(&format!("echo {other}& set /p x=")))?;
            assert!(started.greeting.await.is_err(), "{other}");
            started.input.close();
            assert!(started.ended.within(SOON).await.is_some());
        }
        Ok(())
    }

    /// A full pipe would stop it: more is written than one holds.
    #[tokio::test]
    async fn a_long_log_does_not_stop_it() -> AppResult<()> {
        let mut started = start(script("for /l %i in (1,1,3000) do @echo %i 0123456789012345678901234567890123456789>&2"))?;
        assert_eq!(started.ended.within(Duration::from_secs(60)).await.and_then(|e| e.said).as_deref(), Some("3000 0123456789012345678901234567890123456789"));
        Ok(())
    }

    #[test]
    fn a_log_line_is_shown_without_its_time_and_level() {
        assert_eq!(words("2026-12-25T10:00:00.1Z ERROR a b"), "a b");
        assert_eq!(words("something else"), "something else");
    }
}
