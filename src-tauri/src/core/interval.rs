/// Returns true when a non-zero interval has elapsed since `last_ms`.
/// Non-positive `last_ms` values indicate "never run yet" and are immediately due.
pub fn is_interval_due(last_ms: i64, interval_hours: u32, now_ms: i64) -> bool {
    if interval_hours == 0 {
        return false;
    }
    if last_ms <= 0 {
        return true;
    }
    let interval_ms = i64::from(interval_hours) * 60 * 60 * 1000;
    now_ms.saturating_sub(last_ms) >= interval_ms
}

#[cfg(test)]
mod tests {
    use super::is_interval_due;

    #[test]
    fn zero_interval_is_never_due() {
        assert!(!is_interval_due(0, 0, i64::MAX));
    }

    #[test]
    fn never_run_is_immediately_due() {
        let now = 1_700_000_000_000_i64;
        assert!(is_interval_due(0, 24, now));
        assert!(is_interval_due(-1, 1, now));
    }

    #[test]
    fn due_after_interval_elapsed() {
        let now = 1_700_000_000_000_i64;
        assert!(is_interval_due(now - 13 * 60 * 60 * 1000, 12, now));
        assert!(!is_interval_due(now - 11 * 60 * 60 * 1000, 12, now));
        assert!(!is_interval_due(now, 1, now));
    }
}
