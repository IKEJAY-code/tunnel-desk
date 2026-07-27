use std::time::Duration;
use tokio::time::Instant;

pub(crate) struct PausedDeadline {
    remaining: Duration,
    running_since: Option<Instant>,
}

impl PausedDeadline {
    pub(crate) fn new(duration: Duration) -> Self {
        Self {
            remaining: duration,
            running_since: Some(Instant::now()),
        }
    }

    pub(crate) fn pause(&mut self) {
        if let Some(running_since) = self.running_since.take() {
            self.remaining = self.remaining.saturating_sub(running_since.elapsed());
        }
    }

    pub(crate) fn resume(&mut self) {
        if self.running_since.is_none() && !self.remaining.is_zero() {
            self.running_since = Some(Instant::now());
        }
    }

    pub(crate) fn remaining(&self) -> Duration {
        self.running_since
            .map(|running_since| self.remaining.saturating_sub(running_since.elapsed()))
            .unwrap_or(self.remaining)
    }

    pub(crate) fn is_paused(&self) -> bool {
        self.running_since.is_none()
    }

    pub(crate) async fn sleep(&self) {
        tokio::time::sleep(self.remaining()).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn authentication_wait_does_not_consume_confirmation_budget() {
        let mut deadline = PausedDeadline::new(Duration::from_secs(15));
        tokio::time::advance(Duration::from_secs(5)).await;
        deadline.pause();
        tokio::time::advance(Duration::from_secs(60)).await;
        deadline.resume();
        assert_eq!(deadline.remaining(), Duration::from_secs(10));
    }
}
