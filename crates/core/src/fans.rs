//! Whether fans should be boosted right now. This only decides; nothing here
//! touches a fan (`coolercontrol.rs` does that).

use std::time::{Duration, Instant};

use serde::Deserialize;

/// A Mode the user saved in CoolerControl: a whole set of fan settings.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FanMode {
    pub uid: String,
    pub name: String,
}

/// What the strip and its menu need to show about the fans.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FanState {
    /// CoolerControl answered and has at least one Mode.
    pub ready: bool,
    /// Every Mode saved there, in the order it lists them.
    pub modes: Vec<FanMode>,
    /// The uid of the one that is on. None after settings are changed by hand.
    pub active: Option<String>,
    /// There is a Mode called Boost.
    pub can_boost: bool,
    pub boosting: bool,
    /// End of a timed boost.
    pub until: Option<Instant>,
    /// The last switch asked for did not happen.
    pub refused: bool,
}

impl FanState {
    /// What to call the fan settings that are on now.
    pub fn mode_name(&self) -> &str {
        let on = self.active.as_deref();
        let mode = self.modes.iter().find(|mode| Some(mode.uid.as_str()) == on);
        mode.map_or("Custom", |mode| mode.name.as_str())
    }
}

/// The Mode after the one that is on, round to the first. With none on, or one
/// that is not in the list, the first.
pub fn next_mode<'a>(modes: &'a [FanMode], active: Option<&str>) -> Option<&'a FanMode> {
    let at = active.and_then(|uid| modes.iter().position(|mode| mode.uid == uid));
    modes.get(at.map_or(0, |at| (at + 1) % modes.len()))
}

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
    /// The user picked a Mode: the rule waits until things have cooled.
    standing_back: bool,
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

    /// The user chose a Mode themselves. Any boost is over, and the rule asks
    /// for nothing until the reading has been down to `off_at` again.
    pub fn picked_by_hand(&mut self) {
        self.cancel();
        self.standing_back = true;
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
        // Switching the rule off and on again starts it afresh.
        self.standing_back &= self.rule.is_some();
        // No rule, or nothing to read: the rule asks for nothing.
        let (Some(rule), Some(value)) = (self.rule, reading) else {
            self.hot = false;
            return;
        };
        self.standing_back &= value > rule.off_at;
        if self.standing_back {
            self.hot = false;
            return;
        }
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
    fn a_mode_picked_by_hand_holds_until_things_cool() {
        let (mut fans, start) = (Fans::default(), Instant::now());
        fans.rule = Some(Rule { on_at: 80.0, off_at: 70.0, hold: secs(30) });
        assert!(fans.wants_boost(start, Some(90.0)));
        fans.picked_by_hand();
        assert!(!fans.wants_boost(start + secs(60), Some(90.0)));
        assert!(!fans.wants_boost(start + secs(90), Some(75.0)));
        // Cooled once, then hot again: the rule is back.
        assert!(!fans.wants_boost(start + secs(120), Some(70.0)));
        assert!(fans.wants_boost(start + secs(150), Some(90.0)));
        // Switching the rule off and on forgets the pick too.
        fans.picked_by_hand();
        fans.rule = None;
        assert!(!fans.wants_boost(start + secs(200), Some(90.0)));
        fans.rule = Some(Rule { on_at: 80.0, off_at: 70.0, hold: secs(30) });
        assert!(fans.wants_boost(start + secs(240), Some(90.0)));
    }

    #[test]
    fn modes_are_stepped_through_in_order() {
        let mode = |uid: &str| FanMode { uid: uid.into(), name: uid.into() };
        let modes = [mode("a"), mode("b"), mode("c")];
        let next = |active| next_mode(&modes, active).map(|m| m.uid.as_str());
        assert_eq!(next(Some("a")), Some("b"));
        assert_eq!(next(Some("c")), Some("a"));
        assert_eq!(next(None), Some("a"));
        assert_eq!(next(Some("gone")), Some("a"));
        assert_eq!(next_mode(&[], None), None);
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
