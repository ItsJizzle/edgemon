//! The last minute of readings, for the line graphs. Nothing is read while the
//! strip is hidden, so a graph has a gap for that time.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::sensors::Reading;

/// How much time a graph shows.
pub const SPAN: Duration = Duration::from_secs(60);
/// Kept a little longer, so the line still reaches the graph's left edge.
const KEPT: Duration = Duration::from_secs(64);

#[derive(Debug, Default)]
pub struct History {
    /// Oldest first.
    samples: VecDeque<(Instant, Reading)>,
    started: Option<Instant>,
}

impl History {
    pub fn push(&mut self, at: Instant, reading: &Reading) {
        // Graphs never plot the process list.
        self.started.get_or_insert(at);
        let kept = Reading { processes: Vec::new(), apps: Vec::new(), ..reading.clone() };
        self.samples.push_back((at, kept));
        while self.samples.front().is_some_and(|(then, _)| at.duration_since(*then) > KEPT) {
            self.samples.pop_front();
        }
    }

    /// Seconds since the first reading: a steady clock for scrolling.
    pub fn clock(&self, now: Instant) -> f64 {
        self.started.map_or(0.0, |start| now.saturating_duration_since(start).as_secs_f64())
    }

    /// Each reading with its age in seconds, oldest first.
    pub fn samples(&self, now: Instant) -> impl Iterator<Item = (f32, &Reading)> {
        self.samples
            .iter()
            .map(move |(at, reading)| (now.saturating_duration_since(*at).as_secs_f32(), reading))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_about_a_minute() {
        let mut history = History::default();
        let start = Instant::now();
        let secs = |s| start + Duration::from_secs(s);
        for second in 0..200 {
            history.push(secs(second), &Reading::default());
        }
        let ages: Vec<f32> = history.samples(secs(199)).map(|(age, _)| age).collect();
        assert_eq!((ages.len(), ages[0], ages[ages.len() - 1]), (65, 64.0, 0.0));
    }
}
