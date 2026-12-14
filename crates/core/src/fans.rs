//! Whether fans should be boosted right now. This only decides; nothing here
//! touches a fan (`coolercontrol.rs` does that).

use std::time::{Duration, Instant};

/// Boost by itself while a reading (temperature or load) is high. The gap between
/// `on_at` and `off_at`, and `hold`, stop the fans going up and down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rule {
    pub on_at: f32,
    pub off_at: f32,
    /// Least time between one change made by the rule and the next.
    pub hold: Duration,
}

#[derive(Debug, Default)]
pub struct Fans {
    boost_until: Option<Instant>,
    pub rule: Option<Rule>,
    hot: bool,
    flipped: Option<Instant>,
}

impl Fans {
    /// Boost for `length`, then stop by itself.
    pub fn boost(&mut self, now: Instant, length: Duration) {
        self.boost_until = Some(now + length);
    }

    /// Stop boosting. The rule may ask again once `hold` has passed.
    pub fn cancel(&mut self) {
        self.boost_until = None;
        self.hot = false;
    }

    /// When the timed boost ends, if one is running.
    pub fn until(&self, now: Instant) -> Option<Instant> {
        self.boost_until.filter(|until| *until > now)
    }

    /// Call regularly with the reading the rule watches. True while the fans
    /// should be boosted.
    pub fn wants_boost(&mut self, now: Instant, reading: Option<f32>) -> bool {
        self.follow_rule(now, reading);
        self.until(now).is_some() || self.hot
    }

    fn follow_rule(&mut self, now: Instant, reading: Option<f32>) {
        // No rule, or nothing to read: the rule asks for nothing.
        let (Some(rule), Some(value)) = (self.rule, reading) else {
            self.hot = false;
            return;
        };
        let hot = if self.hot { value > rule.off_at } else { value >= rule.on_at };
        let held = self.flipped.is_none_or(|at| now.duration_since(at) >= rule.hold);
        if hot != self.hot && held {
            self.hot = hot;
            self.flipped = Some(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn a_timed_boost_ends_by_itself() {
        let (mut fans, start) = (Fans::default(), Instant::now());
        assert!(!fans.wants_boost(start, None));
        fans.boost(start, secs(60));
        assert!(fans.wants_boost(start + secs(59), None));
        assert!(!fans.wants_boost(start + secs(60), None));
    }

    #[test]
    fn the_rule_does_not_yo_yo() {
        let (mut fans, start) = (Fans::default(), Instant::now());
        fans.rule = Some(Rule { on_at: 80.0, off_at: 70.0, hold: secs(30) });
        assert!(!fans.wants_boost(start, Some(79.0)));
        assert!(fans.wants_boost(start + secs(1), Some(80.0)));
        // Cooled at once, but held; then between the two marks, so still on.
        assert!(fans.wants_boost(start + secs(2), Some(60.0)));
        assert!(fans.wants_boost(start + secs(40), Some(75.0)));
        assert!(!fans.wants_boost(start + secs(41), Some(70.0)));
        assert!(!fans.wants_boost(start + secs(42), Some(90.0)));
        assert!(fans.wants_boost(start + secs(71), Some(90.0)));
    }
}
