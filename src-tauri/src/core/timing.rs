//! How long the start and the windows took, for the log. Only numbers and
//! fixed words: nothing here can carry a name or a path.
//!
//! # Interface
//! - [`Steps`] — the start, step by step: [`Steps::done`] ends a step, the
//!   whole prints as `db_ms:12,library_ms:30`.
//! - [`PageMarks`] — what a window's page says about its own first drawing,
//!   with `main_ready` and `tray_widget_ready`. The times are measured in the
//!   page from its own start (`performance.now()`): that clock cannot be put
//!   beside ours, but `drawn_ms - sent_ms` is what passed before the page began.
//!   Reading them never fails: a call refused for an odd number would hold its
//!   window back, so what is no usable number is only left out.

use std::fmt;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;

/// No mark is believed beyond this; a longer one counts as this long.
const LONGEST_MARK_MS: f64 = 60_000.0;

/// Whole milliseconds, as the log writes them.
pub fn ms(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

pub struct Steps {
    began: Instant,
    last: Instant,
    done: Vec<(&'static str, Duration)>,
}

impl Steps {
    pub fn begin() -> Self {
        let now = Instant::now();
        Self { began: now, last: now, done: Vec::new() }
    }

    /// `step` is over: it took the time since the one before it.
    pub fn done(&mut self, step: &'static str) {
        let now = Instant::now();
        self.done.push((step, now.duration_since(self.last)));
        self.last = now;
    }

    /// From the beginning to the end of the last step.
    pub fn total(&self) -> Duration {
        self.last.duration_since(self.began)
    }
}

impl fmt::Display for Steps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, (step, took)) in self.done.iter().enumerate() {
            let comma = if i == 0 { "" } else { "," };
            write!(f, "{comma}{step}_ms:{}", ms(*took))?;
        }
        Ok(())
    }
}

/// Mirrored by `PageMarks` in `src/lib/tauri.ts`. Milliseconds since the page
/// began; what the page did not say (or said oddly) is `None` and not logged.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(from = "Value")]
pub struct PageMarks {
    /// The window's script ran (its files are read by then).
    pub script: Option<u64>,
    /// Its interface was in the page for the first time.
    pub commit: Option<u64>,
    /// Everything it asks for had been answered; missing: not in time.
    pub data: Option<u64>,
    /// It said that it is ready.
    pub sent: Option<u64>,
}

impl From<Value> for PageMarks {
    fn from(said: Value) -> Self {
        let read = |mark: &str| {
            let time = said.get(mark).and_then(Value::as_f64).filter(|t| t.is_finite() && *t >= 0.0)?;
            Some(time.min(LONGEST_MARK_MS).round() as u64)
        };
        Self { script: read("script"), commit: read("commit"), data: read("data"), sent: read("sent") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// As the command reads its optional argument.
    fn read(said: Value) -> Result<Option<PageMarks>, serde_json::Error> {
        serde_json::from_value(said)
    }

    #[test]
    fn a_page_says_its_times_in_whole_milliseconds() -> Result<(), serde_json::Error> {
        let marks = read(json!({ "script": 81.4, "commit": 110.6, "data": 240, "sent": 251.0 }))?;
        assert_eq!(marks, Some(PageMarks { script: Some(81), commit: Some(111), data: Some(240), sent: Some(251) }));
        Ok(())
    }

    #[test]
    fn a_missing_or_odd_time_never_fails_the_call() -> Result<(), serde_json::Error> {
        assert_eq!(read(Value::Null)?, None);
        for odd in [json!({}), json!([]), json!("later"), json!(7), json!({ "script": null, "commit": "12", "data": -1, "sent": {} })] {
            assert_eq!(read(odd.clone())?, Some(PageMarks::default()), "{odd}");
        }
        let one = read(json!({ "script": "x", "sent": 1e300, "extra": true }))?;
        assert_eq!(one, Some(PageMarks { sent: Some(60_000), ..PageMarks::default() }), "the good ones are kept");
        Ok(())
    }

    #[test]
    fn the_steps_of_the_start_add_up_and_stand_in_order() {
        let mut steps = Steps::begin();
        steps.done("db");
        steps.done("library");
        let sum: Duration = steps.done.iter().map(|(_, took)| *took).sum();
        assert_eq!(sum, steps.total());
        steps.done = vec![("db", Duration::from_micros(12_900)), ("library", Duration::from_millis(30))];
        assert_eq!(steps.to_string(), "db_ms:12,library_ms:30");
    }
}
