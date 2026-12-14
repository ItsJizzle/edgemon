//! Faint pictures behind the cards, one for each theme that asks. All drawn
//! here from simple shapes: nothing is copied from anywhere.
//!
//! A picture is painted once for a size and kept, so a graph scrolling over it
//! only costs copying the part that changed.

use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

use iced::widget::image::Handle;
use iced::widget::{image, responsive, stack};
use iced::{ContentFit, Element, Length, Size};
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, Path, PathBuilder,
    Pixmap, Point, RadialGradient, Rect, SpreadMode, Stroke, Transform,
};

use crate::cards::Style;

/// The artworks there are; a theme file names one of these.
#[cfg(test)]
pub const NAMES: [&str; 10] = [
    "crimson", "sakura", "arc", "scanner", "samurai", "lava", "synthwave", "aurora", "rain", "deep",
];

/// Painted pixels for each point, so it stays sharp on a dense screen.
const SHARP: f32 = 2.0;
/// The biggest size shapes are drawn to, so a wide menu page does not blow them
/// up to several times what they are on the strip.
const LARGEST: f32 = 130.0;
/// Pictures kept before starting over; a strip and its menu need only a few.
const KEPT: usize = 24;

/// What is shown behind `content`: the theme's picture, if it has one.
pub fn behind<'a, M: 'a>(look: &Style, content: Element<'a, M>) -> Element<'a, M> {
    if look.art.is_empty() {
        return content;
    }
    stack![picture(look, 1.0), content].into()
}

/// The same, fainter, for a menu page: there it is words that get read.
pub fn behind_menu<'a, M: 'a>(look: &Style, content: Element<'a, M>) -> Element<'a, M> {
    if look.art.is_empty() {
        return content;
    }
    stack![picture(look, 0.55), content].into()
}

/// The theme's picture, filling whatever room it is given.
fn picture<'a, M: 'a>(look: &Style, strength: f32) -> Element<'a, M> {
    let look = Colours::of(look);
    responsive(move |size| match handle(&look, size) {
        Some(handle) => image(handle)
            .width(Length::Fill)
            .height(Length::Fill)
            .content_fit(ContentFit::Fill)
            .opacity(strength)
            .into(),
        None => iced::widget::Space::new().into(),
    })
    .into()
}

/// What a picture is painted from: the theme's name for it and its colours.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Colours {
    art: String,
    /// The dial's two colours and the lettering.
    from: [u8; 3],
    to: [u8; 3],
    text: [u8; 3],
}

impl Colours {
    fn of(style: &Style) -> Self {
        let rgb = |colour: iced::Color| {
            let [r, g, b, _] = colour.into_rgba8();
            [r, g, b]
        };
        Self {
            art: style.art.clone(),
            from: rgb(style.arc_from),
            to: rgb(style.arc_to),
            text: rgb(style.text),
        }
    }
}

fn handle(look: &Colours, size: Size) -> Option<Handle> {
    thread_local! {
        static DRAWN: RefCell<HashMap<(Colours, u32, u32), Handle>> = RefCell::default();
    }
    let (width, height) = (size.width.round() as u32, size.height.round() as u32);
    if width == 0 || height == 0 || width > 4000 || height > 4000 {
        return None;
    }
    let key = (look.clone(), width, height);
    DRAWN.with_borrow_mut(|drawn| {
        if let Some(handle) = drawn.get(&key) {
            return Some(handle.clone());
        }
        let (wide, tall, pixels) = paint(look, width as f32, height as f32)?;
        let handle = Handle::from_rgba(wide, tall, pixels);
        if drawn.len() >= KEPT {
            drawn.clear();
        }
        drawn.insert(key, handle.clone());
        Some(handle)
    })
}

/// The picture's pixels, not yet multiplied by their own see-through-ness,
/// which is how the drawing library wants them.
fn paint(look: &Colours, width: f32, height: f32) -> Option<(u32, u32, Vec<u8>)> {
    let pixmap = Pixmap::new((width * SHARP) as u32, (height * SHARP) as u32)?;
    let mut brush = Brush { pixmap, width, height, unit: width.min(height).min(LARGEST), seed: 0x2545_f491 };
    let [from, to, text] = [look.from, look.to, look.text];
    match look.art.as_str() {
        "crimson" => brush.crimson(to, text),
        "sakura" => brush.sakura(from, to),
        "arc" => brush.arc(from, to),
        "scanner" => brush.scanner(from),
        "samurai" => brush.samurai(from, to),
        "lava" => brush.lava(from, to),
        "synthwave" => brush.synthwave(from, to),
        "aurora" => brush.aurora(from, to, text),
        "rain" => brush.rain(from, to),
        "deep" => brush.deep(from, to),
        _ => return None,
    }
    let pixels = brush
        .pixmap
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let c = pixel.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    Some((brush.pixmap.width(), brush.pixmap.height(), pixels))
}

/// A canvas in points, with chance that comes out the same every time.
struct Brush {
    pixmap: Pixmap,
    width: f32,
    height: f32,
    /// The shorter side, up to `LARGEST`, which shapes are sized by.
    unit: f32,
    seed: u32,
}

fn colour([r, g, b]: [u8; 3], alpha: f32) -> Color {
    Color::from_rgba8(r, g, b, (alpha.clamp(0.0, 1.0) * 255.0) as u8)
}

fn solid(shade: Color) -> Paint<'static> {
    let mut paint = Paint { anti_alias: true, ..Paint::default() };
    paint.set_color(shade);
    paint
}

/// A closed shape through these points.
fn shape(points: &[(f32, f32)]) -> Option<Path> {
    let mut path = PathBuilder::new();
    let (first, rest) = points.split_first()?;
    path.move_to(first.0, first.1);
    for point in rest {
        path.line_to(point.0, point.1);
    }
    path.close();
    path.finish()
}

fn line(points: &[(f32, f32)]) -> Option<Path> {
    let mut path = PathBuilder::new();
    let (first, rest) = points.split_first()?;
    path.move_to(first.0, first.1);
    for point in rest {
        path.line_to(point.0, point.1);
    }
    path.finish()
}

impl Brush {
    /// 0 to 1.
    fn chance(&mut self) -> f32 {
        // xorshift: plenty for scattering petals.
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        (self.seed % 10_000) as f32 / 10_000.0
    }

    fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.chance()
    }

    /// How many of something, spread over an area, one for so many square units.
    fn many(&self, each: f32) -> usize {
        ((self.width * self.height) / (self.unit * self.unit * each)).ceil() as usize
    }

    fn scale() -> Transform {
        Transform::from_scale(SHARP, SHARP)
    }

    fn fill(&mut self, path: Option<Path>, paint: &Paint) {
        if let Some(path) = path {
            self.pixmap.fill_path(&path, paint, FillRule::Winding, Self::scale(), None);
        }
    }

    fn stroke(&mut self, path: Option<Path>, shade: Color, width: f32) {
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        if let Some(path) = path {
            self.pixmap.stroke_path(&path, &solid(shade), &stroke, Self::scale(), None);
        }
    }

    fn disc(&mut self, x: f32, y: f32, radius: f32, shade: Color) {
        self.fill(PathBuilder::from_circle(x, y, radius), &solid(shade));
    }

    fn ring(&mut self, x: f32, y: f32, radius: f32, width: f32, shade: Color) {
        self.stroke(PathBuilder::from_circle(x, y, radius), shade, width);
    }

    /// A soft patch of light.
    fn glow(&mut self, x: f32, y: f32, radius: f32, hue: [u8; 3], alpha: f32) {
        let shader = RadialGradient::new(
            Point::from_xy(x, y),
            Point::from_xy(x, y),
            radius,
            vec![
                GradientStop::new(0.0, colour(hue, alpha)),
                GradientStop::new(1.0, colour(hue, 0.0)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        );
        if let Some(shader) = shader {
            let paint = Paint { shader, anti_alias: true, ..Paint::default() };
            self.fill(PathBuilder::from_circle(x, y, radius), &paint);
        }
    }

    /// A shape shaded from one point to another.
    fn shaded(
        &mut self,
        path: Option<Path>,
        from: (f32, f32),
        to: (f32, f32),
        stops: &[(f32, [u8; 3], f32)],
    ) {
        let stops = stops
            .iter()
            .map(|&(at, hue, alpha)| GradientStop::new(at, colour(hue, alpha)))
            .collect();
        let shader = LinearGradient::new(
            Point::from_xy(from.0, from.1),
            Point::from_xy(to.0, to.1),
            stops,
            SpreadMode::Pad,
            Transform::identity(),
        );
        if let Some(shader) = shader {
            self.fill(path, &Paint { shader, anti_alias: true, ..Paint::default() });
        }
    }

    fn whole(&self) -> Option<Path> {
        Rect::from_xywh(0.0, 0.0, self.width, self.height).map(PathBuilder::from_rect)
    }

    /// Paint running down from the top, spatters, and two pale slashes.
    fn crimson(&mut self, red: [u8; 3], white: [u8; 3]) {
        let (w, h, u) = (self.width, self.height, self.unit);
        let step = u * 0.14;
        let mut drips = vec![(0.0, 0.0), (w, 0.0), (w, u * 0.10)];
        let mut x = w;
        while x > 0.0 {
            let long = self.chance();
            let drop = u * (0.10 + if long > 0.75 { long * 0.9 } else { long * 0.2 });
            let wide = step * self.between(0.5, 0.8);
            drips.extend([
                (x, u * 0.09),
                (x - step * 0.15, u * 0.11),
                (x - step * 0.2, drop),
                (x - step * 0.2 - wide * 0.25, drop + wide * 0.35),
                (x - step * 0.2 - wide * 0.55, drop + wide * 0.35),
                (x - step * 0.2 - wide * 0.8, drop),
                (x - step * 0.95, u * 0.10),
            ]);
            x -= step * self.between(1.0, 1.7);
        }
        drips.push((0.0, u * 0.10));
        self.fill(shape(&drips), &solid(colour(red, 0.42)));
        for _ in 0..self.many(0.09) {
            let (x, y) = (self.chance() * w, self.chance() * h);
            let size = u * 0.004 + u * 0.022 * self.chance().powi(3);
            self.disc(x, y, size, colour(red, 0.45));
        }
        for (at, thick) in [(0.62, 0.20), (0.90, 0.05)] {
            let y = h * at;
            let rise = (w * 0.45).min(h * 0.2);
            let slash = [
                (0.0, y + rise),
                (w, y - rise),
                (w, y - rise + u * thick),
                (0.0, y + rise + u * thick * 0.3),
            ];
            self.fill(shape(&slash), &solid(colour(white, 0.07)));
        }
    }

    /// Blossom on two branches, and petals on the wind.
    fn sakura(&mut self, pale: [u8; 3], pink: [u8; 3]) {
        let (w, h, u) = (self.width, self.height, self.unit);
        const BARK: [u8; 3] = [0x8a, 0x55, 0x52];
        let branches = [
            (w, u * 0.05, -1.0, 0.55),
            (0.0, h - u * 0.55, 1.0, -0.25),
        ];
        for (x, y, way, fall) in branches {
            let reach = u * 1.0;
            let points: Vec<(f32, f32)> = (0..=6)
                .map(|n| {
                    let t = n as f32 / 6.0;
                    let bend = (t * PI).sin() * u * 0.12;
                    (x + way * reach * t * 0.85, y + reach * t * fall + bend)
                })
                .collect();
            for (n, pair) in points.windows(2).enumerate() {
                let thick = u * 0.045 * (1.0 - n as f32 / 7.0);
                self.stroke(line(pair), colour(BARK, 0.55), thick);
            }
            for (n, &(px, py)) in points.iter().enumerate().skip(1) {
                for _ in 0..3 {
                    let bx = px + self.between(-0.11, 0.11) * u;
                    let by = py + self.between(-0.13, 0.13) * u;
                    let size = u * self.between(0.035, 0.085) * (1.0 - n as f32 * 0.05);
                    self.blossom(bx, by, size, pale, pink);
                }
            }
        }
        for _ in 0..self.many(0.22) {
            let (x, y) = (self.chance() * w, self.chance() * h);
            let size = u * self.between(0.018, 0.042);
            let turn = self.chance() * TAU;
            self.petal(x, y, size, turn, colour(pink, 0.38));
        }
    }

    fn petal(&mut self, x: f32, y: f32, size: f32, turn: f32, shade: Color) {
        // A pointed leaf with a notch at the tip.
        let at = |along: f32, across: f32| {
            let (sin, cos) = turn.sin_cos();
            (x + (along * cos - across * sin) * size, y + (along * sin + across * cos) * size)
        };
        let mut path = PathBuilder::new();
        let start = at(0.0, 0.0);
        path.move_to(start.0, start.1);
        let (a, b, tip) = (at(0.5, -0.85), at(1.5, -0.7), at(1.45, -0.18));
        path.cubic_to(a.0, a.1, b.0, b.1, tip.0, tip.1);
        let notch = at(1.2, 0.0);
        path.line_to(notch.0, notch.1);
        let (tip, b, a) = (at(1.45, 0.18), at(1.5, 0.7), at(0.5, 0.85));
        path.line_to(tip.0, tip.1);
        path.cubic_to(b.0, b.1, a.0, a.1, start.0, start.1);
        path.close();
        self.fill(path.finish(), &solid(shade));
    }

    fn blossom(&mut self, x: f32, y: f32, size: f32, pale: [u8; 3], pink: [u8; 3]) {
        let turn = self.chance() * TAU;
        for n in 0..5 {
            let angle = turn + n as f32 * TAU / 5.0;
            self.petal(x, y, size * 0.72, angle, colour(pale, 0.45));
        }
        self.disc(x, y, size * 0.2, colour(pink, 0.8));
    }

    /// A head-up display: honeycomb, rings and ticks.
    fn arc(&mut self, blue: [u8; 3], pale: [u8; 3]) {
        let (w, h, u) = (self.width, self.height, self.unit);
        let cell = u * 0.14;
        let (across, down) = (cell * 1.732, cell * 1.5);
        for row in 0..=(h / down) as usize + 1 {
            for column in 0..=(w / across) as usize + 1 {
                let x = column as f32 * across + if row % 2 == 1 { across / 2.0 } else { 0.0 };
                let y = row as f32 * down;
                let corners: Vec<(f32, f32)> = (0..6)
                    .map(|n| {
                        let angle = PI / 6.0 + n as f32 * PI / 3.0;
                        (x + cell * angle.cos(), y + cell * angle.sin())
                    })
                    .collect();
                self.stroke(shape(&corners), colour(blue, 0.075), u * 0.006);
            }
        }
        let centres = if h >= w {
            [(w * 0.95, h * 0.14), (w * 0.05, h * 0.82)]
        } else {
            [(w * 0.12, h * 0.95), (w * 0.86, h * 0.05)]
        };
        for (x, y) in centres {
            self.glow(x, y, u * 0.8, blue, 0.20);
            for (radius, width, alpha) in [(0.28, 0.035, 0.35), (0.44, 0.008, 0.45), (0.72, 0.006, 0.3)] {
                self.ring(x, y, u * radius, u * width, colour(blue, alpha));
            }
            // Broken rings, and ticks around them.
            for (radius, start, sweep) in [(0.36, 0.3, 1.7), (0.36, 3.4, 1.1), (0.58, 1.9, 2.2), (0.58, 5.0, 0.8)] {
                self.stroke(arc(x, y, u * radius, start, sweep), colour(pale, 0.35), u * 0.03);
            }
            for n in 0..48 {
                let angle = n as f32 * TAU / 48.0;
                let inner = u * if n % 4 == 0 { 0.62 } else { 0.66 };
                let ends = [
                    (x + inner * angle.cos(), y + inner * angle.sin()),
                    (x + u * 0.70 * angle.cos(), y + u * 0.70 * angle.sin()),
                ];
                self.stroke(line(&ends), colour(pale, 0.3), u * 0.008);
            }
        }
    }

    /// Lines across the dark, and a row of red lamps caught mid-sweep.
    fn scanner(&mut self, red: [u8; 3]) {
        let (w, h, u) = (self.width, self.height, self.unit);
        let mut y = 0.0;
        while y < h {
            self.stroke(line(&[(0.0, y), (w, y)]), colour(red, 0.07), 1.0);
            y += 5.0;
        }
        let rows = [(u * 0.16, 0.34), (h - u * 0.16, 0.66)];
        let lamps = ((w / (u * 0.13)) as usize).clamp(7, 26);
        for (y, bright) in rows {
            let each = w / lamps as f32;
            for n in 0..lamps {
                let x = (n as f32 + 0.5) * each;
                let far = ((n as f32 + 0.5) / lamps as f32 - bright).abs();
                let lit = (-far * far * 28.0).exp();
                if lit > 0.3 {
                    self.glow(x, y, u * 0.2 * lit, red, 0.45 * lit);
                }
                let lamp = Rect::from_xywh(x - each * 0.36, y - u * 0.025, each * 0.72, u * 0.05);
                self.fill(lamp.map(PathBuilder::from_rect), &solid(colour(red, 0.14 + 0.66 * lit)));
            }
        }
        self.glow(w / 2.0, h + u * 0.2, u * 1.1, red, 0.16);
    }

    /// A red sun, ink mountains and a gate.
    fn samurai(&mut self, gold: [u8; 3], vermilion: [u8; 3]) {
        let (w, h, u) = (self.width, self.height, self.unit);
        const INK: [u8; 3] = [0x4a, 0x40, 0x3a];
        let (sx, sy) = if h >= w { (w * 0.62, u * 0.55) } else { (w * 0.82, h * 0.42) };
        self.glow(sx, sy, u * 0.75, vermilion, 0.20);
        self.disc(sx, sy, u * 0.36, colour(vermilion, 0.42));
        // Bands of cloud across the sun.
        for (dy, long) in [(0.08, 0.9), (0.22, 0.6)] {
            let y = sy + u * dy;
            self.stroke(line(&[(sx - u * long * 0.6, y), (sx + u * long * 0.3, y)]), colour(gold, 0.22), u * 0.025);
        }
        // Kept low where there is little height, as in a top strip.
        let peak = u.min(h * 0.65);
        let ranges = [(0.95, 0.15, 0.55), (0.62, 0.26, 0.5), (0.30, 0.38, 0.45)];
        for (tall, shade, spread) in ranges {
            let mut points = vec![(0.0, h)];
            let mut x = -u * self.between(0.0, 0.5);
            while x < w + u * spread {
                points.push((x, h - peak * tall * self.between(0.25, 0.55)));
                x += u * spread * self.between(0.7, 1.2);
                points.push((x, h - peak * tall * self.between(0.65, 1.0)));
                x += u * spread * self.between(0.7, 1.2);
            }
            points.push((w, h));
            self.fill(shape(&points), &solid(colour(INK, shade)));
        }
        let (gx, foot) = (if h >= w { w * 0.30 } else { w * 0.18 }, h - u * 0.06);
        let tall = u * 0.42;
        let red = colour(vermilion, 0.6);
        for side in [-1.0, 1.0] {
            let x = gx + side * tall * 0.34;
            self.stroke(line(&[(x, foot), (x - side * tall * 0.04, foot - tall * 0.86)]), red, tall * 0.075);
        }
        self.stroke(line(&[(gx - tall * 0.44, foot - tall * 0.66), (gx + tall * 0.44, foot - tall * 0.66)]), red, tall * 0.06);
        // The top beam curves up at its ends.
        let mut beam = PathBuilder::new();
        beam.move_to(gx - tall * 0.56, foot - tall * 0.94);
        beam.quad_to(gx, foot - tall * 0.84, gx + tall * 0.56, foot - tall * 0.94);
        self.stroke(beam.finish(), red, tall * 0.10);
    }

    /// Cracked rock with the melt showing through, and sparks rising.
    fn lava(&mut self, yellow: [u8; 3], orange: [u8; 3]) {
        let (w, h, u) = (self.width, self.height, self.unit);
        let pool = self.whole();
        self.shaded(pool, (0.0, h - u * 1.1), (0.0, h), &[(0.0, orange, 0.0), (1.0, orange, 0.36)]);
        for _ in 0..self.many(0.34) {
            let mut x = self.chance() * w;
            // More of the cracks low down, towards the heat.
            let mut y = h * self.chance().sqrt();
            let low = y / h;
            let mut angle = self.chance() * TAU;
            let mut crack = vec![(x, y)];
            for _ in 0..5 {
                angle += self.between(-0.9, 0.9);
                let step = u * self.between(0.06, 0.15);
                x += step * angle.cos();
                y += step * angle.sin();
                crack.push((x, y));
            }
            self.stroke(line(&crack), colour(orange, 0.05 + 0.17 * low), u * 0.05);
            self.stroke(line(&crack), colour(orange, 0.15 + 0.45 * low), u * 0.014);
            self.stroke(line(&crack), colour(yellow, 0.10 + 0.45 * low), u * 0.005);
        }
        for _ in 0..self.many(0.14) {
            let (x, y) = (self.chance() * w, h * self.chance().sqrt());
            let size = u * self.between(0.004, 0.014);
            self.disc(x, y, size, colour(yellow, 0.55 * y / h));
        }
        self.glow(w / 2.0, h + u * 0.3, u * 1.0, yellow, 0.3);
    }

    /// A striped sunset over a grid running to the horizon.
    fn synthwave(&mut self, magenta: [u8; 3], amber: [u8; 3]) {
        let (w, h, u) = (self.width, self.height, self.unit);
        const CYAN: [u8; 3] = [0x3a, 0xd8, 0xff];
        for _ in 0..self.many(0.12) {
            let (x, y) = (self.chance() * w, self.chance() * h * 0.6);
            self.disc(x, y, u * 0.005, colour(CYAN, 0.45));
        }
        let floor = u * if h >= w { 0.9 } else { 0.42 };
        let horizon = h - floor;
        let radius = (u * 0.42).min(horizon * 0.9);
        let (sx, sy) = (if h >= w { w / 2.0 } else { w * 0.78 }, horizon - radius * 0.25);
        self.glow(sx, sy, radius * 2.0, magenta, 0.20);
        // The sun, cut into stripes that widen towards the horizon.
        let mut top = sy - radius;
        let mut gap: f32 = 0.0;
        while top < horizon {
            let tall = (radius * 0.16 - gap).max(radius * 0.05);
            let half = |y: f32| (radius * radius - (y - sy) * (y - sy)).max(0.0).sqrt();
            let bottom = (top + tall).min(horizon).min(sy + radius);
            if bottom > top {
                let band = [
                    (sx - half(top), top),
                    (sx + half(top), top),
                    (sx + half(bottom), bottom),
                    (sx - half(bottom), bottom),
                ];
                self.shaded(shape(&band), (0.0, sy - radius), (0.0, sy + radius), &[(0.0, amber, 0.55), (1.0, magenta, 0.5)]);
            }
            top += tall + gap;
            gap += radius * 0.018;
        }
        self.stroke(line(&[(0.0, horizon), (w, horizon)]), colour(CYAN, 0.55), u * 0.012);
        let spread = if h >= w { 0.22 } else { 0.35 };
        let lines = (w / (u * spread)) as i32 / 2 + 6;
        for n in -lines..=lines {
            let far = n as f32 * u * spread * 0.25;
            let near = n as f32 * u * spread * 1.6;
            self.stroke(line(&[(w / 2.0 + far, horizon), (w / 2.0 + near, h)]), colour(magenta, 0.35), u * 0.008);
        }
        let mut step = floor * 0.04;
        let mut y = horizon + step;
        while y < h {
            self.stroke(line(&[(0.0, y), (w, y)]), colour(magenta, 0.35), u * 0.008);
            step *= 1.45;
            y += step;
        }
    }

    /// Curtains of light over snow.
    fn aurora(&mut self, green: [u8; 3], violet: [u8; 3], white: [u8; 3]) {
        let (w, h, u) = (self.width, self.height, self.unit);
        for _ in 0..self.many(0.08) {
            let (x, y) = (self.chance() * w, self.chance() * h);
            let size = u * self.between(0.003, 0.009);
            self.disc(x, y, size, colour(white, 0.4));
        }
        let curtains = if h >= w {
            vec![(0.0, 0.55, green, 0.0), (0.22, 0.45, violet, 2.0), (0.45, 0.62, green, 4.0)]
        } else {
            vec![(0.0, 1.0, green, 0.0), (0.08, 0.95, violet, 2.0), (0.02, 1.0, green, 4.0)]
        };
        for (top, long, hue, phase) in curtains {
            // Upright strands whose foot waves.
            let strand = u * 0.035;
            let mut x = 0.0;
            while x < w {
                let wave = (x / u * 2.6 + phase).sin() * 0.5 + (x / u * 5.3 + phase * 2.0).sin() * 0.25;
                let head = h * top + u * wave * 0.35;
                let foot = head + (h * long).min(u * 2.6) * (0.75 + 0.25 * self.chance());
                let strip = Rect::from_xywh(x, head, strand * 1.05, (foot - head).max(1.0));
                self.shaded(
                    strip.map(PathBuilder::from_rect),
                    (0.0, head),
                    (0.0, foot),
                    &[(0.0, hue, 0.0), (0.7, hue, 0.13 + 0.06 * wave), (1.0, hue, 0.0)],
                );
                x += strand;
            }
        }
        for (tall, alpha) in [(0.34, 0.10), (0.18, 0.18)] {
            let mut hill = vec![(0.0, h)];
            let mut x = 0.0;
            while x < w + u * 0.3 {
                hill.push((x, h - u * tall * self.between(0.4, 1.0)));
                x += u * 0.28;
            }
            hill.push((w, h));
            self.fill(shape(&hill), &solid(colour(white, alpha)));
        }
    }

    /// Columns of falling marks, bright at the head.
    fn rain(&mut self, green: [u8; 3], lime: [u8; 3]) {
        let (w, h, u) = (self.width, self.height, self.unit);
        let mark = u * 0.055;
        let mut x = mark * 0.5;
        while x < w {
            let mut y = -self.between(0.0, 1.0) * u;
            while y < h {
                let long = self.between(5.0, 16.0) as usize;
                for n in 0..long {
                    let fade = (n + 1) as f32 / long as f32;
                    let head = n + 1 == long;
                    let (hue, alpha) = if head { (lime, 0.75) } else { (green, 0.04 + 0.34 * fade * fade) };
                    self.mark(x, y + n as f32 * mark * 1.25, mark, colour(hue, alpha));
                }
                y += long as f32 * mark * 1.25 + self.between(0.2, 1.2) * u;
            }
            x += mark * 1.9;
        }
    }

    /// A made-up letter: a few strokes on a small grid.
    fn mark(&mut self, x: f32, y: f32, size: f32, shade: Color) {
        for _ in 0..3 {
            let point = |chance: &mut Self| {
                let column = (chance.chance() * 3.0).floor() / 2.0;
                let row = (chance.chance() * 3.0).floor() / 2.0;
                (x + column * size * 0.7, y + row * size)
            };
            let ends = [point(self), point(self)];
            self.stroke(line(&ends), shade, size * 0.14);
        }
    }

    /// Light from above, bubbles going up and weed on the floor.
    fn deep(&mut self, teal: [u8; 3], blue: [u8; 3]) {
        let (w, h, u) = (self.width, self.height, self.unit);
        let shafts = (w / (u * 0.6)).ceil() as usize + 2;
        for n in 0..shafts {
            let x = (n as f32 - 0.5) * u * 0.62 + self.between(-0.1, 0.1) * u;
            let (wide, lean) = (u * self.between(0.07, 0.18), u * self.between(0.35, 0.65));
            let long = h.min(u * 3.2) * self.between(0.6, 1.0);
            let shaft = [(x, 0.0), (x + wide, 0.0), (x + wide * 2.4 + lean, long), (x + lean, long)];
            self.shaded(shape(&shaft), (x, 0.0), (x + lean, long), &[(0.0, teal, 0.22), (1.0, teal, 0.0)]);
        }
        for _ in 0..self.many(0.3) {
            let (x, y) = (self.chance() * w, self.chance() * h);
            let size = u * (0.01 + 0.045 * self.chance().powi(2));
            self.ring(x, y, size, u * 0.007, colour(blue, 0.45));
            self.disc(x - size * 0.35, y - size * 0.35, size * 0.18, colour(teal, 0.55));
        }
        let fronds = (w / (u * 0.13)) as usize + 1;
        for n in 0..fronds {
            let x = n as f32 * u * 0.14 + self.between(-0.05, 0.05) * u;
            let tall = u * self.between(0.18, 0.75) * if h >= w { 1.0 } else { 0.55 };
            let phase = self.chance() * TAU;
            let points: Vec<(f32, f32)> = (0..=8)
                .map(|step| {
                    let t = step as f32 / 8.0;
                    (x + (t * 5.0 + phase).sin() * u * 0.05 * t, h - tall * t)
                })
                .collect();
            self.stroke(line(&points), colour(teal, 0.26), u * 0.028);
        }
    }
}

/// Part of a circle, from `start` radians round through `sweep`.
fn arc(x: f32, y: f32, radius: f32, start: f32, sweep: f32) -> Option<Path> {
    let points: Vec<(f32, f32)> = (0..=24)
        .map(|n| {
            let angle = start + sweep * n as f32 / 24.0;
            (x + radius * angle.cos(), y + radius * angle.sin())
        })
        .collect();
    line(&points)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colours(art: &str) -> Colours {
        Colours { art: art.into(), from: [200, 60, 60], to: [60, 200, 90], text: [240, 240, 240] }
    }

    #[test]
    fn every_artwork_paints_something_faint_at_any_shape() {
        for name in NAMES {
            for (w, h) in [(96.0, 873.0), (1470.0, 72.0), (320.0, 600.0), (140.0, 104.0)] {
                let (wide, tall, pixels) = paint(&colours(name), w, h).expect(name);
                assert_eq!((wide, tall), ((w * SHARP) as u32, (h * SHARP) as u32));
                let alphas = pixels.chunks(4).map(|p| u32::from(p[3]));
                let average = alphas.sum::<u32>() / (wide * tall);
                // There, but never so strong that it competes with the readings.
                assert!((1..=80).contains(&average), "{name} {w}x{h}: {average}");
            }
        }
        assert!(paint(&colours("nothing"), 96.0, 96.0).is_none());
    }

    #[test]
    fn a_picture_is_the_same_each_time() {
        let once = paint(&colours("lava"), 96.0, 400.0).unwrap();
        assert!(once == paint(&colours("lava"), 96.0, 400.0).unwrap());
    }
}
