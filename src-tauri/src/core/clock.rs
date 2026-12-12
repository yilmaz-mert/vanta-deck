//! Wall-clock time for persistence and events.
//!
//! Pure logic never calls this: it receives `now` as a parameter (see
//! `library::tracker`, `library::repo`), so tests pass fixed instants. Only the
//! orchestration layer (`library::service`) reads the real clock.

/// Current unix time in whole seconds (0 if the clock is before 1970).
pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}
