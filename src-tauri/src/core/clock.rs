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

/// An ISO-8601 date (`2024-05-12`, `2024-05-12T10:22:33.000Z`,
/// `2024-05-12 10:22:33+03:00`) as Unix seconds; `None` for anything else.
pub fn timestamp(text: &str) -> Option<i64> {
    let text = text.trim();
    let bytes = text.as_bytes();
    if bytes.len() < 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    // `get` everywhere: a stray multi-byte character must end in `None`, not a panic.
    let year: i64 = digits(text.get(..4)?)?;
    let month: u32 = digits(text.get(5..7)?)?;
    let day: u32 = digits(text.get(8..10)?)?;
    if !(1970..=2200).contains(&year) || !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
        return None;
    }
    let mut seconds = days_from_civil(year, month, day) * 86_400;
    let rest = text.get(10..)?;
    if rest.is_empty() {
        return Some(seconds);
    }
    let rest = rest.strip_prefix(['T', 't', ' '])?;
    if rest.get(2..3)? != ":" {
        return None;
    }
    let hour: i64 = digits(rest.get(..2)?)?;
    let minute: i64 = digits(rest.get(3..5)?)?;
    let mut tail = rest.get(5..)?;
    let mut second = 0;
    if let Some(after) = tail.strip_prefix(':') {
        second = digits(after.get(..2)?)?;
        tail = after.get(2..)?;
        if let Some(fraction) = tail.strip_prefix('.') {
            tail = fraction.trim_start_matches(|c: char| c.is_ascii_digit());
        }
    }
    if hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    seconds += hour * 3600 + minute * 60 + second;
    let offset = match tail {
        "" | "Z" | "z" => 0,
        zone => {
            let sign = match zone.as_bytes().first()? {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let zone = zone.get(1..)?.replace(':', "");
            if zone.len() != 4 && zone.len() != 2 {
                return None;
            }
            let hours: i64 = digits(zone.get(..2)?)?;
            let minutes: i64 = if zone.len() == 4 { digits(zone.get(2..)?)? } else { 0 };
            if hours > 14 || minutes > 59 {
                return None;
            }
            sign * (hours * 3600 + minutes * 60)
        }
    };
    Some(seconds - offset)
}

fn digits<T: std::str::FromStr>(text: &str) -> Option<T> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days since 1970-01-01 (Howard Hinnant's civil-from-days inverse).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}
