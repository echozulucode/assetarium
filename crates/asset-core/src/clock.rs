//! Injected clock. Owner: WP-11. Contract: implementation-plan §3 (Clock), §4.0 (M1).

pub trait Clock: Send + Sync {
    /// RFC 3339 UTC.
    fn now_utc(&self) -> String;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now_utc(&self) -> String {
        todo!("WP-11")
    }
}

/// Fixed clock for byte-identity tests.
pub struct FixedClock(pub String);

impl Clock for FixedClock {
    fn now_utc(&self) -> String {
        self.0.clone()
    }
}
