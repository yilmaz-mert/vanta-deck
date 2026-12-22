//! Pure rules of the Vanta install engine (`arc-unpack-vanta`, Step 4.6c).
//! Nothing here starts a process or touches a file.
//!
//! # Interface
//! - [`LineBuffer`] + [`parse_line`]: the engine's JSON Lines events file
//!   (`events_jsonl.rs` in the fork, format `v: 1`) read in pieces: a
//!   partial last line waits for the rest, a line over 64 KiB is dropped,
//!   junk and unknown `kind`s are skipped.
//! - [`EngineState::apply`]: the lines in `seq` order → what the dialog
//!   shows: stage, step, percent, speed over a 5 s window, time left, and
//!   the `done` report. A stage is measured by `outDone / outTotal` (`inDone`
//!   fills early because input is read ahead).
//! - [`overall_percent`]: the stages on one bar that never goes back.
//! - [`classify_engine`]: how a run ended, from `done` and the exit code.
//! - [`unpack_failure`]: the archive the engine could not decode, from its
//!   problem lines (the cause behind its exit code 2).
//! - [`quote_arg`] + [`engine_args`]: the `install …` command line (MSVCRT
//!   quoting; quotes and control characters are refused, never escaped).
//! - [`memory_plan`]: RAM limit and heavy jobs for this computer.
//! - [`allowed_components`]: the components a run may ask for, checked
//!   against the probe (an allow-list; base components always included).

use std::collections::{HashSet, VecDeque};
use std::path::Path;

use serde::Deserialize;

use super::model::{
    ComponentOption, EngineMessage, EngineReport, EngineStage, EngineStep, InstallPhase, MessageLevel, MemoryAdvice,
    ProbeReport, StepKind, UnpackFailure,
};
use crate::core::error::{AppError, AppResult};

/// The events file's line format (`v`).
pub const FORMAT: u32 = 1;
/// A line longer than this is not the engine's: it is dropped.
pub const MAX_LINE: usize = 64 * 1024;
/// Speed is measured over this much of the engine's own clock (`t`, ms).
const SPEED_WINDOW_MS: u64 = 5_000;
/// A speed needs at least this much time between its samples.
const MIN_SPEED_SPAN_MS: u64 = 1_000;
/// Warnings and errors kept for the report.
const MAX_MESSAGES: usize = 30;
const MAX_MESSAGE_CHARS: usize = 500;
const MAX_FILE_CHARS: usize = 260;
const MAX_PROBLEMS: usize = 50;

/// Engine exit codes (`arc-unpack-vanta.rs`).
pub const EXIT_OK: i32 = 0;
pub const EXIT_FORCED: i32 = 3;
pub const EXIT_CANCELLED: i32 = 4;
pub const EXIT_NOT_ELEVATED: i32 = 10;

const GIB: u64 = 1 << 30;

/// Collects whole lines from the bytes of a file read in pieces.
#[derive(Debug, Default)]
pub struct LineBuffer {
    partial: Vec<u8>,
    /// Inside a line that grew past [`MAX_LINE`]: skipped up to its end.
    discarding: bool,
}

impl LineBuffer {
    /// The lines `bytes` completes (without `\r\n`); the rest waits.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        let mut lines = Vec::new();
        let mut rest = bytes;
        while let Some(end) = rest.iter().position(|&b| b == b'\n') {
            let (head, tail) = rest.split_at(end);
            rest = tail.get(1..).unwrap_or_default();
            if std::mem::take(&mut self.discarding) || self.partial.len() + head.len() > MAX_LINE {
                self.partial.clear();
                continue;
            }
            self.partial.extend_from_slice(head);
            let line = String::from_utf8_lossy(&self.partial);
            lines.push(line.trim_end_matches('\r').to_owned());
            self.partial.clear();
        }
        if !self.discarding {
            if self.partial.len() + rest.len() > MAX_LINE {
                self.partial.clear();
                self.discarding = true;
            } else {
                self.partial.extend_from_slice(rest);
            }
        }
        lines
    }
}

/// One line of the events file.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub seq: u64,
    /// Milliseconds since the engine made the file.
    pub t: u64,
    pub body: Body,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Body {
    Hello {
        pid: u32,
        engine: String,
    },
    Progress(ProgressLine),
    Message {
        level: String,
        text: String,
    },
    Done(DoneLine),
    /// A kind this version does not know: skipped.
    #[serde(other)]
    Unknown,
}

/// A `progress` snapshot (the whole install, at most every 250 ms).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProgressLine {
    pub phase_id: String,
    pub step_index: u64,
    pub step_total: u64,
    pub step_kind: Option<String>,
    pub step_file: Option<String>,
    pub in_done: u64,
    pub in_total: u64,
    pub out_done: u64,
    pub out_total: u64,
    pub retries: u64,
}

/// The `done` line: always the engine's last.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DoneLine {
    pub ok: bool,
    pub cancelled: bool,
    pub forced: bool,
    pub exit_code: i32,
    pub files_ok: u64,
    pub files_md5: u64,
    pub files_unverified: u64,
    pub bytes: u64,
    pub retries: u64,
    pub problems: Vec<String>,
    pub problem_count: u64,
    pub error: Option<String>,
    pub secs: f64,
}

#[derive(Deserialize)]
struct RawLine {
    v: u32,
    seq: u64,
    t: u64,
    #[serde(flatten)]
    body: Body,
}

/// A line of the events file; `None` for junk or another format version.
pub fn parse_line(text: &str) -> Option<Line> {
    let raw: RawLine = serde_json::from_str(text.trim()).ok()?;
    (raw.v == FORMAT).then_some(Line { seq: raw.seq, t: raw.t, body: raw.body })
}

/// At most `max` characters of `text`.
fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

fn stage_of(phase_id: &str) -> Option<EngineStage> {
    Some(match phase_id {
        "scanning" => EngineStage::Scanning,
        "preparing" => EngineStage::Preparing,
        "verifying" => EngineStage::Verifying,
        "installing" => EngineStage::Installing,
        "checking" => EngineStage::Checking,
        // The last state stays on screen until the result replaces it.
        "done" | "cancelled" => return None,
        _ => EngineStage::Other,
    })
}

fn step_kind(kind: Option<&str>) -> StepKind {
    match kind {
        Some("extract") => StepKind::Extract,
        Some("run") => StepKind::Run,
        _ => StepKind::Other,
    }
}

/// Where a stage lies on the bar of the whole install: writing the game takes
/// nearly all the time, checking it at the end a little. The last percent is
/// left for the engine's `done`.
fn stage_span(stage: EngineStage) -> Option<(f32, f32)> {
    Some(match stage {
        EngineStage::Scanning => (0.0, 2.0),
        EngineStage::Preparing => (2.0, 4.0),
        EngineStage::Verifying => (4.0, 14.0),
        EngineStage::Installing => (14.0, 92.0),
        EngineStage::Checking => (92.0, 99.0),
        EngineStage::Other => return None,
    })
}

/// How far the whole install is, with `done` of `total` of `stage` behind it.
/// Never less than `before`: a stage that starts over (or an engine that
/// skips one) leaves the bar where it was. `None` until a stage can be
/// measured.
pub fn overall_percent(before: Option<f32>, stage: EngineStage, done: u64, total: u64) -> Option<f32> {
    let now = stage_span(stage).and_then(|(from, to)| {
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
        let measured = (total > 0).then(|| from + (to - from) * (done.min(total) as f64 / total as f64) as f32);
        // Reaching a later stage is progress even when it cannot be measured.
        measured.or(before.map(|_| from))
    });
    match (before, now) {
        (Some(before), Some(now)) => Some(before.max(now)),
        (before, now) => now.or(before),
    }
}

/// What the dialog shows of an engine run, built from its lines.
#[derive(Debug, Clone, Default)]
pub struct EngineState {
    last_seq: u64,
    /// The engine's process id and version, from `hello`.
    pub pid: Option<u32>,
    pub version: Option<String>,
    pub stage: Option<EngineStage>,
    pub step: Option<EngineStep>,
    /// Of the whole install ([`overall_percent`]).
    pub percent: Option<f32>,
    pub bytes_per_sec: Option<u64>,
    /// Of the stages that write and check the game; the ones before say
    /// nothing about how long the install takes.
    pub eta_secs: Option<u64>,
    /// Bytes written into the target so far.
    pub written: u64,
    pub retries: u64,
    pub done: Option<DoneLine>,
    messages: VecDeque<EngineMessage>,
    /// `(t, bytes done)` of the current stage, oldest first.
    window: VecDeque<(u64, u64)>,
}

impl EngineState {
    /// Takes in one line; `true` when what the dialog shows changed. Lines
    /// out of `seq` order (or repeated) and anything after `done` are skipped.
    pub fn apply(&mut self, line: Line) -> bool {
        if line.seq <= self.last_seq || self.done.is_some() {
            return false;
        }
        self.last_seq = line.seq;
        match line.body {
            Body::Hello { pid, engine } => {
                self.pid = Some(pid);
                self.version = Some(clip(&engine, 64));
                false
            }
            Body::Progress(progress) => {
                self.progress(line.t, &progress);
                true
            }
            Body::Message { level, text } => {
                let level = match level.as_str() {
                    "warn" => MessageLevel::Warn,
                    "error" => MessageLevel::Error,
                    _ => return false,
                };
                if self.messages.len() == MAX_MESSAGES {
                    self.messages.pop_front();
                }
                self.messages.push_back(EngineMessage { level, text: clip(&text, MAX_MESSAGE_CHARS) });
                false
            }
            Body::Done(done) => {
                self.retries = self.retries.max(done.retries);
                self.written = self.written.max(done.bytes);
                self.bytes_per_sec = None;
                self.eta_secs = None;
                if done.ok {
                    self.percent = Some(100.0);
                }
                self.done = Some(done);
                true
            }
            Body::Unknown => false,
        }
    }

    fn progress(&mut self, t: u64, line: &ProgressLine) {
        // The engine's closing phases carry zeroed totals: where the run
        // stopped stays on screen until the result replaces it.
        let Some(stage) = stage_of(&line.phase_id) else { return };
        if Some(stage) != self.stage {
            self.stage = Some(stage);
            self.window.clear();
        }
        self.step = (line.step_total > 0).then(|| EngineStep {
            index: u32::try_from(line.step_index).unwrap_or(u32::MAX),
            total: u32::try_from(line.step_total).unwrap_or(u32::MAX),
            kind: step_kind(line.step_kind.as_deref()),
            file: line.step_file.as_deref().map(|f| clip(f, MAX_FILE_CHARS)),
        });
        self.retries = self.retries.max(line.retries);
        if self.stage == Some(EngineStage::Installing) {
            let out = if line.out_total > 0 { line.out_done.min(line.out_total) } else { line.out_done };
            self.written = self.written.max(out);
        }
        // Decoded bytes measure the work; a stage without them (archive
        // checks) is measured by what it read.
        let (done, total) = if line.out_total > 0 {
            (line.out_done.min(line.out_total), line.out_total)
        } else {
            (line.in_done.min(line.in_total), line.in_total)
        };
        self.percent = overall_percent(self.percent, stage, done, total);
        if self.window.back().is_some_and(|&(last_t, last)| done < last || t < last_t) {
            self.window.clear();
        }
        self.window.push_back((t, done));
        while self.window.front().is_some_and(|&(first, _)| first + SPEED_WINDOW_MS < t) {
            self.window.pop_front();
        }
        self.bytes_per_sec = match (self.window.front(), self.window.back()) {
            (Some(&(t0, b0)), Some(&(t1, b1))) if t1.saturating_sub(t0) >= MIN_SPEED_SPAN_MS => {
                Some((b1 - b0).saturating_mul(1_000) / (t1 - t0))
            }
            _ => None,
        };
        let writes = matches!(stage, EngineStage::Installing | EngineStage::Checking);
        self.eta_secs = self.bytes_per_sec.filter(|&bps| writes && bps > 0 && total > 0).map(|bps| (total - done).div_ceil(bps));
    }

    /// The run's report, once its `done` line came.
    pub fn report(&self) -> Option<EngineReport> {
        let done = self.done.as_ref()?;
        Some(EngineReport {
            files_ok: done.files_ok,
            files_md5: done.files_md5,
            files_unverified: done.files_unverified,
            bytes: done.bytes,
            retries: self.retries,
            problems: done.problems.iter().take(MAX_PROBLEMS).map(|p| clip(p, MAX_MESSAGE_CHARS)).collect(),
            problem_count: done.problem_count.max(done.problems.len() as u64),
            unpack_failure: unpack_failure(&done.problems),
            error: done.error.as_deref().map(|e| clip(e, MAX_MESSAGE_CHARS)),
            secs: if done.secs.is_finite() { done.secs.max(0.0) } else { 0.0 },
            messages: self.messages.iter().cloned().collect(),
        })
    }
}

/// The first archive the engine could not decode. Its problem line reads
/// `fg-02.bin #1: decode fogg+srep:…: decoded stream ended early in …`; the
/// lines after it only count what is missing because of that.
fn unpack_failure(problems: &[String]) -> Option<UnpackFailure> {
    problems.iter().find_map(|line| {
        let (head, rest) = line.split_once(": decode ")?;
        let (archive, part) = head.rsplit_once(" #")?;
        let plain = !archive.is_empty() && !archive.contains(['\\', '/', ':']) && part.bytes().all(|b| b.is_ascii_digit());
        let codecs = rest.split(':').next().unwrap_or_default();
        // `fogg` packs FMOD sound banks.
        plain.then(|| UnpackFailure { archive: clip(archive, MAX_FILE_CHARS), audio: codecs.contains("fogg") || line.contains(".bank ") })
    })
}

/// How an engine run ended. `exit` is the engine's exit code when it could
/// be read; the `done` line's code stands in when it could not.
pub fn classify_engine(done: Option<&DoneLine>, exit: Option<i32>) -> InstallPhase {
    let code = exit.or(done.map(|d| d.exit_code));
    match (done, code) {
        (Some(d), _) if d.cancelled => InstallPhase::Cancelled,
        (_, Some(EXIT_CANCELLED | EXIT_FORCED)) => InstallPhase::Cancelled,
        // It was started without admin rights (UAC off for a standard user).
        (_, Some(EXIT_NOT_ELEVATED)) => InstallPhase::Failed,
        (Some(d), Some(EXIT_OK)) if d.ok => InstallPhase::Completed,
        // Exit 0 without its report: nothing proves the files are whole.
        (None, Some(EXIT_OK)) => InstallPhase::Uncertain,
        // 10 = not elevated; 1, 2 (problems), 5 (panic), 11, … and a lost process.
        _ => InstallPhase::Failed,
    }
}

/// One command-line argument the way the MSVC runtime reads it back: always
/// quoted, trailing backslashes doubled (only those touch the quote). A
/// quote or control character is refused: no escaping games.
pub fn quote_arg(arg: &str) -> AppResult<String> {
    if arg.contains('"') || arg.chars().any(char::is_control) {
        return Err(AppError::InvalidInput("Kurulum motoruna verilecek bir değer desteklenmeyen karakter içeriyor".into()));
    }
    let trailing = arg.len() - arg.trim_end_matches('\\').len();
    Ok(format!("\"{arg}{}\"", "\\".repeat(trailing)))
}

fn quote_path(path: &Path) -> AppResult<String> {
    let text = path.to_str().ok_or_else(|| AppError::InvalidInput("Yol desteklenmeyen karakter içeriyor".into()))?;
    quote_arg(text)
}

/// RAM limit and heavy (big-dictionary) jobs for an install.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MemoryPlan {
    /// `--memory-limit` in GiB; `None` = the engine's default.
    pub limit_gb: Option<u32>,
    /// `--heavy-jobs`; `None` = the engine's default (2).
    pub heavy_jobs: Option<u32>,
}

/// The plan for a computer with `total_bytes` of RAM (`0` = unknown: the
/// engine's defaults). Classes go by the rounded GiB a "16 GB" machine shows
/// (15.9 GiB): ≥ 32 → defaults; 16–31 → 2 heavy jobs; below 16 → a limit of
/// 60 % of RAM and 1 heavy job.
pub fn memory_plan(total_bytes: u64) -> MemoryPlan {
    let class = total_bytes.saturating_add(GIB / 2) / GIB;
    match class {
        0 if total_bytes == 0 => MemoryPlan::default(),
        32.. => MemoryPlan::default(),
        16..=31 => MemoryPlan { limit_gb: None, heavy_jobs: Some(2) },
        _ => {
            let limit = (total_bytes / 10 * 6 / GIB).max(1);
            MemoryPlan { limit_gb: Some(u32::try_from(limit).unwrap_or(u32::MAX)), heavy_jobs: Some(1) }
        }
    }
}

/// The plan for a limit the user picked (GB), checked against the RAM there is.
pub fn chosen_memory_plan(limit_gb: u32, total_bytes: u64) -> AppResult<MemoryPlan> {
    let ceiling = if total_bytes == 0 { 1024 } else { total_bytes.saturating_add(GIB / 2) / GIB };
    if limit_gb == 0 || u64::from(limit_gb) > ceiling.min(1024) {
        return Err(AppError::InvalidInput("Bellek sınırı bu bilgisayarın belleğine uymuyor".into()));
    }
    Ok(MemoryPlan { limit_gb: Some(limit_gb), heavy_jobs: Some(1) })
}

/// The advice shown before an install.
pub fn memory_advice(total_bytes: u64) -> MemoryAdvice {
    let plan = memory_plan(total_bytes);
    MemoryAdvice { total_bytes, auto_limit_gb: plan.limit_gb, auto_heavy_jobs: plan.heavy_jobs }
}

/// What an engine run is given (`--parent-pid` / `--parent-start-time` are
/// added by the elevation script, which reads Vanta's start time itself).
pub struct EngineArgs<'a> {
    pub repack: &'a Path,
    pub target: &'a Path,
    pub events_file: &'a Path,
    pub cancel_file: &'a Path,
    /// Checked by [`allowed_components`]; `None` = the repack's defaults.
    pub components: Option<&'a [String]>,
    pub memory: MemoryPlan,
}

/// The engine's `install` command line.
pub fn engine_args(args: &EngineArgs<'_>) -> AppResult<String> {
    let mut line = format!(
        "install {} {} --events-file {} --cancel-file {}",
        quote_path(args.repack)?,
        quote_path(args.target)?,
        quote_path(args.events_file)?,
        quote_path(args.cancel_file)?,
    );
    if let Some(components) = args.components {
        if components.is_empty() || components.iter().any(|c| c.is_empty() || c.contains(',')) {
            return Err(AppError::InvalidInput("Bileşen listesi geçersiz".into()));
        }
        line.push_str(" --components ");
        line.push_str(&quote_arg(&components.join(","))?);
    }
    if let Some(gb) = args.memory.limit_gb {
        line.push_str(&format!(" --memory-limit {gb}"));
    }
    if let Some(jobs) = args.memory.heavy_jobs {
        line.push_str(&format!(" --heavy-jobs {jobs}"));
    }
    Ok(line)
}

/// A component name the engine can be given safely.
fn plain_name(name: &str) -> bool {
    !name.is_empty() && !name.contains([',', '"']) && !name.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// The group an exclusive component belongs to (its parent in the tree).
fn group_of(name: &str) -> &str {
    name.rsplit_once('\\').map_or("", |(parent, _)| parent)
}

/// The components a run may ask for: each one the user picked must be one
/// the probe listed, downloaded, and at most one per exclusive group; the
/// base components are always added. Probe order, lower case.
pub fn allowed_components(probe: &ProbeReport, wanted: &[String]) -> AppResult<Vec<String>> {
    let known = |name: &str| -> Option<&ComponentOption> {
        probe.components.iter().find(|c| c.name.eq_ignore_ascii_case(name) && c.archive_present && plain_name(&c.name))
    };
    let mut picked: HashSet<String> = HashSet::new();
    for name in wanted {
        let name = name.trim();
        let option = known(name).ok_or_else(|| AppError::InvalidInput(format!("Bu repack'te seçilebilecek bir bileşen değil: {}", clip(name, 80))))?;
        picked.insert(option.name.to_ascii_lowercase());
    }
    let mut groups: HashSet<&str> = HashSet::new();
    for option in probe.components.iter().filter(|c| c.exclusive && picked.contains(&c.name.to_ascii_lowercase())) {
        if !groups.insert(group_of(&option.name)) {
            return Err(AppError::InvalidInput("Aynı gruptan yalnızca bir seçenek (ör. tek dil) seçilebilir".into()));
        }
    }
    Ok(probe
        .components
        .iter()
        .filter(|c| plain_name(&c.name) && c.archive_present)
        .filter(|c| c.base || picked.contains(&c.name.to_ascii_lowercase()))
        .map(|c| c.name.to_ascii_lowercase())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(seq: u64, t: u64, body: &str) -> String {
        format!(r#"{{"v":1,"seq":{seq},"t":{t},{body}}}"#)
    }

    fn progress(seq: u64, t: u64, phase: &str, out_done: u64, out_total: u64) -> Line {
        let text = line(
            seq,
            t,
            &format!(
                r#""kind":"progress","phase":"x","phaseId":"{phase}","stepIndex":3,"stepTotal":11,"stepKind":"extract","stepFile":"fg-02.bin","inDone":900,"inTotal":1000,"outDone":{out_done},"outTotal":{out_total},"jobs":2,"retries":0"#
            ),
        );
        parse_line(&text).unwrap_or(Line { seq: 0, t: 0, body: Body::Unknown })
    }

    #[test]
    fn partial_lines_wait_for_their_end() {
        let mut buffer = LineBuffer::default();
        assert!(buffer.push(br#"{"v":1,"seq":1"#).is_empty());
        assert_eq!(buffer.push(b",\"t\":0}\r\n{\"v\":1"), [r#"{"v":1,"seq":1,"t":0}"#]);
        assert_eq!(buffer.push(b"}\n\n"), [r#"{"v":1}"#, ""]);
        assert!(buffer.push(b"").is_empty());
    }

    #[test]
    fn an_overlong_line_is_dropped_whole() {
        let mut buffer = LineBuffer::default();
        let long = vec![b'x'; MAX_LINE + 10];
        assert!(buffer.push(&long).is_empty());
        // The rest of that line is still skipped, the next one comes through.
        assert_eq!(buffer.push(b"tail of the long line\nnext\n"), ["next"]);
        // A long line arriving whole is dropped too.
        let mut whole = vec![b'y'; MAX_LINE + 1];
        whole.extend_from_slice(b"\nok\n");
        assert_eq!(buffer.push(&whole), ["ok"]);
        // Exactly the limit is still a line.
        let mut fits = vec![b'z'; MAX_LINE];
        fits.push(b'\n');
        assert_eq!(buffer.push(&fits).first().map(String::len), Some(MAX_LINE));
    }

    #[test]
    fn junk_other_versions_and_unknown_kinds_are_skipped() {
        assert_eq!(parse_line("not json"), None);
        assert_eq!(parse_line(r#"{"v":2,"seq":1,"t":0,"kind":"hello","pid":1,"engine":"x"}"#), None, "another format");
        assert_eq!(parse_line(r#"{"seq":1,"t":0,"kind":"hello","pid":1,"engine":"x"}"#), None);
        let unknown = parse_line(&line(4, 5, r#""kind":"heartbeat","extra":[1,2]"#));
        assert_eq!(unknown.map(|l| l.body), Some(Body::Unknown));
        let hello = parse_line(&line(1, 0, r#""kind":"hello","pid":4242,"engine":"1.0.16+vanta.1""#));
        assert_eq!(hello.map(|l| l.body), Some(Body::Hello { pid: 4242, engine: "1.0.16+vanta.1".into() }));
        let mut state = EngineState::default();
        assert!(!state.apply(Line { seq: 1, t: 0, body: Body::Unknown }));
    }

    #[test]
    fn the_events_of_the_fork_are_read_as_written() {
        // Lines as `events_jsonl.rs` writes them (its own test shapes).
        let lines = [
            line(1, 0, r#""kind":"hello","pid":7,"engine":"1.0.16+vanta.1""#),
            line(2, 10, r#""kind":"progress","phase":"Installing game files","phaseId":"installing","stepIndex":3,"stepTotal":11,"stepKind":"extract","stepFile":"fg-02.bin","inDone":500,"inTotal":1000,"outDone":1000,"outTotal":4000,"jobs":1,"retries":1"#),
            line(3, 20, r#""kind":"message","level":"warn","text":"early extraction of C:\\r\\fg-02.bin failed (broken compressed data); extracting again""#),
            line(4, 30, r#""kind":"done","ok":true,"cancelled":false,"forced":false,"exitCode":0,"filesOk":2435,"filesUnverified":12,"filesMd5":2435,"bytes":9870000000,"retries":1,"problems":[],"problemCount":0,"secs":369.5"#),
        ];
        let mut state = EngineState::default();
        for text in &lines {
            let parsed = parse_line(text).ok_or_else(|| text.clone());
            assert!(parsed.is_ok(), "{text}");
            if let Ok(parsed) = parsed {
                state.apply(parsed);
            }
        }
        assert_eq!(state.pid, Some(7));
        assert_eq!(state.stage, Some(EngineStage::Installing));
        assert_eq!(state.step, Some(EngineStep { index: 3, total: 11, kind: StepKind::Extract, file: Some("fg-02.bin".into()) }));
        let report = state.report();
        assert_eq!(report.as_ref().map(|r| (r.files_ok, r.files_md5, r.retries)), Some((2435, 2435, 1)));
        assert_eq!(report.as_ref().map(|r| r.files_unverified), Some(12));
        assert_eq!(report.map(|r| r.messages.len()), Some(1));
        assert_eq!(state.percent, Some(100.0));
        assert_eq!(classify_engine(state.done.as_ref(), Some(0)), InstallPhase::Completed);
    }

    #[test]
    fn percent_follows_decoded_bytes_not_input_read_ahead() {
        let mut state = EngineState::default();
        // Input is 90 % read while a quarter is decoded: the quarter counts.
        state.apply(progress(1, 0, "installing", 1000, 4000));
        assert_eq!(state.percent, Some(33.5), "a quarter of the install stage (14–92)");
        assert_eq!(state.written, 1000);
        // Over the total is held at the stage's end.
        state.apply(progress(2, 100, "installing", 5000, 4000));
        assert_eq!(state.percent, Some(92.0));
        // A stage without decoded totals is measured by what it read.
        let mut archives = EngineState::default();
        archives.apply(progress(1, 0, "verifying", 0, 0));
        assert_eq!(archives.percent, Some(13.0), "900 of 1000 read (4–14)");
        // An earlier stage coming back does not pull the bar back.
        state.apply(progress(3, 200, "verifying", 0, 0));
        assert_eq!((state.stage, state.percent), (Some(EngineStage::Verifying), Some(92.0)));
        state.apply(progress(4, 300, "other", 0, 0));
        assert_eq!(state.stage, Some(EngineStage::Other));
        // The engine's closing line (zeroed totals) changes nothing shown.
        let before = (state.stage, state.percent, state.step.clone());
        let closing = parse_line(&line(9, 350, r#""kind":"progress","phase":"Cancelled","phaseId":"cancelled","stepIndex":1,"stepTotal":4,"inDone":0,"inTotal":0,"outDone":0,"outTotal":0"#));
        if let Some(closing) = closing {
            state.apply(closing);
        }
        assert_eq!((state.stage, state.percent, state.step.clone()), before);
        // Nothing to measure: the bar stays where it is.
        let empty = parse_line(&line(10, 400, r#""kind":"progress","phaseId":"scanning""#));
        if let Some(empty) = empty {
            state.apply(empty);
        }
        assert_eq!((state.stage, state.percent), (Some(EngineStage::Scanning), Some(92.0)));
        assert_eq!(state.written, 4000, "written bytes only grow");
    }

    #[test]
    fn the_whole_install_is_one_bar_that_never_goes_back() {
        let mut state = EngineState::default();
        if let Some(scanning) = parse_line(&line(1, 0, r#""kind":"progress","phaseId":"scanning""#)) {
            state.apply(scanning);
        }
        assert_eq!(state.percent, None, "nothing measured yet: the bar sweeps");
        // Every stage counts from 0 again, as the engine sends it.
        let stages = ["scanning", "preparing", "verifying", "installing", "other", "checking"];
        let steps = stages.iter().flat_map(|stage| [1, 500, 1000].map(|done| (*stage, done)));
        let mut seen: Vec<f32> = Vec::new();
        for (seq, (stage, done)) in (2..).zip(steps) {
            state.apply(progress(seq, seq * 100, stage, done, 1000));
            seen.extend(state.percent);
        }
        assert_eq!(seen.len(), 18);
        assert!(seen.windows(2).all(|w| w[0] <= w[1]), "{seen:?}");
        assert_eq!(seen.last(), Some(&99.0), "the rest is the engine's `done`");
        state.apply(Line { seq: 90, t: 9_000, body: Body::Done(DoneLine { ok: true, ..DoneLine::default() }) });
        assert_eq!(state.percent, Some(100.0));

        // A later stage that cannot be measured still moves the bar to its start.
        assert_eq!(overall_percent(Some(50.0), EngineStage::Checking, 0, 0), Some(92.0));
        assert_eq!(overall_percent(None, EngineStage::Installing, 0, 0), None);
        assert_eq!(overall_percent(None, EngineStage::Other, 5, 10), None);
    }

    #[test]
    fn time_left_is_not_given_before_the_game_is_written() {
        let mut state = EngineState::default();
        state.apply(progress(1, 0, "verifying", 0, 100_000));
        state.apply(progress(2, 2_000, "verifying", 20_000, 100_000));
        assert_eq!((state.bytes_per_sec, state.eta_secs), (Some(10_000), None));
    }

    #[test]
    fn speed_is_measured_over_five_seconds_and_resets_with_the_stage() {
        let mut state = EngineState::default();
        state.apply(progress(1, 0, "installing", 0, 100_000));
        assert_eq!(state.bytes_per_sec, None, "one sample is no speed");
        state.apply(progress(2, 500, "installing", 5_000, 100_000));
        assert_eq!(state.bytes_per_sec, None, "under a second apart");
        state.apply(progress(3, 2_000, "installing", 20_000, 100_000));
        assert_eq!(state.bytes_per_sec, Some(10_000));
        assert_eq!(state.eta_secs, Some(8));
        // Older samples leave the window: only the last 5 s count.
        state.apply(progress(4, 8_000, "installing", 26_000, 100_000));
        state.apply(progress(5, 10_000, "installing", 28_000, 100_000));
        assert_eq!(state.bytes_per_sec, Some(1_000), "(28000 − 26000) / 2 s");
        // A new stage starts its own measure.
        state.apply(progress(6, 10_500, "checking", 1_000, 50_000));
        assert_eq!((state.bytes_per_sec, state.eta_secs), (None, None));
    }

    #[test]
    fn lines_out_of_order_and_after_done_are_skipped() {
        let mut state = EngineState::default();
        assert!(state.apply(progress(5, 0, "installing", 10, 100)));
        assert!(!state.apply(progress(4, 1, "installing", 90, 100)), "an older line");
        assert!(!state.apply(progress(5, 2, "installing", 90, 100)), "the same line again");
        assert_eq!(state.percent, Some(21.8));
        let done = Line { seq: 6, t: 3, body: Body::Done(DoneLine { cancelled: true, exit_code: 4, ..DoneLine::default() }) };
        assert!(state.apply(done));
        assert!(!state.apply(progress(7, 4, "installing", 99, 100)), "nothing after done");
        assert_eq!(state.percent, Some(21.8), "a cancelled run keeps where it stopped");
    }

    #[test]
    fn only_warnings_and_errors_are_kept_and_bounded() {
        let mut state = EngineState::default();
        for seq in 1..=40 {
            let level = if seq % 2 == 0 { "warn" } else { "info" };
            let text = "x".repeat(800);
            state.apply(Line { seq, t: 0, body: Body::Message { level: level.into(), text } });
        }
        state.apply(Line { seq: 41, t: 0, body: Body::Done(DoneLine::default()) });
        let report = state.report();
        assert_eq!(report.as_ref().map(|r| r.messages.len()), Some(20));
        assert_eq!(report.and_then(|r| r.messages.first().map(|m| m.text.chars().count())), Some(500));
    }

    #[test]
    fn runs_are_classified_by_done_and_exit_code() {
        use InstallPhase::{Cancelled, Completed, Failed, Uncertain};
        let ok = DoneLine { ok: true, exit_code: 0, ..DoneLine::default() };
        let cancelled = DoneLine { cancelled: true, exit_code: 4, ..DoneLine::default() };
        let forced = DoneLine { cancelled: true, forced: true, exit_code: 3, ..DoneLine::default() };
        let problems = DoneLine { exit_code: 2, ..DoneLine::default() };
        assert_eq!(classify_engine(Some(&ok), Some(0)), Completed);
        assert_eq!(classify_engine(Some(&ok), None), Completed, "the waiter died; done tells");
        assert_eq!(classify_engine(Some(&cancelled), Some(4)), Cancelled);
        assert_eq!(classify_engine(Some(&forced), Some(3)), Cancelled, "forced after a cancel");
        assert_eq!(classify_engine(None, Some(4)), Cancelled);
        assert_eq!(classify_engine(Some(&problems), Some(2)), Failed, "installed with problems");
        let stopped = [
            "Game_Data\\Master.bank (MD5 mismatch with the repack's list)".to_owned(),
            "fg-02.bin #1: decode fogg+srep:m3yf+rzs: decoded stream ended early in Game_Data/Master.bank (1 bytes missing)".to_owned(),
        ];
        assert_eq!(unpack_failure(&stopped), Some(UnpackFailure { archive: "fg-02.bin".into(), audio: true }));
        assert_eq!(unpack_failure(&stopped[..1]), None, "a bad file alone names no archive");
        assert_eq!(classify_engine(None, Some(EXIT_NOT_ELEVATED)), Failed, "not elevated");
        assert_eq!(classify_engine(None, Some(11)), Failed, "events file refused");
        assert_eq!(classify_engine(Some(&ok), Some(1)), Failed, "the exit code wins over a stale ok");
        assert_eq!(classify_engine(None, None), Failed, "gone without a word");
        assert_eq!(classify_engine(None, Some(0)), Uncertain, "exit 0 but no report");
    }

    #[test]
    fn arguments_are_quoted_the_msvcrt_way() -> AppResult<()> {
        assert_eq!(quote_arg(r"D:\Games\Elden Ring")?, r#""D:\Games\Elden Ring""#);
        assert_eq!(quote_arg(r"D:\Games\")?, r#""D:\Games\\""#, "a trailing backslash would escape the quote");
        assert_eq!(quote_arg(r"C:\a\\")?, r#""C:\a\\\\""#);
        assert_eq!(quote_arg(r"a\b\c")?, r#""a\b\c""#, "inner backslashes stay");
        assert_eq!(quote_arg("")?, r#""""#);
        assert!(quote_arg(r#"D:\a" --runtimes"#).is_err(), "no quote can break out");
        assert!(quote_arg("D:\\a\nb").is_err());
        assert!(quote_arg("D:\\a\u{0}b").is_err());
        Ok(())
    }

    #[test]
    fn the_install_line_carries_only_what_was_checked() -> AppResult<()> {
        let components = vec!["text".to_owned(), "local\\eng".to_owned()];
        let args = EngineArgs {
            repack: Path::new(r"D:\Down\Game [FitGirl Repack]"),
            target: Path::new(r"D:\Games\Game"),
            events_file: Path::new(r"C:\Users\u\AppData\Local\vanta\install-runs\1\events.jsonl"),
            cancel_file: Path::new(r"C:\Users\u\AppData\Local\vanta\install-runs\1\cancel"),
            components: Some(&components),
            memory: MemoryPlan { limit_gb: Some(8), heavy_jobs: Some(1) },
        };
        assert_eq!(
            engine_args(&args)?,
            r#"install "D:\Down\Game [FitGirl Repack]" "D:\Games\Game" --events-file "C:\Users\u\AppData\Local\vanta\install-runs\1\events.jsonl" --cancel-file "C:\Users\u\AppData\Local\vanta\install-runs\1\cancel" --components "text,local\eng" --memory-limit 8 --heavy-jobs 1"#
        );
        let defaults = EngineArgs { components: None, memory: MemoryPlan::default(), ..args };
        assert!(!engine_args(&defaults)?.contains("--components") && !engine_args(&defaults)?.contains("--memory"));
        let empty: Vec<String> = Vec::new();
        assert!(engine_args(&EngineArgs { components: Some(&empty), ..defaults }).is_err());
        let bad = EngineArgs { target: Path::new("D:\\Games\\a\"b"), components: None, memory: MemoryPlan::default(), ..args };
        assert!(engine_args(&bad).is_err());
        Ok(())
    }

    #[test]
    fn memory_follows_the_computers_ram() {
        assert_eq!(memory_plan(0), MemoryPlan::default(), "unknown: the engine decides");
        assert_eq!(memory_plan(64 * GIB), MemoryPlan::default());
        assert_eq!(memory_plan(32 * GIB - GIB / 4), MemoryPlan::default(), "a 32 GB machine shows a bit less");
        assert_eq!(memory_plan(17_104_461_824), MemoryPlan { limit_gb: None, heavy_jobs: Some(2) }, "16 GB (15.9 GiB)");
        assert_eq!(memory_plan(24 * GIB), MemoryPlan { limit_gb: None, heavy_jobs: Some(2) });
        assert_eq!(memory_plan(8 * GIB), MemoryPlan { limit_gb: Some(4), heavy_jobs: Some(1) }, "60 % of 8 GiB, rounded down");
        assert_eq!(memory_plan(12 * GIB), MemoryPlan { limit_gb: Some(7), heavy_jobs: Some(1) });
        assert_eq!(memory_plan(GIB), MemoryPlan { limit_gb: Some(1), heavy_jobs: Some(1) }, "never below 1 GB");
        assert!(chosen_memory_plan(8, 16 * GIB).is_ok());
        assert!(chosen_memory_plan(16, 17_104_461_824).is_ok(), "16 GB on a 15.9 GiB machine");
        assert!(chosen_memory_plan(24, 16 * GIB).is_err(), "more than there is");
        assert!(chosen_memory_plan(0, 16 * GIB).is_err());
        assert_eq!(chosen_memory_plan(6, 0).ok(), Some(MemoryPlan { limit_gb: Some(6), heavy_jobs: Some(1) }));
        assert_eq!(memory_advice(8 * GIB).auto_limit_gb, Some(4));
    }

    fn option(name: &str, base: bool, present: bool, exclusive: bool) -> ComponentOption {
        ComponentOption {
            name: name.into(),
            description: name.into(),
            default_on: base,
            archive_present: present,
            base,
            exclusive,
        }
    }

    fn probe_with(components: Vec<ComponentOption>) -> ProbeReport {
        ProbeReport {
            schema: 1,
            engine_version: "x".into(),
            supported: true,
            reason: None,
            game: None,
            inno_version: None,
            components,
            runtimes: Vec::new(),
            output_bytes: None,
            steps: 0,
            missing_archives: Vec::new(),
            memory: MemoryAdvice::default(),
        }
    }

    #[test]
    fn components_are_an_allow_list_from_the_probe() -> AppResult<()> {
        let probe = probe_with(vec![
            option("text", true, true, false),
            option("local", false, true, false),
            option("local\\eng", false, true, true),
            option("local\\fra", false, true, true),
            option("voice\\jpn", false, false, false),
            option("bad,name", false, true, false),
        ]);
        let pick = |names: &[&str]| allowed_components(&probe, &names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>());
        assert_eq!(pick(&["LOCAL\\ENG", "local"])?, ["text", "local", "local\\eng"], "probe order, base added, lower case");
        assert_eq!(pick(&[])?, ["text"]);
        assert!(pick(&["local\\eng", "local\\fra"]).is_err(), "one per exclusive group");
        assert!(pick(&["voice\\jpn"]).is_err(), "not downloaded");
        assert!(pick(&["redist\\directx"]).is_err(), "not in the repack");
        assert!(pick(&["bad,name"]).is_err(), "a name that would split the list");
        assert!(pick(&["text\" --runtimes"]).is_err());
        Ok(())
    }
}
