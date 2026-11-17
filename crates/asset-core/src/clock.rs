//! Injected clock. Owner: WP-11. Contract: implementation-plan §3 (Clock), §4.0 (M1).

use std::time::{SystemTime, UNIX_EPOCH};

pub trait Clock: Send + Sync {
    /// RFC 3339 UTC.
    fn now_utc(&self) -> String;
}

pub struct SystemClock;

impl Clock for SystemClock {
    /// `YYYY-MM-DDTHH:MM:SSZ`, second precision.
    fn now_utc(&self) -> String {
        let secs = match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(d) => i64::try_from(d.as_secs()).unwrap_or(i64::MAX / 2),
            Err(_) => 0, // clock before 1970: clamp
        };
        format_rfc3339_utc(secs)
    }
}

/// Seconds since the Unix epoch to `YYYY-MM-DDTHH:MM:SSZ` (proleptic Gregorian, Hinnant's civil_from_days).
pub fn format_rfc3339_utc(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Fixed clock for byte-identity tests.
pub struct FixedClock(pub String);

impl Clock for FixedClock {
    fn now_utc(&self) -> String {
        self.0.clone()
    }
}
