use std::time::{Duration, Instant};

pub struct Debouncer {
    delay: Duration,
    armed_at: Option<Instant>,
}
impl Debouncer {
    pub fn new(delay: Duration) -> Self {
        Self {
            delay,
            armed_at: None,
        }
    }
    pub fn arm(&mut self, now: Instant) {
        self.armed_at = Some(now);
    }
    pub fn is_armed(&self) -> bool {
        self.armed_at.is_some()
    }
    /// Returns true and disarms if `now - armed_at >= delay`.
    pub fn take_if_due(&mut self, now: Instant) -> bool {
        match self.armed_at {
            Some(t) if now.duration_since(t) >= self.delay => {
                self.armed_at = None;
                true
            }
            _ => false,
        }
    }
    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        let t = self.armed_at?;
        Some(
            self.delay
                .checked_sub(now.duration_since(t))
                .unwrap_or_default(),
        )
    }
}
pub const FILTER_DEBOUNCE: Duration = Duration::from_millis(150);
pub const PERSIST_DEBOUNCE: Duration = Duration::from_millis(500);

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unarmed_is_not_due() {
        assert!(!Debouncer::new(Duration::from_millis(100)).take_if_due(Instant::now()));
    }
    #[test]
    fn fires_after_delay() {
        let mut d = Debouncer::new(Duration::from_millis(100));
        let t0 = Instant::now();
        d.arm(t0);
        assert!(!d.take_if_due(t0 + Duration::from_millis(50)));
        assert!(d.take_if_due(t0 + Duration::from_millis(150)));
        assert!(!d.take_if_due(t0 + Duration::from_millis(300)));
    }
    #[test]
    fn rearming_resets_clock() {
        let mut d = Debouncer::new(Duration::from_millis(100));
        let t0 = Instant::now();
        d.arm(t0);
        d.arm(t0 + Duration::from_millis(80));
        assert!(!d.take_if_due(t0 + Duration::from_millis(150)));
        assert!(d.take_if_due(t0 + Duration::from_millis(180)));
    }
}
