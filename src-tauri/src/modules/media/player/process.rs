//! Emaki as a child process: lines in, lines out. It is never killed and never
//! waited for at the end of the app: without us a film goes on, and Emaki keeps
//! its place (its contract). Dropping the [`Input`] closes its stdin, which is
//! how we say goodbye.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStderr, ChildStdout, Command, Stdio};
use std::sync::mpsc;
use std::time::Instant;

use super::contract::LINE_LIMIT;
use crate::core::elevate::CREATE_NO_WINDOW;

/// Lines for it. A thread writes them: a full pipe must not stop us.
pub type Input = mpsc::Sender<Vec<u8>>;
/// Gets every line it says, in order, on a thread of its own, and when it was
/// said; `None` once it has ended.
pub type Hear = Box<dyn Fn(Option<&[u8]>, Instant) + Send>;

/// `data`: where Emaki keeps mpv and the places it could not hand over. Blocking, but short.
pub fn start(program: &Path, data: &Path, hear: Hear) -> io::Result<Input> {
    std::fs::create_dir_all(data)?;
    let mut command = Command::new(program);
    // Not the program's own folder: a newer version could not replace it then.
    command.arg("managed").arg("--data").arg(data).current_dir(data);
    run(command, hear)
}

fn run(mut command: Command, hear: Hear) -> io::Result<Input> {
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).creation_flags(CREATE_NO_WINDOW).spawn()?;
    // Taken out at once: `Child::wait` would close it.
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let (input, lines) = mpsc::channel::<Vec<u8>>();
    thread("player-in", move || {
        let Some(mut stdin) = stdin else { return };
        for line in lines {
            if stdin.write_all(&line).and_then(|()| stdin.flush()).is_err() {
                return;
            }
        }
    })?;
    thread("player-log", move || log(stderr))?;
    // Read by one and heard by another: "so many seconds ago" counts from when
    // it was said, however long the line before it takes.
    let (said, lines) = mpsc::channel::<(Option<Vec<u8>>, Instant)>();
    thread("player-heard", move || lines.iter().for_each(|(line, at)| hear(line.as_deref(), at)))?;
    thread("player-out", move || listen(child, stdout, &said))?;
    Ok(input)
}

fn thread(name: &str, work: impl FnOnce() + Send + 'static) -> io::Result<()> {
    std::thread::Builder::new().name(name.to_owned()).spawn(work).map(drop)
}

fn listen(mut child: Child, stdout: Option<ChildStdout>, said: &mpsc::Sender<(Option<Vec<u8>>, Instant)>) {
    if let Some(stdout) = stdout {
        each_line(stdout, LINE_LIMIT, |line| drop(said.send((Some(line.to_vec()), Instant::now()))));
    }
    match child.wait() {
        Ok(status) => tracing::info!(code = status.code(), "the player has ended"),
        Err(err) => tracing::warn!(error = %err, "the end of the player could not be waited for"),
    }
    let _ = said.send((None, Instant::now()));
}

/// What it says for people. Neither a path nor a title is in it (its contract).
fn log(stderr: Option<ChildStderr>) {
    if let Some(stderr) = stderr {
        each_line(stderr, 4096, |line| {
            let line: String = String::from_utf8_lossy(line).chars().filter(|c| !c.is_control()).take(300).collect();
            tracing::debug!(line, "the player's log");
        });
    }
}

/// Reads to the end, or the pipe would fill up. A line over `limit` is left out.
fn each_line(from: impl Read, limit: u64, mut tell: impl FnMut(&[u8])) {
    let mut from = BufReader::new(from);
    let mut whole = true;
    let mut line = Vec::new();
    loop {
        line.clear();
        match from.by_ref().take(limit).read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let ends = line.last() == Some(&b'\n');
        if whole && (ends || (line.len() as u64) < limit) {
            tell(line.trim_ascii());
        }
        whole = ends;
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::core::error::AppResult;
    use crate::core::test_support::{scratch, shell};

    #[test]
    fn a_line_that_is_too_long_is_left_out_and_the_next_one_is_read() {
        let mut seen = Vec::new();
        each_line(&b"one\r\nfar too long for this\ntwo\nlast"[..], 8, |line| seen.push(String::from_utf8_lossy(line).into_owned()));
        assert_eq!(seen, ["one", "two", "last"]);
    }

    /// A batch file in the place of the player: it repeats what it is told.
    #[test]
    fn it_hears_what_we_say_and_ends_when_we_go() -> AppResult<()> {
        let dir = scratch("player-process")?;
        let file = dir.join("player.cmd");
        std::fs::write(&file, "@echo off\r\n:again\r\nset \"line=\"\r\nset /p line=\r\nif not defined line exit /b 0\r\necho got %line%\r\ngoto again\r\n")?;
        let (tell, heard) = mpsc::channel();
        let mut command = Command::new(shell());
        command.arg("/c").arg(&file);
        let input = run(command, Box::new(move |line, _| drop(tell.send(line.map(|line| String::from_utf8_lossy(line).into_owned())))))?;
        let next = || heard.recv_timeout(Duration::from_secs(20)).ok().flatten();
        assert!(input.send(b"one\r\n".to_vec()).is_ok());
        assert_eq!(next().as_deref(), Some("got one"));
        assert!(input.send(b"two\r\n".to_vec()).is_ok());
        assert_eq!(next().as_deref(), Some("got two"));
        drop(input);
        assert_eq!(next(), None, "its stdin was closed, and it has ended");
        Ok(std::fs::remove_dir_all(dir)?)
    }
}
