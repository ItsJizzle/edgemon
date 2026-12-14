//! Line graphs: the shape of the line and how each theme draws it. They scroll
//! all the time, a little behind the present, so the line runs off the right
//! edge without waiting for the next reading.

use std::time::Duration;

use edgemon_core::history::SPAN;
use iced::widget::canvas::{self, gradient, Path, Stroke};
use iced::{Color, Point, Rectangle, Size};

use crate::cards::Style;

/// How far behind the present the right edge is, in seconds: a little over the
/// time between readings, so the next one is known before the line reaches it.
pub const DELAY: f32 = 1.2;
/// Readings further apart than this are not joined.
const BREAK: f32 = 2.5;

#[derive(Debug, Clone, PartialEq)]
pub struct Trace {
    /// Age in seconds and level from 0 to 1, oldest first.
    pub points: Vec<(f32, f32)>,
    /// The main line has a fill under it and a dot at its head.
    pub main: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plot {
    pub traces: Vec<Trace>,
    /// Seconds on a steady clock, so that marks and blocks scroll with the line.
    pub clock: f64,
}

/// Time between frames while readings hold steady, and while a head dot has
/// some way to go. The line only creeps sideways, about a pixel every half
/// second on a narrow strip, so ten frames a second look the same as more.
pub const CALM: Duration = Duration::from_millis(100);
pub const BRISK: Duration = Duration::from_millis(50);

/// Which of the two this plot needs, when it is `tall` points high.
pub fn frame(plot: &Plot, tall: f32) -> Duration {
    // The biggest step between the last few readings of a main line.
    let step = plot
        .traces
        .iter()
        .filter(|trace| trace.main)
        .flat_map(|trace| {
            let newest = &trace.points[trace.points.len().saturating_sub(3)..];
            newest.windows(2).map(|pair| (pair[1].1 - pair[0].1).abs())
        })
        .fold(0.0_f32, f32::max);
    // Over 6 points in a second would move the dot more than 0.6 a frame.
    if step * tall > 6.0 {
        BRISK
    } else {
        CALM
    }
}

/// One Bézier curve: start, two control points, end.
pub type Curve = [Point; 4];

fn across(age: f32, area: Rectangle) -> f32 {
    area.x + area.width * (1.0 - (age - DELAY) / SPAN.as_secs_f32())
}

fn up(level: f32, area: Rectangle) -> f32 {
    area.y + area.height * (1.0 - level.clamp(0.0, 1.0))
}

fn between(a: Point, b: Point, u: f32) -> Point {
    Point::new(a.x + (b.x - a.x) * u, a.y + (b.y - a.y) * u)
}

/// The two halves of a curve cut at `u` along it (de Casteljau).
fn cut([a, b, c, d]: Curve, u: f32) -> (Curve, Curve) {
    let (ab, bc, cd) = (between(a, b, u), between(b, c, u), between(c, d, u));
    let (abc, bcd) = (between(ab, bc, u), between(bc, cd, u));
    let middle = between(abc, bcd, u);
    ([a, ab, abc, middle], [middle, bcd, cd, d])
}

/// A smooth line through the points that never goes above or below them.
fn smooth(points: &[Point]) -> Vec<Curve> {
    let slope = |a: Point, b: Point| (b.y - a.y) / (b.x - a.x).max(0.001);
    let slopes: Vec<f32> = (0..points.len())
        .map(|i| {
            let before = i.checked_sub(1).map(|h| slope(points[h], points[i]));
            let after = points.get(i + 1).map(|next| slope(points[i], *next));
            match (before, after) {
                // Flat at a peak or a dip, else the harmonic mean.
                (Some(a), Some(b)) if a * b <= 0.0 => 0.0,
                (Some(a), Some(b)) => 2.0 * a * b / (a + b),
                (a, b) => a.or(b).unwrap_or(0.0),
            }
        })
        .collect();
    (1..points.len())
        .map(|i| {
            let (a, d) = (points[i - 1], points[i]);
            let third = (d.x - a.x) / 3.0;
            let b = Point::new(a.x + third, a.y + slopes[i - 1] * third);
            let c = Point::new(d.x - third, d.y - slopes[i] * third);
            [a, b, c, d]
        })
        .collect()
}

/// The unbroken runs of a trace as curves in `area`, cut at its two sides.
pub fn curves(points: &[(f32, f32)], area: Rectangle) -> Vec<Vec<Curve>> {
    let (left, right) = (area.x, area.x + area.width);
    points
        .chunk_by(|older, newer| older.0 - newer.0 <= BREAK)
        .filter_map(|run| {
            let points: Vec<Point> =
                run.iter().map(|(age, l)| Point::new(across(*age, area), up(*l, area))).collect();
            let inside: Vec<Curve> = smooth(&points)
                .into_iter()
                .filter(|curve| curve[3].x > left && curve[0].x < right)
                .map(|mut curve| {
                    // Control points sit at thirds, so `u` runs evenly along x.
                    if curve[0].x < left {
                        curve = cut(curve, (left - curve[0].x) / (curve[3].x - curve[0].x)).1;
                    }
                    if curve[3].x > right {
                        curve = cut(curve, (right - curve[0].x) / (curve[3].x - curve[0].x)).0;
                    }
                    curve
                })
                .collect();
            (!inside.is_empty()).then_some(inside)
        })
        .collect()
}

/// The level `age` seconds ago, if there was a reading then.
fn level_at(points: &[(f32, f32)], age: f32) -> Option<f32> {
    points.windows(2).find_map(|pair| {
        let ((old, a), (new, b)) = (pair[0], pair[1]);
        let joined = old - new <= BREAK && age <= old && age >= new;
        joined.then(|| a + (b - a) * (old - age) / (old - new).max(0.001))
    })
}

fn along(path: &mut canvas::path::Builder, run: &[Curve]) {
    for [_, b, c, d] in run {
        path.bezier_curve_to(*b, *c, *d);
    }
}

/// From `arc_from` at the left to `arc_to` at the right, like the dials.
fn sideways(style: &Style, area: Rectangle, alpha: f32) -> gradient::Linear {
    let fade = |color: Color| Color { a: alpha, ..color };
    gradient::Linear::new(Point::new(area.x, area.y), Point::new(area.x + area.width, area.y))
        .add_stop(0.0, fade(style.arc_from))
        .add_stop(1.0, fade(style.arc_to))
}

pub fn draw(frame: &mut canvas::Frame, style: &Style, area: Rectangle, plot: &Plot, k: f32) {
    if area.width < 4.0 || area.height < 4.0 {
        return;
    }
    if style.segments > 0 {
        blocks(frame, style, area, plot, k);
        return;
    }
    // Faint rules at the bottom, middle and top, in the dials' track colour.
    for (level, alpha) in [(0.0, 1.0), (0.5, 0.55), (1.0, 0.55)] {
        let y = up(level, area);
        let rule = Path::line(Point::new(area.x, y), Point::new(area.x + area.width, y));
        let color = Color { a: alpha, ..style.track };
        frame.stroke(&rule, Stroke::default().with_width(1.0).with_color(color));
    }
    if style.cyber {
        ticks(frame, style, area, plot.clock, k);
    }

    let width = (2.0 * k * style.arc_width).max(1.0);
    let cap = if style.round_ends { canvas::LineCap::Round } else { canvas::LineCap::Butt };
    let line = |width: f32| {
        Stroke::default().with_width(width).with_line_cap(cap).with_line_join(canvas::LineJoin::Round)
    };
    for trace in &plot.traces {
        let runs = curves(&trace.points, area);
        for run in &runs {
            let (start, end) = (run[0][0], run[run.len() - 1][3]);
            let path = Path::new(|path| {
                path.move_to(start);
                along(path, run);
            });
            if !trace.main {
                frame.stroke(&path, line(width * 0.7).with_color(style.dim));
                continue;
            }
            let under = Path::new(|path| {
                path.move_to(Point::new(start.x, area.y + area.height));
                path.line_to(start);
                along(path, run);
                path.line_to(Point::new(end.x, area.y + area.height));
                path.close();
            });
            let top = Point::new(area.x, area.y);
            let fill = gradient::Linear::new(top, Point::new(area.x, area.y + area.height))
                .add_stop(0.0, Color { a: 0.34, ..style.arc_to })
                .add_stop(1.0, Color { a: 0.02, ..style.arc_from });
            frame.fill(&under, fill);
            if style.glow > 0.0 {
                // A wide faint line underneath gives the glow.
                let mut glow = line(width * 3.0);
                glow.style = canvas::Gradient::Linear(sideways(style, area, style.glow)).into();
                frame.stroke(&path, glow);
            }
            let mut stroke = line(width);
            stroke.style = canvas::Gradient::Linear(sideways(style, area, 1.0)).into();
            frame.stroke(&path, stroke);
        }
        // The dot at the head, while the line reaches the edge.
        let head = runs.last().map(|run| run[run.len() - 1][3]);
        if let Some(head) = head.filter(|p| trace.main && p.x >= area.x + area.width - 0.5) {
            if style.glow > 0.0 {
                let halo = Color { a: style.glow, ..style.arc_to };
                frame.fill(&Path::circle(head, width * 2.6), halo);
            }
            frame.fill(&Path::circle(head, width * 1.35), style.arc_to);
            frame.fill(&Path::circle(head, width * 0.6), style.text);
        }
    }
}

/// Cyberpunk's tick marks, under the plot and scrolling with it.
fn ticks(frame: &mut canvas::Frame, style: &Style, area: Rectangle, clock: f64, k: f32) {
    const EVERY: f64 = 5.0;
    let newest = clock - f64::from(DELAY);
    let mut mark = (newest / EVERY).floor();
    loop {
        let age = (clock - mark * EVERY) as f32;
        let x = across(age, area);
        if x < area.x {
            break;
        }
        let major = (mark as i64).rem_euclid(3) == 0;
        let long = if major { 4.0 * k } else { 2.0 * k };
        let base = area.y + area.height;
        let path = Path::line(Point::new(x, base), Point::new(x, base - long));
        let color = if major { style.border } else { style.dim };
        frame.stroke(&path, Stroke::default().with_width(1.0).with_color(color));
        mark -= 1.0;
    }
}

/// The segmented themes: a meter made of small blocks that scrolls.
fn blocks(frame: &mut canvas::Frame, style: &Style, area: Rectangle, plot: &Plot, k: f32) {
    let Some(trace) = plot.traces.iter().find(|trace| trace.main) else { return };
    let columns = (area.width / (4.5 * k)).floor().clamp(8.0, 48.0);
    let each = f64::from(SPAN.as_secs_f32() / columns);
    let wide = area.width / columns;
    let rows = (area.height / (4.0 * k)).floor().clamp(4.0, 16.0) as u32;
    let tall = area.height / rows as f32;
    let (left, right) = (area.x, area.x + area.width);

    let newest = ((plot.clock - f64::from(DELAY)) / each).floor() + 1.0;
    for n in 0..=columns as u32 + 1 {
        // Each column covers a fixed stretch of time and moves left with it.
        let start = (newest - f64::from(n)) * each;
        let x = across((plot.clock - start) as f32, area);
        let (from, to) = (x.max(left), (x + wide - 1.0 * k).min(right));
        if to - from < 0.5 {
            continue;
        }
        let age = (plot.clock - start - each / 2.0).max(f64::from(DELAY)) as f32;
        let Some(level) = level_at(&trace.points, age) else { continue };
        let lit = (level.clamp(0.0, 1.0) * rows as f32).round() as u32;
        let share = ((from - left) / area.width).clamp(0.0, 1.0);
        for row in 0..rows {
            let y = area.y + area.height - tall * (row + 1) as f32;
            let color = if row < lit { style.blend(share) } else { style.track };
            frame.fill_rectangle(
                Point::new(from, y + 1.0 * k),
                Size::new(to - from, (tall - 1.0 * k).max(1.0)),
                color,
            );
        }
    }
    // The other traces are marks at their height, one for each column.
    for other in plot.traces.iter().filter(|trace| !trace.main) {
        for run in curves(&other.points, area) {
            let path = Path::new(|path| {
                path.move_to(run[0][0]);
                along(path, &run);
            });
            frame.stroke(&path, Stroke::default().with_width(1.0 * k).with_color(style.dim));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rectangle = Rectangle { x: 10.0, y: 20.0, width: 60.0, height: 40.0 };

    /// A reading a second for `seconds`, the newest `age` old.
    fn every_second(seconds: u32, age: f32, level: impl Fn(u32) -> f32) -> Vec<(f32, f32)> {
        (0..seconds).map(|i| (age + (seconds - 1 - i) as f32, level(i))).collect()
    }

    #[test]
    fn the_line_fills_the_graph_from_edge_to_edge() {
        let points = every_second(70, 0.4, |i| (i % 2) as f32);
        let runs = curves(&points, AREA);
        assert_eq!(runs.len(), 1);
        let (start, end) = (runs[0][0][0], runs[0][runs[0].len() - 1][3]);
        assert!((start.x - 10.0).abs() < 0.01 && (end.x - 70.0).abs() < 0.01, "{start:?} {end:?}");
    }

    #[test]
    fn the_curve_never_goes_past_its_readings() {
        let points = every_second(30, 0.0, |i| if i % 7 < 3 { 1.0 } else { 0.0 });
        for curve in curves(&points, AREA).concat() {
            for point in curve {
                assert!(point.y >= 19.99 && point.y <= 60.01, "{point:?}");
            }
        }
    }

    #[test]
    fn a_time_with_no_readings_is_a_gap() {
        let mut points = every_second(10, 40.0, |_| 0.5);
        points.extend(every_second(10, 0.0, |_| 0.5));
        assert_eq!(curves(&points, AREA).len(), 2);
        assert_eq!(level_at(&points, 25.0), None);
        assert_eq!(level_at(&points, 3.5), Some(0.5));
    }

    #[test]
    fn frames_come_faster_only_when_the_head_has_far_to_go() {
        let plot = |points| Plot { traces: vec![Trace { points, main: true }], clock: 0.0 };
        assert_eq!(frame(&plot(every_second(10, 0.0, |i| 0.5 + 0.02 * (i % 2) as f32)), 48.0), CALM);
        assert_eq!(frame(&plot(every_second(10, 0.0, |i| (i % 2) as f32)), 48.0), BRISK);
        // An old jump that has passed the head does not count.
        assert_eq!(frame(&plot(every_second(10, 0.0, |i| f32::from(i > 3))), 48.0), CALM);
        assert_eq!(frame(&plot(Vec::new()), 48.0), CALM);
    }

    #[test]
    fn one_reading_is_not_yet_a_line() {
        assert!(curves(&[(0.0, 0.5)], AREA).is_empty());
        assert!(curves(&[], AREA).is_empty());
    }
}
