//! Date/time helpers built on chrono.

use chrono::{DateTime, Datelike, FixedOffset, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};

/// Current Unix time and local UTC offset formatted as `+HHMM`.
pub fn now_with_tz() -> (i64, String) {
    let now = Local::now();
    let offset = now.offset().local_minus_utc();
    (now.timestamp(), format_offset(offset))
}

pub fn now_unix() -> i64 {
    Utc::now().timestamp()
}

pub fn format_offset(offset_secs: i32) -> String {
    let sign = if offset_secs < 0 { '-' } else { '+' };
    let abs = offset_secs.abs();
    format!("{}{:02}{:02}", sign, abs / 3600, (abs % 3600) / 60)
}

pub fn parse_offset(tz: &str) -> Option<i32> {
    let tz = tz.trim();
    let (sign, rest) = match tz.as_bytes().first()? {
        b'+' => (1, &tz[1..]),
        b'-' => (-1, &tz[1..]),
        _ => return None,
    };
    if rest.len() != 4 {
        return None;
    }
    let h: i32 = rest[0..2].parse().ok()?;
    let m: i32 = rest[2..4].parse().ok()?;
    Some(sign * (h * 3600 + m * 60))
}

/// Format a Unix timestamp in the given fixed offset: `2026-12-21 15:04`.
pub fn format_time(unix: i64, tz: &str) -> String {
    let offset = parse_offset(tz).unwrap_or(0);
    let dt = match FixedOffset::east_opt(offset).and_then(|o| o.timestamp_opt(unix, 0).single()) {
        Some(d) => d,
        None => return unix.to_string(),
    };
    dt.format("%Y-%m-%d %H:%M").to_string()
}

/// Format a Unix timestamp as RFC 3339 in the given offset.
pub fn format_rfc3339(unix: i64, tz: &str) -> String {
    let offset = parse_offset(tz).unwrap_or(0);
    match FixedOffset::east_opt(offset).and_then(|o| o.timestamp_opt(unix, 0).single()) {
        Some(d) => d.to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
        None => format!("@{unix}"),
    }
}

/// Human-friendly relative time, e.g. "5 minutes ago".
pub fn relative_time(unix: i64) -> String {
    let now = now_unix();
    let diff = now - unix;
    if diff < 0 {
        return "in the future".to_string();
    }
    let (n, unit) = if diff < 60 {
        (diff, "second")
    } else if diff < 3600 {
        (diff / 60, "minute")
    } else if diff < 86400 {
        (diff / 3600, "hour")
    } else if diff < 86400 * 30 {
        (diff / 86400, "day")
    } else if diff < 86400 * 365 {
        (diff / (86400 * 30), "month")
    } else {
        (diff / (86400 * 365), "year")
    };
    if n == 1 {
        format!("1 {unit} ago")
    } else {
        format!("{n} {unit}s ago")
    }
}

/// Parse a user-provided date into `(unix_timestamp, tz_offset_string)`.
/// Accepts `@<unix>`, RFC 3339, `YYYY-MM-DD HH:MM:SS +ZZZZ`, `YYYY-MM-DD HH:MM:SS`,
/// and `YYYY-MM-DD` (local time).
pub fn parse_date(input: &str) -> Option<(i64, String)> {
    let s = input.trim();
    if let Some(rest) = s.strip_prefix('@') {
        let mut parts = rest.split_whitespace();
        let ts: i64 = parts.next()?.parse().ok()?;
        let tz = parts
            .next()
            .map(|t| t.to_string())
            .unwrap_or_else(|| now_with_tz().1);
        return Some((ts, tz));
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        let ts = dt.timestamp();
        let tz = format_offset(dt.offset().local_minus_utc());
        return Some((ts, tz));
    }
    if let Ok(dt) = DateTime::parse_from_rfc2822(s) {
        let ts = dt.timestamp();
        let tz = format_offset(dt.offset().local_minus_utc());
        return Some((ts, tz));
    }
    for fmt in [
        "%Y-%m-%d %H:%M:%S %z",
        "%Y-%m-%d %H:%M:%S%z",
        "%Y-%m-%dT%H:%M:%S%z",
    ] {
        if let Ok(dt) = DateTime::parse_from_str(s, fmt) {
            let ts = dt.timestamp();
            let tz = format_offset(dt.offset().local_minus_utc());
            return Some((ts, tz));
        }
    }
    for fmt in ["%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M", "%Y-%m-%dT%H:%M:%S"] {
        if let Ok(ndt) = NaiveDateTime::parse_from_str(s, fmt) {
            if let Some(dt) = Local.from_local_datetime(&ndt).single() {
                let ts = dt.timestamp();
                let tz = format_offset(dt.offset().local_minus_utc());
                return Some((ts, tz));
            }
        }
    }
    if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        let ndt = d.and_hms_opt(0, 0, 0)?;
        if let Some(dt) = Local.from_local_datetime(&ndt).single() {
            let ts = dt.timestamp();
            let tz = format_offset(dt.offset().local_minus_utc());
            return Some((ts, tz));
        }
    }
    None
}

/// Compact date used in history views: `2026-12-21`.
pub fn short_date(unix: i64, tz: &str) -> String {
    let offset = parse_offset(tz).unwrap_or(0);
    match FixedOffset::east_opt(offset).and_then(|o| o.timestamp_opt(unix, 0).single()) {
        Some(d) => format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day()),
        None => unix.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets() {
        assert_eq!(format_offset(12600), "+0330");
        assert_eq!(format_offset(-28800), "-0800");
        assert_eq!(parse_offset("-0800"), Some(-28800));
        assert_eq!(parse_offset("bogus"), None);
    }

    #[test]
    fn parse_dates() {
        assert_eq!(
            parse_date("@1700000000 +0330"),
            Some((1700000000, "+0330".into()))
        );
        let (ts, tz) = parse_date("2024-01-02T03:04:05Z").unwrap();
        assert_eq!(ts, 1704164645);
        assert_eq!(tz, "+0000");
        let (ts, _) = parse_date("2024-01-02").unwrap();
        assert!(ts > 1704067200);
    }

    #[test]
    fn formats() {
        assert_eq!(format_time(0, "+0000"), "1970-01-01 00:00");
        assert_eq!(format_time(0, "+0330"), "1970-01-01 03:30");
    }
}
