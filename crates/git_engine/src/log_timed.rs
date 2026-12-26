/// A read that took this long can be seen on screen and is worth a line at `info`; a faster
/// one is routine, and hundreds of them an hour buried the rest of the log.
pub const NOTABLE: std::time::Duration = std::time::Duration::from_millis(50);

/// `tracing::info!` for work that took `NOTABLE` or longer, `tracing::debug!` for the rest.
#[macro_export]
macro_rules! log_timed {
    ($elapsed:expr, $($field:tt)*) => {
        if $elapsed >= $crate::NOTABLE {
            tracing::info!($($field)*);
        } else {
            tracing::debug!($($field)*);
        }
    };
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    #[test]
    fn only_work_long_enough_to_notice_is_written_at_info() {
        let text = test_fixtures::captured_logs(|| {
            crate::log_timed!(Duration::from_millis(3), rows = 1, "quick");
            crate::log_timed!(Duration::from_millis(70), rows = 2, "slow");
        });
        assert!(
            !text.contains("quick") && text.contains("slow rows=2"),
            "{text}"
        );
    }
}
