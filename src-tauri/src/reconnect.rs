use chrono::{DateTime, Duration, Utc};

pub const BACKOFF_SECONDS: [u64; 5] = [2, 5, 10, 20, 30];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconnectSchedule {
    pub delay_seconds: u64,
    pub retry_at: DateTime<Utc>,
}

pub fn reconnect_delay(attempt: u32) -> u64 {
    let index = attempt.saturating_sub(1) as usize;
    BACKOFF_SECONDS
        .get(index)
        .copied()
        .unwrap_or(*BACKOFF_SECONDS.last().unwrap_or(&30))
}

pub fn reconnect_schedule(attempt: u32, now: DateTime<Utc>) -> ReconnectSchedule {
    let delay_seconds = reconnect_delay(attempt);
    ReconnectSchedule {
        delay_seconds,
        retry_at: now + Duration::seconds(delay_seconds as i64),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_bounded_exponential_schedule() {
        let actual: Vec<u64> = (1..=8).map(reconnect_delay).collect();
        assert_eq!(actual, vec![2, 5, 10, 20, 30, 30, 30, 30]);
    }

    #[test]
    fn schedule_includes_the_exact_next_retry_time() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-07-26T12:00:00Z")
            .expect("timestamp")
            .with_timezone(&chrono::Utc);
        let actual = (1..=6)
            .map(|attempt| reconnect_schedule(attempt, now))
            .collect::<Vec<_>>();
        assert_eq!(
            actual
                .iter()
                .map(|schedule| schedule.delay_seconds)
                .collect::<Vec<_>>(),
            vec![2, 5, 10, 20, 30, 30]
        );
        assert_eq!(actual[0].retry_at, now + chrono::Duration::seconds(2));
        assert_eq!(actual[5].retry_at, now + chrono::Duration::seconds(30));
    }
}
