//! Auto-hide: the docked strip gets out of the way while a window covers its
//! place, and comes back when the window goes or the pointer touches that edge.
//! It needs no permission. This part only decides; `desktop.rs` looks and moves.

use std::time::{Duration, Instant};

use edgemon_core::Edge;

use crate::room::Rect;

/// How often to look while auto-hide is on.
pub const LOOK_EVERY: Duration = Duration::from_millis(150);
/// Something has to stay so for this long before the strip moves.
const SETTLE: Duration = Duration::from_millis(400);
/// The pointer is answered sooner, but not one only passing.
const TOUCH: Duration = Duration::from_millis(150);
/// How long a strip asked for by hotkey or command stays whatever covers it.
pub const ASKED_FOR: Duration = Duration::from_secs(4);
/// How far in from the edge still counts as touching it.
const REACH: f64 = 3.0;
/// The pointer this near the strip is still on it.
const SLACK: f64 = 4.0;

/// Where the strip goes: along one edge of a screen's usable area.
pub fn place(screen: Rect, edge: Edge, thickness: f64) -> Rect {
    match edge {
        Edge::Left => Rect { width: thickness, ..screen },
        Edge::Right => Rect { x: screen.x + screen.width - thickness, width: thickness, ..screen },
        Edge::Top => Rect { height: thickness, ..screen },
        Edge::Bottom => {
            Rect { y: screen.y + screen.height - thickness, height: thickness, ..screen }
        }
    }
}

pub fn over(strip: Rect, (x, y): (f64, f64)) -> bool {
    x >= strip.x - SLACK
        && x <= strip.x + strip.width + SLACK
        && y >= strip.y - SLACK
        && y <= strip.y + strip.height + SLACK
}

pub fn at_edge(screen: Rect, edge: Edge, (x, y): (f64, f64)) -> bool {
    let along_side = y >= screen.y && y <= screen.y + screen.height;
    let along_end = x >= screen.x && x <= screen.x + screen.width;
    let (along, inward) = match edge {
        Edge::Left => (along_side, x - screen.x),
        Edge::Right => (along_side, screen.x + screen.width - x),
        Edge::Top => (along_end, y - screen.y),
        Edge::Bottom => (along_end, screen.y + screen.height - y),
    };
    // A little beyond too: the pointer can sit on the very last point.
    along && (-2.0..=REACH).contains(&inward)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Seen {
    /// A window reaches into the strip's place.
    pub covered: bool,
    pub over_strip: bool,
    pub at_edge: bool,
    pub button_down: bool,
    /// The menu is open and in use.
    pub busy: bool,
}

#[derive(Debug, Default)]
pub struct Dodge {
    /// The strip is out of the way.
    pub away: bool,
    since: Option<Instant>,
    held: Option<Instant>,
}

impl Dodge {
    /// The strip is wanted on screen now: stay at least until `until`.
    pub fn hold(&mut self, until: Instant) {
        *self = Self { held: Some(until), ..Self::default() };
    }

    /// `Some(true)` to leave, `Some(false)` to come back.
    pub fn step(&mut self, now: Instant, seen: Seen) -> Option<bool> {
        // Having been on the strip ends a hold: leaving it is then enough.
        if seen.over_strip {
            self.held = None;
        }
        let touched = seen.at_edge && !seen.button_down;
        let (wanted, wait) = if self.away {
            (touched || !seen.covered, if touched { TOUCH } else { SETTLE })
        } else {
            let held = self.held.is_some_and(|until| now < until);
            (seen.covered && !seen.over_strip && !seen.busy && !held, SETTLE)
        };
        if !wanted {
            self.since = None;
            return None;
        }
        if now.duration_since(*self.since.get_or_insert(now)) < wait {
            return None;
        }
        self.since = None;
        self.away = !self.away;
        Some(self.away)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect { x: 0.0, y: 33.0, width: 1470.0, height: 923.0 };

    fn run(dodge: &mut Dodge, from: Instant, ms: u64, seen: Seen) -> Option<bool> {
        (0..=ms / 50)
            .filter_map(|n| dodge.step(from + Duration::from_millis(n * 50), seen))
            .last()
    }

    #[test]
    fn leaves_when_covered_and_returns_when_touched_or_clear() {
        let (mut dodge, t) = (Dodge::default(), Instant::now());
        let covered = Seen { covered: true, ..Seen::default() };
        assert_eq!(run(&mut dodge, t, 200, covered), None, "too soon");
        assert_eq!(run(&mut dodge, t, 500, covered), Some(true));
        assert_eq!(run(&mut dodge, t, 2000, covered), None);
        let dragging = Seen { at_edge: true, button_down: true, ..covered };
        assert_eq!(run(&mut dodge, t, 2000, dragging), None);
        let touched = Seen { at_edge: true, over_strip: true, ..covered };
        assert_eq!(run(&mut dodge, t, 200, touched), Some(false));
        assert_eq!(run(&mut dodge, t, 2000, touched), None, "stays under the pointer");
        assert_eq!(run(&mut dodge, t, 500, covered), Some(true));
        assert_eq!(run(&mut dodge, t, 500, Seen::default()), Some(false));
    }

    #[test]
    fn stays_for_the_menu_and_when_just_asked_for() {
        let (mut dodge, t) = (Dodge::default(), Instant::now());
        let covered = Seen { covered: true, ..Seen::default() };
        assert_eq!(run(&mut dodge, t, 2000, Seen { busy: true, ..covered }), None);
        dodge.hold(t + ASKED_FOR);
        assert_eq!(run(&mut dodge, t, 3000, covered), None);
        assert_eq!(run(&mut dodge, t + ASKED_FOR, 500, covered), Some(true));
    }

    #[test]
    fn the_edge_and_the_strip_on_every_side() {
        for (edge, at, inside) in [
            (Edge::Left, (0.0, 500.0), (40.0, 500.0)),
            (Edge::Right, (1469.6, 500.0), (1430.0, 500.0)),
            (Edge::Top, (700.0, 33.0), (700.0, 70.0)),
            (Edge::Bottom, (700.0, 955.6), (700.0, 920.0)),
        ] {
            assert!(at_edge(SCREEN, edge, at), "{edge:?}");
            assert!(!at_edge(SCREEN, edge, inside), "{edge:?}");
            assert!(over(place(SCREEN, edge, 96.0), inside), "{edge:?}");
            assert!(!over(place(SCREEN, edge, 96.0), (700.0, 500.0)), "{edge:?}");
        }
        // The menu bar above a top strip is not its edge.
        assert!(!at_edge(SCREEN, Edge::Top, (700.0, 10.0)));
    }
}
