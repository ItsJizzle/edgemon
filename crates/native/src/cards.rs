//! The cards: what each one says, how big it is, and how it is drawn. A card is
//! a clock, an arc gauge with lines of detail, a line graph (`graph.rs`), or a
//! list. Colours and shapes come from the theme.

use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::f32::consts::PI;
use std::hash::{Hash, Hasher};
use std::time::Instant;

use edgemon_core::config::{Card, Config, Dial};
use edgemon_core::history::{History, SPAN};
use edgemon_core::media::{Control, Playing};
use edgemon_core::sensors::{Disk, LocalTime, Memory, Processor, Reading};
use edgemon_core::theme::{Rgb, Theme as ThemeFile};
use iced::widget::canvas;
use iced::widget::image::Handle;
use iced::widget::text::Alignment as Align;
use iced::{alignment, mouse, Color, Element, Font, Length, Point, Radians, Rectangle, Renderer, Size, Theme};

use crate::graph::{self, Plot, Trace, DELAY};
use crate::shelf::{Shelf, Slot};
use crate::media::{self, Song};

/// A theme file turned into what drawing needs.
#[derive(Debug, Clone)]
pub struct Style {
    pub id: String,
    pub name: String,
    pub background: Color,
    pub panel: Color,
    pub border: Color,
    pub text: Color,
    pub dim: Color,
    pub track: Color,
    pub arc_from: Color,
    pub arc_to: Color,
    pub button: Color,
    pub button_hover: Color,
    pub glow: f32,
    pub corner: f32,
    pub arc_width: f32,
    pub segments: u32,
    pub round_ends: bool,
    /// Cyberpunk's own shapes and details.
    pub cyber: bool,
    /// The picture behind the cards (`art.rs`); empty for none.
    pub art: String,
    pub font: Font,
}

/// The corner radius macOS 27 gives its windows (as reported; Apple publishes
/// no number), which the strip and the menu take on a Mac.
pub const WINDOW_RADIUS: f32 = 20.0;
/// The space between the strip's edge and its cards.
pub const MARGIN: f32 = 4.0;
/// The window's corner, one margin in: what cards and buttons take on a Mac, so
/// that their curves run alongside the window's.
pub const INNER_RADIUS: f32 = WINDOW_RADIUS - MARGIN;

fn color(Rgb(r, g, b): Rgb) -> Color {
    Color::from_rgb8(r, g, b)
}

impl Style {
    /// Call once per theme: a font name is kept for the life of the program.
    pub fn new(theme: &ThemeFile) -> Self {
        // The themes name free fonts that Linux has and others do not; Menlo is
        // the fixed-width font every Mac has, and Consolas every Windows.
        let linux_only = ["Fira Code", "Hack", "Noto Sans Mono"].contains(&theme.font.as_str());
        let font = if theme.font.is_empty() {
            // The drawing library's own default is not a font Windows has.
            if cfg!(windows) { Font::with_name("Segoe UI") } else { Font::DEFAULT }
        } else if cfg!(target_os = "macos") && linux_only {
            Font::with_name("Menlo")
        } else if cfg!(windows) && linux_only {
            Font::with_name("Consolas")
        } else {
            Font::with_name(theme.font.clone().leak())
        };
        Self {
            id: theme.id.clone(),
            name: theme.name.clone(),
            background: color(theme.background),
            panel: Color { a: theme.panel_opacity.clamp(0.0, 1.0), ..color(theme.panel) },
            border: color(theme.border),
            text: color(theme.text),
            dim: color(theme.dim),
            track: color(theme.track),
            arc_from: color(theme.arc_from),
            arc_to: color(theme.arc_to),
            button: color(theme.button),
            button_hover: color(theme.button_hover),
            glow: theme.glow.clamp(0.0, 1.0),
            corner: theme.corner.clamp(0.0, 20.0),
            arc_width: theme.arc_width.clamp(0.3, 2.0),
            segments: theme.segments.min(60),
            round_ends: theme.round_ends,
            cyber: theme.decor == "cyber",
            art: theme.art.clone(),
            font,
        }
    }

    /// How round a card's corners are at `scale`. On a Mac they follow the
    /// window's, one margin in; elsewhere each theme has its own, which stops
    /// growing on cards much larger than a strip's.
    pub fn card_corner(&self, scale: f32) -> f32 {
        if cfg!(target_os = "macos") {
            INNER_RADIUS
        } else {
            self.corner * scale.min(MAX_SCALE)
        }
    }

    /// Cyberpunk buttons are solid warning yellow with dark lettering.
    pub fn button_fill(&self) -> Color {
        if self.cyber { self.border } else { self.button }
    }

    pub fn button_lit(&self) -> Color {
        if self.cyber { self.arc_from } else { self.button_hover }
    }

    pub fn button_off(&self) -> Color {
        self.button
    }

    pub fn on_button(&self) -> Color {
        if self.cyber { self.background } else { self.text }
    }

    pub fn faded(&self) -> Color {
        Color { a: 0.7, ..self.dim }
    }

    /// `arc_from` at 0, `arc_to` at 1.
    pub fn blend(&self, share: f32) -> Color {
        let mix = |a: f32, b: f32| a + (b - a) * share;
        let (a, b) = (self.arc_from, self.arc_to);
        Color::from_rgb(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b))
    }
}

/// The arc opens at the bottom: starts at 7:30 and sweeps three quarters round.
const START: f32 = 0.75 * PI;
const SWEEP: f32 = 1.5 * PI;
/// Short arcs of slightly different colour make up the gradient.
const STEPS: usize = 24;
pub const LINE: f32 = 14.0;
/// Space between a card's edge and what is in it.
pub const PAD: f32 = 3.0;
/// Width of one column of a list in a top or bottom strip.
const COLUMN: f32 = 112.0;
/// Gap between cards.
pub const GAP: f32 = 4.0;
/// With length to spare, gaps along the strip open by this much and each card
/// gets this much more room inside (both at full text size).
const AIR: f32 = 8.0;
const BREATH: f32 = 10.0;
/// Width of one letter as a share of the text size; fixed-width fonts are widest.
pub const LETTER: f32 = 0.62;

#[derive(Debug, Clone)]
enum Body {
    Gauge {
        /// How far round the arc goes, 0 to 100.
        fill: f32,
        /// The big number in the middle.
        value: String,
        lines: Vec<String>,
    },
    Graph {
        /// The newest reading, in words.
        value: String,
        lines: Vec<String>,
        plot: Plot,
    },
    /// Rows of name and value under a heading.
    List(Vec<(String, String)>),
    Clock {
        time: String,
        /// "am" or "pm" on a 12 hour clock.
        half: Option<&'static str>,
        date: String,
    },
    /// Drawn by `media.rs`, which needs clickable buttons.
    Media(Option<Song>),
}

#[derive(Debug, Clone)]
pub struct Panel {
    name: String,
    body: Body,
    /// The card it was made from, for clicking and dragging it.
    card: Option<Card>,
}

impl Panel {
    /// Everything but a graph's moving line, to tell whether the rest of the
    /// card has to be drawn again.
    fn face(&self) -> String {
        match &self.body {
            Body::Graph { value, lines, .. } => format!("{} {value} {lines:?}", self.name),
            _ => format!("{self:?}"),
        }
    }

    /// The line of a graph card.
    pub fn plot(&self) -> Option<&Plot> {
        match &self.body {
            Body::Graph { plot, .. } => Some(plot),
            _ => None,
        }
    }

    fn on(mut self, card: Card) -> Self {
        self.card = Some(card);
        self
    }
}

/// The cards this machine has sensors for.
pub fn available(card: Card, reading: &Reading) -> bool {
    match card {
        Card::Cpu | Card::Processes | Card::Media => true,
        Card::Clock => reading.time.is_some(),
        Card::Gpu => reading.gpu.is_some(),
        Card::Ram => reading.ram.is_some(),
        Card::Vram => reading.vram.is_some(),
        Card::Disk => !reading.disks.is_empty(),
        Card::Network => reading.network.is_some(),
        Card::Fans => !reading.fans.is_empty(),
        Card::Uptime => reading.uptime_secs.is_some(),
    }
}

/// The cards to draw, in the chosen order. `past` holds the earlier readings
/// for graphs, and the time now.
pub fn panels(
    reading: &Reading,
    config: &Config,
    playing: Option<&Playing>,
    past: Option<(&History, Instant)>,
) -> Vec<Panel> {
    let mut panels = Vec::new();
    for card in &config.cards {
        let first = panels.len();
        add(&mut panels, *card, reading, config, playing);
        for panel in &mut panels[first..] {
            panel.card = Some(*card);
        }
        if config.graphs.contains(card) && Card::GRAPHABLE.contains(card) {
            for (index, panel) in panels[first..].iter_mut().enumerate() {
                draw_as_graph(panel, *card, index, reading, config, past);
            }
        }
    }
    if !config.details {
        for panel in &mut panels {
            if let Body::Gauge { lines, .. } = &mut panel.body {
                lines.clear();
            }
        }
    }
    panels
}

/// The panel, or panels, one card makes of one reading.
fn add(
    panels: &mut Vec<Panel>,
    card: Card,
    reading: &Reading,
    config: &Config,
    playing: Option<&Playing>,
) {
    match card {
        Card::Clock => {
            panels.extend(reading.time.map(|time| clock_face(time, config.clock_12h)));
        }
        Card::Media => panels.push(Panel {
            name: "Music".into(),
            card: None,
            body: Body::Media(playing.map(Song::new)),
        }),
        Card::Cpu => panels.push(processor(Card::Cpu, &reading.cpu, config.cpu_dial)),
        Card::Gpu => panels.extend(
            reading.gpu.as_ref().map(|gpu| processor(Card::Gpu, gpu, config.gpu_dial)),
        ),
        Card::Ram => {
            panels.extend(reading.ram.as_ref().map(|ram| memory(ram, config.ram_dial)))
        }
        Card::Vram => panels
            .extend(reading.vram.as_ref().map(|vram| video_memory(vram, config.vram_dial))),
        Card::Disk => {
            let many = reading.disks.len() > 1;
            panels.extend(reading.disks.iter().enumerate().map(|(index, d)| {
                let name = if many { format!("Disk {}", index + 1) } else { "Disk".into() };
                disk(&name, d, config.disk_dial)
            }));
        }
        Card::Network => panels.extend(reading.network.map(|net| {
            let rows = vec![("↓".into(), rate(net.down)), ("↑".into(), rate(net.up))];
            list("Net Mb/s", rows)
        })),
        Card::Fans => {
            if !reading.fans.is_empty() {
                let rows =
                    reading.fans.iter().map(|f| (f.name.clone(), f.rpm.to_string())).collect();
                panels.push(list("Fans RPM", rows));
            }
        }
        Card::Uptime => panels.extend(
            reading.uptime_secs.map(|s| list("Uptime", vec![(uptime(s), String::new())])),
        ),
        Card::Processes => {
            let mut rows: Vec<(String, String)> = reading
                .processes
                .iter()
                .map(|p| (p.name.clone(), format!("{:.0}%", p.cpu)))
                .collect();
            if rows.is_empty() {
                rows.push(("…".into(), String::new()));
            }
            panels.push(list("Top CPU", rows));
        }
    }
}

/// The most a graph of speeds or fans reaches, from each age and value. A new
/// reading counts for more as it scrolls into view, and an old one for less as
/// it leaves, so the scale glides instead of jumping.
fn ceiling(values: impl Iterator<Item = (f32, f64)>, least: f64) -> f64 {
    let oldest = f64::from(SPAN.as_secs_f32() + DELAY + 2.0);
    let weight = |age: f32| {
        let coming = f64::from(age / DELAY).clamp(0.0, 1.0);
        coming * ((oldest - f64::from(age)) / 2.0).clamp(0.0, 1.0)
    };
    values.map(|(age, value)| value * weight(age)).fold(least, f64::max) * 1.15
}

/// Turn a card's dial or list into a graph of the same readings.
fn draw_as_graph(
    panel: &mut Panel,
    card: Card,
    index: usize,
    reading: &Reading,
    config: &Config,
    past: Option<(&History, Instant)>,
) {
    let samples: Vec<(f32, &Reading)> = match past {
        Some((history, now)) => history.samples(now).collect(),
        None => Vec::new(),
    };
    let clock = past.map_or(0.0, |(history, now)| history.clock(now));
    let trace = |main: bool, level: &dyn Fn(&Reading) -> Option<f32>| Trace {
        points: samples.iter().filter_map(|(age, r)| Some((*age, level(r)?))).collect(),
        main,
    };
    let (value, lines, traces) = match card {
        Card::Network => {
            let Some(net) = reading.network else { return };
            // At least one megabit a second, so a quiet line stays low.
            let top = ceiling(
                samples.iter().filter_map(|(age, r)| Some((*age, r.network?))).flat_map(
                    |(age, n)| [(age, n.down), (age, n.up)],
                ),
                125_000.0,
            );
            let traces = vec![
                trace(false, &|r| r.network.map(|n| (n.up / top) as f32)),
                trace(true, &|r| r.network.map(|n| (n.down / top) as f32)),
            ];
            (format!("↓ {}", rate(net.down)), vec![format!("↑ {}", rate(net.up))], traces)
        }
        Card::Fans => {
            let Some(first) = reading.fans.first() else { return };
            let top = ceiling(
                samples.iter().flat_map(|(age, r)| r.fans.iter().map(|f| (*age, f.rpm.into()))),
                1000.0,
            );
            let level = |r: &Reading, name: &str| {
                let fan = r.fans.iter().find(|fan| fan.name == name)?;
                Some((f64::from(fan.rpm) / top) as f32)
            };
            let traces = reading
                .fans
                .iter()
                .take(3)
                .enumerate()
                .rev()
                .map(|(at, shown)| trace(at == 0, &|r| level(r, &shown.name)))
                .collect();
            let others = reading.fans.iter().skip(1).take(2);
            let lines = others.map(|f| format!("{} {}", f.name, f.rpm)).collect();
            (format!("{}", first.rpm), lines, traces)
        }
        _ => {
            let Body::Gauge { value, lines, .. } = &panel.body else { return };
            // Each earlier reading goes through the same rules as the dial, so
            // the line's height is what the arc would have shown.
            let level = |r: &Reading| {
                let mut then = Vec::new();
                add(&mut then, card, r, config, None);
                match then.get(index).map(|p| &p.body) {
                    Some(Body::Gauge { fill, .. }) => Some(fill / 100.0),
                    _ => None,
                }
            };
            let lines = if config.details { lines.clone() } else { Vec::new() };
            (value.clone(), lines, vec![trace(true, &level)])
        }
    };
    if card == Card::Fans {
        panel.name = "Fans RPM".into();
    }
    panel.body = Body::Graph { value, lines, plot: Plot { traces, clock } };
}

/// Cell width at which vertical text is full size, and cell height for rows.
const CELL_WIDTH: f32 = 84.0;
const CELL_HEIGHT: f32 = 58.0;
/// The narrowest a column, and the lowest a row, may get.
const MIN_WIDTH: f32 = 60.0;
const MIN_HEIGHT: f32 = 46.0;
/// Cards grow this far past their normal size when there is room.
const MAX_SCALE: f32 = 2.0;
/// And this far when they have a whole screen.
const MAX_FILL: f32 = 5.0;
/// The biggest the words on a strip's music card get: any bigger only cuts song
/// titles off sooner.
const WORDS: f32 = 1.35;
/// Dials stop growing here (at normal size), and fill this share of the room
/// for them: nearly all of it when there are no lines underneath.
const MAX_DIAL: f32 = 100.0;
const DIAL_SHARE: f32 = 0.82;
const DIAL_ALONE: f32 = 0.95;
/// Width of clocks and empty music cards in a top or bottom strip.
const CLOCK_WIDTH: f32 = 92.0;
/// A graph's heading, its least and most height, and its width in a top or
/// bottom strip.
const HEAD: f32 = 17.0;
const PLOT_MIN: f32 = 30.0;
const PLOT_MAX: f32 = 64.0;
const GRAPH_WIDTH: f32 = 136.0;

/// The dial's side in `room` points across, at text scale `k`.
fn dial_side(room: f32, k: f32, lines: usize) -> f32 {
    room.min(MAX_DIAL * k) * if lines == 0 { DIAL_ALONE } else { DIAL_SHARE }
}

fn rows_per_column(height: f32) -> usize {
    (((height - LINE) / LINE).floor() as usize).max(1)
}

impl Panel {
    /// Wide cards take a whole row (or column) of the grid to themselves.
    fn wide(&self) -> bool {
        match &self.body {
            Body::Clock { .. } | Body::Media(_) => true,
            Body::List(rows) => rows.len() > 2,
            Body::Gauge { .. } | Body::Graph { .. } => false,
        }
    }

    /// How much of the strip's length the card needs when it is `cross` points
    /// the other way, at full text size.
    fn length(&self, cross: f32, vertical: bool) -> f32 {
        let room = (cross - 2.0 * PAD).max(1.0);
        let content = match (&self.body, vertical) {
            (Body::Gauge { lines, .. }, true) => {
                dial_side(room, 1.0, lines.len()) + lines.len() as f32 * LINE + 4.0
            }
            (Body::Gauge { lines, .. }, false) => {
                let side = dial_side(room, 1.0, lines.len());
                // Lines go under the dial if there is height for them.
                if lines.is_empty() {
                    side.max(56.0)
                } else if room + 0.5 >= side + lines.len() as f32 * LINE {
                    side.max(78.0)
                } else {
                    side + 76.0
                }
            }
            (Body::Graph { lines, .. }, true) => {
                HEAD + (room * 0.5).clamp(PLOT_MIN, PLOT_MAX) + lines.len() as f32 * LINE + 4.0
            }
            (Body::Graph { .. }, false) => GRAPH_WIDTH,
            (Body::Clock { .. }, true) => 2.0 * LINE + 10.0,
            (Body::Clock { .. }, false) | (Body::Media(None), false) => CLOCK_WIDTH,
            (Body::Media(None), true) => 2.0 * LINE + 4.0,
            (Body::Media(Some(_)), true) if room >= 190.0 => media::UNDER + 4.0,
            (Body::Media(Some(_)), true) => room.min(96.0) + media::SPACE + media::UNDER,
            (Body::Media(Some(_)), false) if room >= 108.0 => {
                (room - media::UNDER - media::SPACE).max(100.0)
            }
            (Body::Media(Some(_)), false) => room + media::SPACE + media::BESIDE,
            (Body::List(rows), true) => {
                let columns = ((room / 104.0).floor() as usize).clamp(1, rows.len().max(1));
                (rows.len().div_ceil(columns) + 1) as f32 * LINE + 4.0
            }
            (Body::List(rows), false) => {
                let columns = rows.len().div_ceil(rows_per_column(room)).max(1);
                columns as f32 * if rows.len() > 2 { COLUMN } else { 80.0 }
            }
        };
        content + 2.0 * PAD
    }

    /// How much longer the card likes to be when the strip has length to spare.
    /// A graph grows to match a dial, so switching one for the other does not
    /// make the card smaller.
    fn breath(&self, cross: f32, vertical: bool) -> f32 {
        match (&self.body, vertical) {
            (Body::Graph { lines, .. }, true) => {
                let room = (cross - 2.0 * PAD).max(1.0);
                let dial = dial_side(room, 1.0, lines.len());
                let plot = (room * 0.5).clamp(PLOT_MIN, PLOT_MAX);
                (dial + BREATH - HEAD - plot).max(BREATH)
            }
            _ => BREATH,
        }
    }
}

/// A card and the size it is given.
pub struct Cell {
    pub panel: Panel,
    pub width: f32,
    pub height: f32,
    /// Text scale.
    pub scale: f32,
}

/// The cards laid out: rows of a side strip, or columns of a top or bottom one.
pub struct Grid {
    pub lanes: Vec<Vec<Cell>>,
    /// Text scale.
    pub scale: f32,
    /// Space between one lane and the next, along the strip.
    pub gap: f32,
    /// The most the music card's words are scaled.
    pub words: f32,
}

impl Grid {
    /// How much of the strip's length is used.
    pub fn length(&self, vertical: bool) -> f32 {
        let lanes: f32 = self
            .lanes
            .iter()
            .map(|lane| lane.iter().map(|c| if vertical { c.height } else { c.width }))
            .map(|lengths| lengths.fold(0.0, f32::max))
            .sum();
        lanes + self.gap * self.lanes.len().saturating_sub(1) as f32
    }
}

/// Small cards side by side, wide ones alone, without leaving holes: a wide
/// card that arrives while a lane is half full waits for it to fill.
fn group(panels: Vec<Panel>, tracks: usize) -> Vec<Vec<Panel>> {
    let (mut lanes, mut open) = (Vec::new(), Vec::new());
    let mut waiting: Vec<Panel> = Vec::new();
    for panel in panels {
        if tracks > 1 && !panel.wide() {
            open.push(panel);
            if open.len() == tracks {
                lanes.push(std::mem::take(&mut open));
                lanes.extend(waiting.drain(..).map(|p| vec![p]));
            }
        } else if open.is_empty() {
            lanes.push(vec![panel]);
        } else {
            waiting.push(panel);
        }
    }
    if !open.is_empty() {
        lanes.push(open);
    }
    lanes.extend(waiting.into_iter().map(|p| vec![p]));
    lanes
}

/// How many lanes wide the strip could be.
fn most_tracks(cross: f32, vertical: bool) -> usize {
    let least = if vertical { MIN_WIDTH } else { MIN_HEIGHT };
    (((cross + GAP) / (least + GAP)).floor() as usize).clamp(1, 3)
}

/// Each card's share of a lane, across the strip.
fn across(cross: f32, cards: usize) -> f32 {
    (cross - GAP * (cards - 1) as f32) / cards as f32
}

/// Fit the cards into a strip `cross` points across and `room` points long,
/// using as many columns (or rows) as keeps the text largest.
pub fn grid(panels: Vec<Panel>, cross: f32, room: f32, vertical: bool) -> Grid {
    let full = if vertical { CELL_WIDTH } else { CELL_HEIGHT };
    let shape = |tracks: usize, lanes: &[Vec<Panel>]| {
        let text = (across(cross, tracks) / full).min(MAX_SCALE);
        let lengths: Vec<f32> = lanes
            .iter()
            .map(|lane| {
                let share = across(cross, lane.len());
                // Cards sharing a lane are all as long as the longest.
                lane.iter()
                    .map(|p| p.length(share / text, vertical) * text)
                    .fold(0.0, f32::max)
            })
            .collect();
        let cards: f32 = lengths.iter().sum();
        let gaps = GAP * lanes.len().saturating_sub(1) as f32;
        // Never longer than the strip, however big the width would allow.
        let shrink = if cards > 0.0 { ((room - gaps) / cards).clamp(0.0, 1.0) } else { 1.0 };
        (text, shrink, lengths)
    };

    let mut best = (1, 0.0);
    for tracks in 1..=most_tracks(cross, vertical) {
        let (text, shrink, _) = shape(tracks, &group(panels.clone(), tracks));
        // Another column has to be clearly better to be worth it.
        if text * shrink > best.1 * 1.03 {
            best = (tracks, text * shrink);
        }
    }

    let lanes = group(panels, best.0);
    let (text, fits, mut lengths) = shape(best.0, &lanes);

    // Length left over goes between the cards and into them, evenly, up to
    // what is comfortable. Cards enlarged past their normal size give some of
    // that back to make it; a crowded strip has none and stays as it was.
    let wants: Vec<f32> = lanes
        .iter()
        .map(|lane| {
            let share = across(cross, lane.len());
            lane.iter().map(|p| p.breath(share / text, vertical) * text).fold(0.0, f32::max)
        })
        .collect();
    let gaps = lanes.len().saturating_sub(1) as f32;
    let wanted = wants.iter().sum::<f32>() + AIR * text * gaps;
    let comfortable = (room - GAP * gaps) / (lengths.iter().sum::<f32>() + wanted).max(1.0);
    let shrink = comfortable.clamp(0.0, 1.0).max(fits.min(1.0 / text));
    lengths.iter_mut().for_each(|length| *length *= shrink);
    let spare = room - lengths.iter().sum::<f32>() - GAP * gaps;
    let given = (spare / (wanted * shrink).max(1.0)).clamp(0.0, 1.0);
    for (length, want) in lengths.iter_mut().zip(wants) {
        *length += want * shrink * given;
    }

    let lanes = lanes
        .into_iter()
        .zip(lengths)
        .map(|(lane, along)| {
            let share = across(cross, lane.len());
            let (width, height) = if vertical { (share, along) } else { (along, share) };
            let scale = text * shrink;
            lane.into_iter().map(|panel| Cell { panel, width, height, scale }).collect()
        })
        .collect();
    let gap = GAP + AIR * text * shrink * given;
    Grid { lanes, scale: text * shrink, gap, words: WORDS }
}

/// The largest scale at which a card fits a cell, arranged as on a side strip
/// or as on a top one, whichever does better.
fn fits(panel: &Panel, width: f32, height: f32) -> f32 {
    let side = [(true, width, height, CELL_WIDTH * 0.86), (false, height, width, MIN_HEIGHT)];
    side.into_iter()
        .map(|(vertical, cross, along, least)| {
            let (mut low, mut high) = (0.0_f32, (cross / least).min(MAX_FILL));
            for _ in 0..14 {
                let scale = (low + high) / 2.0;
                if panel.length(cross / scale, vertical) * scale <= along {
                    low = scale;
                } else {
                    high = scale;
                }
            }
            low
        })
        .fold(0.0, f32::max)
}

/// How much of a row's width a card likes, next to a dial.
fn weight(panel: &Panel) -> f32 {
    match &panel.body {
        Body::Media(_) => 1.7,
        Body::List(rows) if rows.len() > 2 => 1.4,
        Body::Clock { .. } | Body::Graph { .. } => 1.3,
        Body::List(_) | Body::Gauge { .. } => 1.0,
    }
}

/// The cards in order, cut into `rows` runs of about the same weight.
fn runs(panels: &[Panel], rows: usize) -> Vec<Vec<Panel>> {
    let total: f32 = panels.iter().map(weight).sum();
    let (mut lanes, mut lane, mut before) = (Vec::new(), Vec::new(), 0.0);
    for (at, panel) in panels.iter().enumerate() {
        lane.push(panel.clone());
        before += weight(panel);
        let (left, owed) = (panels.len() - at - 1, rows - lanes.len() - 1);
        // Full once the next card would sit mostly in the next row's share, or
        // the rows still to come need one card each.
        let next = panels.get(at + 1).map_or(0.0, weight);
        let full = before + next / 2.0 > total * (lanes.len() + 1) as f32 / rows as f32;
        if owed > 0 && (full || left == owed) {
            lanes.push(std::mem::take(&mut lane));
        }
    }
    lanes.push(lane);
    lanes
}

/// Fill `width` by `height` with the cards: as many rows as lets them be drawn
/// largest, each row shared out across the whole width.
pub fn tiles(panels: Vec<Panel>, width: f32, height: f32) -> Grid {
    let mut best: Option<(f32, Vec<Vec<Cell>>)> = None;
    for rows in 1..=panels.len() {
        let tall = ((height - GAP * (rows - 1) as f32) / rows as f32).max(1.0);
        let lanes: Vec<Vec<Cell>> = runs(&panels, rows)
            .into_iter()
            .map(|lane| {
                let room = width - GAP * (lane.len() - 1) as f32;
                let total: f32 = lane.iter().map(weight).sum();
                lane.into_iter()
                    .map(|panel| {
                        let width = (room * weight(&panel) / total).max(1.0);
                        let scale = fits(&panel, width, tall);
                        Cell { panel, width, height: tall, scale }
                    })
                    .collect()
            })
            .collect();
        let scales = lanes.iter().flatten().map(|cell| cell.scale);
        let least = scales.clone().fold(MAX_FILL, f32::min);
        // One large card does not make up for the others being small.
        let typical = scales.map(|s| s.min(least * 1.3)).sum::<f32>() / panels.len() as f32;
        let score = least + typical;
        if best.as_ref().is_none_or(|(before, _)| score > *before) {
            best = Some((score, lanes));
        }
    }
    let mut lanes = best.map_or_else(Vec::new, |(_, lanes)| lanes);
    // Text sizes stay close together across the screen.
    let least = lanes.iter().flatten().map(|cell| cell.scale).fold(MAX_FILL, f32::min);
    let most = least * 1.3;
    lanes.iter_mut().flatten().for_each(|cell| cell.scale = cell.scale.min(most));
    Grid { lanes, scale: least, gap: GAP, words: MAX_FILL }
}

fn clock_face(time: LocalTime, twelve: bool) -> Panel {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] =
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let day = DAYS[usize::from(time.weekday) % 7];
    let month = MONTHS[usize::from(time.month.max(1) - 1) % 12];
    let (hour, half) = match (twelve, time.hour) {
        (false, hour) => (format!("{hour:02}"), None),
        (true, hour) => {
            let on_the_dial = if hour % 12 == 0 { 12 } else { hour % 12 };
            (on_the_dial.to_string(), Some(if hour < 12 { "am" } else { "pm" }))
        }
    };
    let body = Body::Clock {
        time: format!("{hour}:{:02}", time.minute),
        half,
        date: format!("{day} {} {month}", time.day),
    };
    Panel { name: "Clock".into(), body, card: Some(Card::Clock) }
}

fn list(name: &str, rows: Vec<(String, String)>) -> Panel {
    Panel { name: name.into(), body: Body::List(rows), card: None }
}

fn size(bytes: u64) -> String {
    let gib = bytes as f64 / (1u64 << 30) as f64;
    if gib >= 1024.0 {
        format!("{:.1} TiB", gib / 1024.0)
    } else if gib >= 100.0 {
        format!("{gib:.0} GiB")
    } else {
        format!("{gib:.1} GiB")
    }
}

/// Megabits a second, the unit streaming software uses.
fn rate(bytes_per_second: f64) -> String {
    let megabits = bytes_per_second * 8.0 / 1e6;
    if megabits >= 100.0 {
        format!("{megabits:.0}")
    } else {
        format!("{megabits:.1}")
    }
}

fn uptime(seconds: u64) -> String {
    let (days, hours, minutes) = (seconds / 86400, seconds / 3600 % 24, seconds / 60 % 60);
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes}m")
    }
}

fn clock(mhz: f32) -> String {
    if mhz >= 1000.0 {
        format!("{:.2} GHz", mhz / 1000.0)
    } else {
        format!("{mhz:.0} MHz")
    }
}

/// One thing a dial can show.
struct Choice {
    dial: Dial,
    /// The big number.
    value: String,
    /// How far round the arc goes, 0 to 100.
    fill: f32,
    /// Added to the card's name when the number needs its unit.
    unit: &'static str,
    /// How it reads as a line under the dial.
    line: String,
}

fn temperature(t: f32) -> Choice {
    // A full circle is 100 °C.
    let line = format!("{t:.0} °C");
    Choice { dial: Dial::Temp, value: format!("{t:.0}°"), fill: t, unit: "", line }
}

fn share(percent: f32, word: &str) -> Choice {
    let value = format!("{percent:.0}%");
    let line = format!("{percent:.0}% {word}");
    Choice { dial: Dial::Load, value, fill: percent, unit: "", line }
}

/// `full` is the clock speed that fills the arc.
fn speed(mhz: f32, full: f32) -> Choice {
    let (value, unit) = if mhz >= 1000.0 {
        (format!("{:.2}", mhz / 1000.0), "GHz")
    } else {
        (format!("{mhz:.0}"), "MHz")
    };
    Choice { dial: Dial::Clock, value, fill: 100.0 * mhz / full, unit, line: clock(mhz) }
}

fn watts(power: f32, full: f32) -> Choice {
    let value = format!("{power:.0}");
    let line = format!("{power:.0} W");
    Choice { dial: Dial::Power, value, fill: 100.0 * power / full, unit: "W", line }
}

/// The dial shows the chosen reading (or the first there is) and the lines
/// below show the rest.
fn gauge(name: &str, choices: Vec<Choice>, dial: Dial, fixed: Vec<String>) -> Panel {
    let shown = choices.iter().position(|c| c.dial == dial).unwrap_or(0);
    let others = choices.iter().enumerate().filter(|(index, _)| *index != shown);
    let mut lines: Vec<String> = others.map(|(_, c)| c.line.clone()).collect();
    // The share used reads best above the amounts, a temperature below them.
    let after = lines.iter().position(|line| line.ends_with("used")).map_or(0, |at| at + 1);
    lines.splice(after..after, fixed);
    let chosen = &choices[shown];
    let name = match chosen.unit {
        "" => name.to_string(),
        unit => format!("{name} {unit}"),
    };
    let body = Body::Gauge { fill: chosen.fill, value: chosen.value.clone(), lines };
    Panel { name, body, card: None }
}

/// First choice listed is what a card falls back to.
fn processor(card: Card, p: &Processor, dial: Dial) -> Panel {
    // The clock speed and power that fill the arc.
    // A laptop chip draws a small fraction of what a desktop one does.
    let mac = cfg!(target_os = "macos");
    let (name, top_mhz, top_watts) = match card {
        Card::Gpu if mac => ("GPU", 1800.0, 30.0),
        Card::Gpu => ("GPU", 3500.0, 400.0),
        _ if mac => ("CPU", 4600.0, 30.0),
        _ => ("CPU", 6000.0, 200.0),
    };
    let choices = processor_choices(p, top_mhz, top_watts);
    // A machine without a temperature sensor gets load on the dial.
    let dial = if dial == Dial::Temp && p.temp_c.is_none() { Dial::Load } else { dial };
    gauge(name, choices, dial, Vec::new()).on(card)
}

fn processor_choices(p: &Processor, top_mhz: f32, top_watts: f32) -> Vec<Choice> {
    let choices = [
        Some(share(p.load, "load")),
        p.clock_mhz.map(|mhz| speed(mhz, top_mhz)),
        p.temp_c.map(temperature),
        p.power_w.map(|w| watts(w, top_watts)),
    ];
    choices.into_iter().flatten().collect()
}

fn memory(m: &Memory, dial: Dial) -> Panel {
    let choices = [
        Some(share(m.percent(), "used")),
        m.temp_c.map(temperature),
    ];
    let amounts = vec![size(m.used), format!("of {}", size(m.total))];
    gauge("RAM", choices.into_iter().flatten().collect(), dial, amounts).on(Card::Ram)
}

fn video_memory(vram: &Memory, dial: Dial) -> Panel {
    // Three lines fit, so used and total share one.
    let used = vram.used as f64 / (1u64 << 30) as f64;
    let total = vram.total as f64 / (1u64 << 30) as f64;
    let choices = [
        Some(share(vram.percent(), "used")),
        vram.clock_mhz.map(|mhz| speed(mhz, 3000.0)),
        vram.temp_c.map(temperature),
    ];
    let amounts = vec![format!("{used:.1}/{total:.0} GiB")];
    gauge("VRAM", choices.into_iter().flatten().collect(), dial, amounts).on(Card::Vram)
}

fn disk(name: &str, disk: &Disk, dial: Dial) -> Panel {
    let choices = [
        Some(share(disk.percent(), "used")),
        disk.temp_c.map(temperature),
    ];
    let amounts = vec![size(disk.used), format!("of {}", size(disk.total))];
    gauge(name, choices.into_iter().flatten().collect(), dial, amounts).on(Card::Disk)
}

/// The readings this computer can put on a card's dial.
pub fn dial_options(card: Card, reading: &Reading) -> Vec<Dial> {
    let has = |list: [(Dial, bool); 4]| {
        list.into_iter().filter(|(_, there)| *there).map(|(dial, _)| dial).collect()
    };
    let processor = |p: &Processor| {
        has([
            (Dial::Temp, p.temp_c.is_some()),
            (Dial::Load, true),
            (Dial::Clock, p.clock_mhz.is_some()),
            (Dial::Power, p.power_w.is_some()),
        ])
    };
    let memory = |temp: bool, clock: bool| {
        has([(Dial::Load, true), (Dial::Temp, temp), (Dial::Clock, clock), (Dial::Power, false)])
    };
    match card {
        Card::Cpu => processor(&reading.cpu),
        Card::Gpu => reading.gpu.as_ref().map(processor).unwrap_or_default(),
        Card::Ram => reading.ram.map(|m| memory(m.temp_c.is_some(), false)).unwrap_or_default(),
        Card::Vram => reading
            .vram
            .map(|m| memory(m.temp_c.is_some(), m.clock_mhz.is_some()))
            .unwrap_or_default(),
        Card::Disk => {
            reading.disks.first().map(|d| memory(d.temp_c.is_some(), false)).unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

/// The largest size up to `wanted` at which `content` fits in `width`.
fn fitted(content: &str, width: f32, wanted: f32) -> f32 {
    let letters = content.chars().count().max(1) as f32;
    wanted.min(width / (letters * LETTER))
}

fn card<'a, M: Clone + 'a>(
    cell: Cell,
    words: f32,
    style: &'a Style,
    art: Option<&Handle>,
    on_press: impl Fn(Control) -> M,
) -> Element<'a, M> {
    let Cell { panel, width, height, scale } = cell;
    if let Body::Media(song) = &panel.body {
        let words = scale.min(words);
        return media::view(song.as_ref(), art, style, words, (width, height), on_press);
    }
    canvas(Drawn { panel, scale, style })
        .width(Length::Fixed(width))
        .height(Length::Fixed(height))
        .into()
}

/// All the cards in their grid, where they can be clicked and dragged about.
pub fn view<'a, M: Clone + 'a>(
    grid: Grid,
    style: &'a Style,
    art: Option<&Handle>,
    vertical: bool,
    on_press: impl Fn(Control) -> M + Clone,
    on_move: impl Fn(Card, Card) -> M + 'a,
    on_tap: impl Fn(Card) -> M + 'a,
) -> Element<'a, M> {
    let (scale, gap, words) = (grid.scale, grid.gap, grid.words);
    let (mut slots, mut cards) = (Vec::new(), Vec::new());
    let (mut along, mut across) = (0.0_f32, 0.0_f32);
    for (index, lane) in grid.lanes.into_iter().enumerate() {
        if index > 0 {
            along += gap;
        }
        let (mut side, mut long) = (0.0_f32, 0.0_f32);
        for (place, cell) in lane.into_iter().enumerate() {
            if place > 0 {
                side += GAP;
            }
            let size = Size::new(cell.width, cell.height);
            let at = if vertical { Point::new(side, along) } else { Point::new(along, side) };
            let (wide, deep) =
                if vertical { (size.width, size.height) } else { (size.height, size.width) };
            side += wide;
            long = long.max(deep);
            if let Some(of) = cell.panel.card {
                let earlier = slots.iter().filter(|slot: &&Slot| slot.key.0 == of).count();
                slots.push(Slot { key: (of, earlier), at: Rectangle::new(at, size) });
                cards.push(card(cell, words, style, art, on_press.clone()));
            }
        }
        along += long;
        across = across.max(side);
    }
    let size = if vertical { Size::new(across, along) } else { Size::new(along, across) };
    Element::new(Shelf {
        slots,
        cards,
        size,
        vertical,
        corner: style.card_corner(scale),
        outline: 2.0 * scale.max(1.0),
        accent: style.arc_from,
        on_move: Box::new(on_move),
        on_tap: Box::new(on_tap),
    })
}

/// A panel drawn in a theme at `scale` of its full size.
pub struct Drawn<'a> {
    pub panel: Panel,
    pub scale: f32,
    pub style: &'a Style,
}

struct Pen<'a, 'f> {
    frame: &'f mut canvas::Frame,
    style: &'a Style,
    /// Top left corner of the card's contents.
    origin: Point,
}

impl Pen<'_, '_> {
    fn write(&mut self, content: &str, x: f32, y: f32, color: Color, size: f32, align: Align) {
        self.frame.fill_text(canvas::Text {
            content: content.to_string(),
            position: Point::new(self.origin.x + x, self.origin.y + y),
            color,
            size: size.into(),
            font: self.style.font,
            align_x: align,
            align_y: alignment::Vertical::Center,
            ..Default::default()
        });
    }

    /// Centred on `x`, made smaller if it would not fit in `width`.
    fn centred(&mut self, content: &str, x: f32, y: f32, width: f32, color: Color, size: f32) {
        let size = fitted(content, width, size);
        self.write(content, x, y, color, size, Align::Center);
    }

    /// A big number. Cyberpunk splits it into red and cyan ghosts first.
    fn headline(&mut self, content: &str, x: f32, y: f32, width: f32, size: f32) {
        if self.style.cyber {
            let shift = (size / 18.0).max(1.0);
            let cyan = self.style.arc_from;
            self.centred(content, x - shift, y, width, GLITCH_RED, size);
            self.centred(content, x + shift, y + 0.5, width, cyan, size);
        }
        self.centred(content, x, y, width, self.style.text, size);
    }

    /// A 12 hour time with its small "am" or "pm", centred together. The two
    /// meet at one point, one set to each side of it, so they cannot overlap.
    fn twelve(&mut self, time: &str, half: &str, x: f32, y: f32, width: f32, k: f32) {
        let (small, gap) = (11.0 * k, 2.0 * k);
        let suffix = half.len() as f32 * small * LETTER;
        // How wide the digits come out, as near as matters for centring.
        let cyber = self.style.cyber;
        let advance = |c: char| match c {
            _ if cyber => 0.6,
            ':' => 0.28,
            _ => 0.58,
        };
        let ems: f32 = time.chars().map(advance).sum();
        let big = (26.0 * k).min((width - gap - suffix) / ems.max(1.0));
        let split = x + (ems * big - gap - suffix) / 2.0;
        if self.style.cyber {
            let shift = (big / 18.0).max(1.0);
            let cyan = self.style.arc_from;
            self.write(time, split - shift, y, GLITCH_RED, big, Align::Right);
            self.write(time, split + shift, y + 0.5, cyan, big, Align::Right);
        }
        self.write(time, split, y, self.style.text, big, Align::Right);
        let lower = y + (big - small) * 0.3;
        self.write(half, split + gap, lower, self.style.dim, small, Align::Left);
    }

    /// A gauge in the square of `side` whose left edge is `left` along.
    fn gauge(&mut self, left: f32, side: f32, fill: f32, k: f32) {
        let style = self.style;
        let center = Point::new(self.origin.x + left + side / 2.0, self.origin.y + side / 2.0);
        let width = dial_width(side, k) * style.arc_width;
        // Cyberpunk keeps room outside the arc for a ring of tick marks.
        let ticks = if style.cyber { 4.0 * k } else { 0.0 };
        let radius = (side / 2.0 - width / 2.0 - ticks - 1.0).max(1.0);
        if style.cyber {
            for tick in 0..=24 {
                let angle = START + SWEEP * tick as f32 / 24.0;
                let major = tick % 6 == 0;
                let at = |r: f32| Point::new(center.x + r * angle.cos(), center.y + r * angle.sin());
                let inner = radius + width / 2.0 + 1.0;
                let long = if major { 4.0 } else { 2.0 };
                let mark = canvas::Path::line(at(inner), at(inner + long * k));
                let color = if major { style.border } else { style.dim };
                self.frame.stroke(&mark, canvas::Stroke::default().with_width(1.0).with_color(color));
            }
        }
        let share = (fill / 100.0).clamp(0.0, 1.0);

        let arc = |from: f32, to: f32| {
            canvas::Path::new(|path| {
                path.arc(canvas::path::Arc {
                    center,
                    radius,
                    start_angle: Radians(START + from),
                    end_angle: Radians(START + to),
                });
            })
        };
        let cap = if style.round_ends { canvas::LineCap::Round } else { canvas::LineCap::Butt };
        let stroke = |width: f32, color| {
            canvas::Stroke::default().with_width(width).with_color(color).with_line_cap(cap)
        };
        let lit = SWEEP * share;
        let glow = Color { a: style.glow, ..style.blend(share) };

        if style.segments > 0 {
            let count = style.segments;
            let step = SWEEP / count as f32;
            // Round tips reach past each block's ends, so leave room for them.
            let block_width = width * 0.8;
            let length = (step - (block_width + 1.2) / radius).max(0.01);
            let inset = (step - length) / 2.0;
            let on = (share * count as f32).round() as u32;
            for index in 0..count {
                let from = step * index as f32 + inset;
                let block = arc(from, from + length);
                if index < on {
                    if style.glow > 0.0 {
                        self.frame.stroke(&block, stroke(block_width * 1.6, glow));
                    }
                    let colour = style.blend(index as f32 / count as f32);
                    self.frame.stroke(&block, stroke(block_width, colour));
                } else {
                    self.frame.stroke(&block, stroke(block_width, style.track));
                }
            }
            return;
        }

        self.frame.stroke(&arc(0.0, SWEEP), stroke(width, style.track));
        if share > 0.005 {
            if style.glow > 0.0 {
                // A wide faint arc underneath gives the glow.
                self.frame.stroke(&arc(0.0, lit), stroke(width * 2.0, glow));
            }
            let steps = (share * STEPS as f32).ceil() as usize;
            for step in 0..steps {
                let from = lit * step as f32 / steps as f32;
                let to = lit * (step + 1) as f32 / steps as f32;
                self.frame.stroke(&arc(from, to), stroke(width, style.blend(to / SWEEP)));
            }
        }
    }
}

/// The part of a card that stays put between readings. The drawing library
/// repaints anything it was not handed back unchanged, so this is kept.
#[derive(Default)]
pub struct Kept {
    cache: canvas::Cache,
    face: RefCell<String>,
}

/// A graph runs to the edges of its card only when the card is small.
fn graph_margin(card: Size, k: f32, lines: usize) -> f32 {
    let least = (HEAD + PLOT_MIN + lines as f32 * LINE + 2.0 * PAD) * k;
    ((card.height - least) / 6.0).clamp(0.0, 4.0 * k)
}

/// Where a graph's line goes, inside a card of this size.
fn graph_area(card: Size, k: f32, lines: usize) -> (Rectangle, usize) {
    let (head, line) = (HEAD * k, LINE * k);
    let pad = PAD * k + graph_margin(card, k, lines);
    let width = (card.width - 2.0 * pad).max(1.0);
    let height = (card.height - 2.0 * pad).max(1.0);
    // Lines go under the graph, if it keeps a useful height.
    let count = if height - head - lines as f32 * line >= 22.0 * k { lines } else { 0 };
    let tall = (height - head - count as f32 * line - 2.0 * k).max(1.0);
    let area = Rectangle { x: pad + 2.0 * k, y: pad + head, width: width - 5.0 * k, height: tall };
    (area, count)
}

impl<Message> canvas::Program<Message> for Drawn<'_> {
    type State = Kept;

    fn draw(
        &self,
        kept: &Kept,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let face = format!("{:?} {} {}", self.style, self.scale, self.panel.face());
        if *kept.face.borrow() != face {
            kept.cache.clear();
            *kept.face.borrow_mut() = face;
        }
        let still = kept.cache.draw(renderer, bounds.size(), |frame| self.still(frame, bounds.size()));
        let Body::Graph { lines, plot, .. } = &self.panel.body else {
            return vec![still];
        };
        let k = self.scale;
        let (area, _) = graph_area(bounds.size(), k, lines.len());
        // Only this much is repainted as the line moves: room for the dot and glow.
        let spill = 7.0 * k;
        let region = Rectangle {
            x: (area.x - spill).max(0.0),
            y: (area.y - spill).max(0.0),
            width: area.width + 2.0 * spill,
            height: area.height + 2.0 * spill,
        };
        let mut moving = canvas::Frame::with_bounds(renderer, region);
        graph::draw(&mut moving, self.style, area, plot, k);
        vec![still, moving.into_geometry()]
    }
}

impl Drawn<'_> {
    fn still(&self, frame: &mut canvas::Frame, size: Size) {
        let (k, style) = (self.scale, self.style);
        let line = LINE * k;
        let pad = PAD * k;
        let name = &self.panel.name;

        let (card_width, card_height) = (size.width, size.height);
        if style.cyber {
            cyber_panel(frame, style, card_width, card_height, k);
        } else {
            let shape = canvas::Path::rounded_rectangle(
                Point::ORIGIN,
                Size::new(card_width, card_height),
                style.card_corner(k).into(),
            );
            frame.fill(&shape, style.panel);
        }

        let width = (card_width - 2.0 * pad).max(1.0);
        let height = (card_height - 2.0 * pad).max(1.0);
        let mut pen = Pen { frame, style, origin: Point::new(pad, pad) };
        // Cyberpunk writes its labels as yellow tags.
        let tag = if style.cyber { name.to_uppercase() } else { name.clone() };
        let tag_color = if style.cyber { style.border } else { style.dim };
        match &self.panel.body {
            Body::Media(_) => {}
            Body::Gauge { fill, value, lines } => {
                let count = lines.len() as f32;
                let dial = dial_side(width, k, lines.len()).min(height);
                // Lines go under the dial, or beside it in a wide, low card.
                let under = dial + count * line <= height + 0.5 || width < dial + 50.0 * k;
                let side = if under {
                    dial.min((height - count * line).max(24.0 * k))
                } else {
                    height.min(MAX_DIAL * k) * 0.92
                };
                let beside = (width - side).clamp(1.0, 90.0 * k);
                let left = if under {
                    (width - side) / 2.0
                } else {
                    ((width - side - beside) / 2.0).max(0.0)
                };
                let used = if under { side + count * line } else { side };
                pen.origin.y += ((height - used) / 2.0).max(0.0);
                pen.gauge(left, side, *fill, k);
                let middle = side / 2.0;
                let inside = middle - dial_width(side, k) - if style.cyber { 4.0 * k } else { 0.0 };
                let big = (inside * 0.62).max(11.0 * k);
                pen.headline(value, left + middle, middle, inside * 1.75, big);
                // The name sits in the gap at the bottom of the arc.
                pen.centred(&tag, left + middle, side - 6.0 * k, side, tag_color, 10.0 * k);

                let (x, room, first) = if under {
                    (width / 2.0, width, side + line / 2.0)
                } else {
                    (left + side + beside / 2.0, beside, middle - (count - 1.0) * line / 2.0)
                };
                for (index, text) in lines.iter().enumerate() {
                    let y = first + index as f32 * line;
                    pen.centred(text, x, y, room, style.text, 11.0 * k);
                }
            }
            Body::Graph { value, lines, .. } => {
                let head = HEAD * k;
                let (area, count) = graph_area(size, k, lines.len());
                let margin = graph_margin(size, k, lines.len());
                pen.origin = Point::new(pad + margin, pad + margin);
                let width = (width - 2.0 * margin).max(1.0);
                // The number gets the room it needs; the name takes what is left.
                let big = fitted(value, width * 0.6, 14.0 * k);
                let used = value.chars().count() as f32 * big * LETTER;
                let room = (width - used - 4.0 * k).max(1.0);
                let small = fitted(&tag, room, 10.0 * k);
                pen.write(&tag, 1.0, head / 2.0, tag_color, small, Align::Left);
                pen.write(value, width - 1.0, head / 2.0, style.text, big, Align::Right);
                for (index, text) in lines.iter().take(count).enumerate() {
                    let y = head + area.height + 2.0 * k + (index as f32 + 0.5) * line;
                    pen.centred(text, width / 2.0, y, width, style.text, 11.0 * k);
                }
            }
            Body::Clock { time, half, date } => {
                let middle = height / 2.0;
                let x = width / 2.0;
                match half {
                    None => pen.headline(time, x, middle - 7.0 * k, width - 6.0 * k, 26.0 * k),
                    Some(half) => pen.twelve(time, half, x, middle - 7.0 * k, width - 6.0 * k, k),
                }
                pen.centred(date, x, middle + 12.0 * k, width, style.dim, 11.0 * k);
            }
            Body::List(rows) => {
                // As many columns as the height needs, or the width has room for.
                let needed = rows.len().div_ceil(rows_per_column(height / k)).max(1);
                let roomy = ((width / (104.0 * k)).floor() as usize).clamp(1, rows.len().max(1));
                let per_column = rows.len().div_ceil(needed.max(roomy)).max(1);
                let columns = rows.len().div_ceil(per_column).max(1);
                // Columns keep a gap, or one's number runs into the next one's name.
                let gutter = if columns > 1 { 10.0 * k } else { 0.0 };
                let step = (width + gutter) / columns as f32;
                let column = step - gutter;
                pen.origin.y += ((height - (per_column + 1) as f32 * line) / 2.0).max(0.0);
                pen.centred(&tag, width / 2.0, line / 2.0, width, tag_color, 10.0 * k);
                for (index, (label, value)) in rows.iter().enumerate() {
                    let left = (index / per_column) as f32 * step;
                    let y = line * ((index % per_column) as f32 + 1.5);
                    if value.is_empty() {
                        pen.centred(label, left + column / 2.0, y, column, style.text, 11.0 * k);
                        continue;
                    }
                    // Cut a long name short so it cannot run into its number.
                    let size = 10.0 * k;
                    let number = value.chars().count() as f32 * 11.0 * k * LETTER;
                    let letters = ((column - number - 3.0 * k) / (size * LETTER)).floor();
                    let label: String = label.chars().take(letters.max(1.0) as usize).collect();
                    pen.write(&label, left, y, style.dim, size, Align::Left);
                    pen.write(value, left + column, y, style.text, 11.0 * k, Align::Right);
                }
            }
        }
    }
}

/// A small picture of a theme, for choosing one: a card with a dial on it,
/// drawn the way that theme draws.
pub struct Swatch<'a> {
    pub style: &'a Style,
    pub name: String,
    /// The wallpaper theme before a colour is picked: nothing to preview yet.
    pub unset: bool,
}

impl Swatch<'_> {
    /// Changes when the picture has to be drawn again.
    fn looks(&self) -> u64 {
        let style = self.style;
        let mut hasher = DefaultHasher::new();
        (&style.id, &self.name, self.unset).hash(&mut hasher);
        for colour in [style.panel, style.text, style.dim, style.arc_from, style.arc_to] {
            colour.into_rgba8().hash(&mut hasher);
        }
        hasher.finish()
    }

    fn paint(&self, frame: &mut canvas::Frame) {
        let (style, width, height) = (self.style, frame.width(), frame.height());
        if style.cyber && !self.unset {
            cyber_panel(frame, style, width, height, 1.0);
        } else {
            let shape = canvas::Path::rounded_rectangle(
                Point::ORIGIN,
                Size::new(width, height),
                crate::controls::tile_corner(style).into(),
            );
            frame.fill(&shape, style.panel);
        }
        let mut pen = Pen { frame, style, origin: Point::ORIGIN };
        let middle = width / 2.0;
        if self.unset {
            pen.centred(&self.name, middle, height / 2.0 - 6.0, width - 6.0, style.text, 10.0);
            pen.centred("pick colour", middle, height / 2.0 + 7.0, width - 6.0, style.dim, 9.0);
            return;
        }
        // A large tile has room to keep the dial off its top edge.
        let top = if height >= 80.0 { 7.0 } else { 0.0 };
        let side = (height - 14.0 - 1.5 * top).min(width - 6.0);
        if side >= 26.0 {
            pen.origin.y = top;
            pen.gauge(middle - side / 2.0, side, 70.0, (side / 64.0).clamp(0.5, 1.2));
            pen.centred("70", middle, side / 2.0, side * 0.6, style.text, side * 0.26);
            pen.origin.y = 0.0;
            pen.centred(&self.name, middle, height - 8.0, width - 4.0, style.text, 10.0);
        } else {
            // No room for a dial: the name over a strip of the gradient.
            pen.centred(&self.name, middle, height / 2.0 - 3.0, width - 4.0, style.text, 10.0);
            let blocks = 16;
            let each = (width - 12.0).max(1.0) / blocks as f32;
            for n in 0..blocks {
                let at = Point::new(6.0 + each * n as f32, height - 6.0);
                let colour = style.blend(n as f32 / (blocks - 1) as f32);
                pen.frame.fill_rectangle(at, Size::new(each + 0.5, 3.0), colour);
            }
        }
    }
}

impl<Message> canvas::Program<Message> for Swatch<'_> {
    /// The picture is kept: a graph moving on the strip redraws this window
    /// too, and the previews would cost more than the graph.
    type State = (std::cell::Cell<u64>, canvas::Cache);

    fn draw(
        &self,
        (drawn, cache): &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let looks = self.looks();
        if drawn.replace(looks) != looks {
            cache.clear();
        }
        vec![cache.draw(renderer, bounds.size(), |frame| self.paint(frame))]
    }
}

fn dial_width(side: f32, k: f32) -> f32 {
    (side / 14.0).clamp(3.0 * k, 7.0 * k)
}

const GLITCH_RED: Color = Color::from_rgb(1.0, 0.16, 0.43);

/// The Cyberpunk plate on its own, to sit behind a card made of widgets.
struct Plate<'a>(&'a Style, f32);

pub fn plate<'a, M: 'a>(style: &'a Style, k: f32, width: f32, height: f32) -> Element<'a, M> {
    canvas(Plate(style, k)).width(width).height(height).into()
}

impl<M> canvas::Program<M> for Plate<'_> {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        cyber_panel(&mut frame, self.0, bounds.width, bounds.height, self.1);
        vec![frame.into_geometry()]
    }
}

/// A plate with two corners cut off, a warning-yellow tab, hazard slashes and a
/// corner bracket.
fn cyber_panel(frame: &mut canvas::Frame, style: &Style, width: f32, height: f32, k: f32) {
    let cut = (10.0 * k).min(width / 4.0).min(height / 4.0);
    let polygon = |points: &[(f32, f32)]| {
        canvas::Path::new(|path| {
            path.move_to(Point::new(points[0].0, points[0].1));
            for (x, y) in &points[1..] {
                path.line_to(Point::new(*x, *y));
            }
            path.close();
        })
    };
    let plate = polygon(&[
        (0.0, 0.0),
        (width - cut, 0.0),
        (width, cut),
        (width, height),
        (cut, height),
        (0.0, height - cut),
    ]);
    frame.fill(&plate, style.panel);

    let yellow = style.border;
    let tab = width * 0.34;
    frame.fill(&polygon(&[(0.0, 0.0), (tab, 0.0), (tab - 3.0 * k, 3.0 * k), (0.0, 3.0 * k)]), yellow);
    // Three slanted slashes by the cut corner.
    for n in 0..3 {
        let x = width - cut - 5.0 * k - n as f32 * 5.0 * k;
        let slash = polygon(&[
            (x, 1.0 * k),
            (x + 2.5 * k, 1.0 * k),
            (x - 1.0 * k, 5.0 * k),
            (x - 3.5 * k, 5.0 * k),
        ]);
        frame.fill(&slash, Color { a: 0.75, ..yellow });
    }
    let cyan = style.arc_from;
    let long = 12.0 * k;
    frame.fill_rectangle(Point::new(width - 1.5 * k, height - long), Size::new(1.5 * k, long), cyan);
    frame.fill_rectangle(Point::new(width - long, height - 1.5 * k), Size::new(long, 1.5 * k), cyan);
    frame.fill_rectangle(
        Point::new(0.0, height * 0.3),
        Size::new(1.5 * k, height * 0.22),
        Color { a: 0.8, ..GLITCH_RED },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::{Column, Row};
    use crate::controls::{self, FanBar, FanButtons};
    use edgemon_core::sensors::{Mock, Sensors};

    fn names(panels: &[Panel]) -> Vec<&str> {
        panels.iter().map(|panel| panel.name.as_str()).collect()
    }

    #[test]
    fn shows_the_chosen_cards_in_order() {
        let reading = Mock::default().read(true);
        let mut config = Config::default();
        assert_eq!(
            names(&panels(&reading, &config, None, None)),
            [
                "Clock", "Music", "CPU", "GPU", "RAM", "VRAM", "Disk", "Net Mb/s", "Fans RPM", "Uptime",
                "Top CPU"
            ]
        );
        config.cards = vec![Card::Network, Card::Cpu];
        assert_eq!(names(&panels(&reading, &config, None, None)), ["Net Mb/s", "CPU"]);
    }

    #[test]
    fn leaves_out_sensors_that_do_not_exist() {
        let empty = Reading::default();
        assert_eq!(names(&panels(&empty, &Config::default(), None, None)), ["Music", "CPU", "Top CPU"]);
        assert!(!available(Card::Fans, &empty));
    }

    fn all(reading: &Reading) -> Vec<Panel> {
        panels(reading, &Config::default(), Some(&edgemon_core::media::mock()), None)
    }

    #[test]
    fn everything_fits_however_little_room_there_is() {
        let reading = Mock::default().read(true);
        for cross in [64.0, 88.0, 132.0, 202.0, 272.0] {
            for vertical in [true, false] {
                for room in [300.0, 700.0, 1440.0, 3440.0] {
                    let grid = grid(all(&reading), cross, room, vertical);
                    let used = grid.length(vertical);
                    assert!(grid.scale <= MAX_SCALE && used <= room + 0.5, "{used} in {room}");
                    for lane in &grid.lanes {
                        let wide: f32 =
                            lane.iter().map(|c| if vertical { c.width } else { c.height }).sum();
                        assert!(wide + GAP * (lane.len() - 1) as f32 <= cross + 0.5);
                    }
                    let shown: usize = grid.lanes.iter().map(Vec::len).sum();
                    assert_eq!(shown, all(&reading).len(), "a card went missing");
                }
            }
        }
    }

    #[test]
    fn a_few_cards_grow_to_fill_the_space() {
        let reading = Mock::default().read(true);
        let mut config = Config { cards: vec![Card::Cpu, Card::Gpu], ..Config::default() };
        let scale = |config: &Config| {
            grid(panels(&reading, config, None, None), 202.0, 700.0, true).scale
        };
        assert!(scale(&config) > 1.3);
        config.details = false;
        assert!(grid(panels(&reading, &config, None, None), 202.0, 700.0, true)
            .lanes
            .iter()
            .flatten()
            .all(|cell| matches!(&cell.panel.body, Body::Gauge { lines, .. } if lines.is_empty())));
    }

    #[test]
    fn spare_length_opens_the_cards_up() {
        let (history, reading, now) = past();
        let config = Config {
            cards: vec![Card::Cpu, Card::Gpu, Card::Ram],
            graphs: vec![Card::Gpu],
            details: false,
            ..Config::default()
        };
        let laid = |room| {
            let panels = panels(&reading, &config, None, Some((&history, now)));
            grid(panels, 88.0, room, true)
        };
        let heights = |grid: &Grid| -> Vec<f32> {
            grid.lanes.iter().map(|lane| lane[0].height).collect()
        };
        let (roomy, tight) = (laid(800.0), laid(220.0));
        assert!(roomy.gap > 2.0 * GAP, "{}", roomy.gap);
        let tall = heights(&roomy);
        assert!((tall[0] - tall[1]).abs() < 0.5, "graph as tall as a dial: {tall:?}");
        assert_eq!(tight.gap, GAP);
        assert!(tight.length(true) <= 220.5);
        // Enlarged cards give up some size for the air, but not below normal.
        let wide = grid(panels(&reading, &config, None, Some((&history, now))), 152.0, 500.0, true);
        assert!(wide.scale > 1.0 && wide.gap > 2.0 * GAP, "{} {}", wide.scale, wide.gap);
        assert!(wide.length(true) <= 500.5);
        // In between, it opens part of the way and still fits.
        let between = laid(tight.length(true) / tight.scale + 25.0);
        assert!(between.gap > GAP && between.gap < roomy.gap, "{}", between.gap);
    }

    #[test]
    fn a_wide_strip_uses_columns() {
        let reading = Mock::default().read(true);
        let widest = |cross| {
            let grid = grid(all(&reading), cross, 700.0, true);
            (grid.lanes.iter().map(Vec::len).max().unwrap(), grid.scale)
        };
        assert_eq!(widest(64.0).0, 1);
        assert!(widest(202.0).0 >= 2);
        assert!(widest(272.0).1 > widest(64.0).1, "more room, bigger text");
    }

    #[test]
    fn wide_cards_do_not_leave_holes() {
        let reading = Mock::default().read(true);
        let lanes = group(all(&reading), 2);
        assert_eq!(lanes[0][0].name, "Clock");
        let sizes: Vec<usize> = lanes.iter().map(Vec::len).collect();
        // Clock and music alone, then the dials in pairs.
        assert_eq!(&sizes[..4], [1, 1, 2, 2]);
    }

    #[test]
    fn the_dial_shows_temperature_or_load() {
        let p = Processor { load: 7.0, temp_c: Some(61.0), ..Default::default() };
        let shown = |panel: Panel| match panel.body {
            Body::Gauge { fill, value, lines } => (value, fill, lines),
            _ => panic!("expected a gauge"),
        };
        let temp = shown(processor(Card::Cpu, &p, Dial::Temp));
        assert_eq!(temp, ("61°".into(), 61.0, vec!["7% load".to_string()]));
        let load = shown(processor(Card::Cpu, &p, Dial::Load));
        assert_eq!(load, ("7%".into(), 7.0, vec!["61 °C".to_string()]));
        let none = Processor { temp_c: None, ..p };
        assert_eq!(shown(processor(Card::Cpu, &none, Dial::Temp)).0, "7%");
        let fast = Processor { clock_mhz: Some(4500.0), power_w: Some(90.0), ..p };
        let clock = processor(Card::Cpu, &fast, Dial::Clock);
        assert_eq!(clock.name, "CPU GHz");
        assert_eq!(shown(clock).0, "4.50");
        assert_eq!(shown(processor(Card::Cpu, &fast, Dial::Power)).0, "90");
        let ram = Memory { used: 1 << 30, total: 4 << 30, temp_c: Some(41.0), clock_mhz: None };
        let (value, _, lines) = shown(memory(&ram, Dial::Temp));
        assert_eq!(value, "41°");
        assert_eq!(lines, ["25% used", "1.0 GiB", "of 4.0 GiB"]);
    }

    #[test]
    fn the_clock_reads_like_a_clock() {
        let said = |hour, twelve| {
            let time = LocalTime { hour, minute: 5, weekday: 0, day: 3, month: 1 };
            let panel = clock_face(time, twelve);
            assert_eq!(panel.card, Some(Card::Clock), "so a click reaches it");
            match panel.body {
                Body::Clock { time, half, date } => {
                    assert_eq!(date, "Sun 3 Jan");
                    (time, half)
                }
                _ => panic!("expected a clock"),
            }
        };
        assert_eq!(said(9, false), ("09:05".into(), None));
        assert_eq!(said(9, true), ("9:05".into(), Some("am")));
        assert_eq!(said(0, true), ("12:05".into(), Some("am")));
        assert_eq!(said(12, true), ("12:05".into(), Some("pm")));
        assert_eq!(said(23, true), ("11:05".into(), Some("pm")));
    }

    /// Both clocks, narrow to wide, plain and cyberpunk. Run like `snapshots`.
    #[test]
    fn clock_snapshots() {
        let Some(folder) = std::env::var_os("EDGEMON_SNAPSHOTS") else {
            return;
        };
        let styles: Vec<Style> = edgemon_core::theme::all().iter().map(Style::new).collect();
        let plain = &styles[0];
        let cyber = styles.iter().find(|s| s.cyber).expect("a cyberpunk theme");
        let mut strips: Vec<Element<'_, ()>> = Vec::new();
        for style in [plain, cyber] {
            for (hour, twelve) in [(14, false), (14, true), (0, true)] {
                for width in [72.0, 96.0, 160.0] {
                    let time = LocalTime { hour, minute: 5, weekday: 1, day: 14, month: 12 };
                    let cards = vec![clock_face(time, twelve)];
                    let grid = grid(cards, width - 8.0, 200.0, true);
                    let background = style.background;
                    let cards: Element<'_, ()> = view(grid, style, None, true, |_| (), |_, _| (), |_| ());
                    strips.push(
                        iced::widget::container(cards)
                            .padding(4)
                            .width(width)
                            .height(120.0)
                            .style(move |_| background.into())
                            .into(),
                    );
                }
            }
        }
        let rows = strips.into_iter().fold(Vec::<Vec<Element<'_, ()>>>::new(), |mut rows, one| {
            match rows.last_mut() {
                Some(row) if row.len() < 3 => row.push(one),
                _ => rows.push(vec![one]),
            }
            rows
        });
        let rows = rows.into_iter().map(|row| Row::with_children(row).spacing(10).into());
        let page: Element<'_, ()> = Column::with_children(rows).spacing(10).into();
        let size = Size::new(348.0, 780.0);
        let mut screen = iced_test::Simulator::with_size(iced::Settings::default(), size, page);
        let shot = screen.snapshot(&Theme::Dark).expect("drawing");
        let file = std::path::Path::new(&folder).join("clock.png");
        assert!(shot.matches_image(file).expect("saving"));
    }

    /// The whole strip as the app lays it out.
    fn strip<'a>(
        style: &'a Style,
        reading: &Reading,
        art: Option<&Handle>,
        (cross, along): (f32, f32),
        vertical: bool,
    ) -> Element<'a, ()> {
        let fans = Some(FanButtons {
            mode: "Standard".into(),
            next_mode: (),
            boost: Some(("Boost".into(), ())),
            auto: false,
            toggle_auto: (),
        });
        let room = along - controls::bar_length(FanBar::Boost, vertical) - GAP;
        let bar = controls::bar(style, fans, false, (), cross, vertical);
        let body: Element<'a, ()> =
            view(grid(all(reading), cross, room, vertical), style, art, vertical, |_| (), |_, _| (), |_| ());
        let body = iced::widget::container(body);
        let background = style.background;
        let content: Element<'a, ()> = if vertical {
            Column::new()
                .push(body.center_x(cross).height(room))
                .push(bar)
                .spacing(GAP)
                .into()
        } else {
            Row::new()
                .push(body.center_y(cross).width(room))
                .push(bar)
                .spacing(GAP)
                .into()
        };
        iced::widget::container(content)
            .padding(4)
            .style(move |_| background.into())
            .into()
    }

    /// Draws strips to PNG files without opening a window. Run with:
    /// EDGEMON_SNAPSHOTS=/some/folder cargo test -p edgemon-native snapshots
    #[test]
    fn snapshots() {
        let Some(folder) = std::env::var_os("EDGEMON_SNAPSHOTS") else {
            return;
        };
        let mut reading = Mock::default().read(true);
        reading.fans.push(edgemon_core::sensors::Fan { name: "Fan 2".into(), rpm: 1450 });
        reading.fans.push(edgemon_core::sensors::Fan { name: "Fan 3".into(), rpm: 1450 });
        let styles: Vec<Style> = edgemon_core::theme::all().iter().map(Style::new).collect();
        let song = edgemon_core::media::mock();
        let art = song.art.as_ref().map(|a| Handle::from_rgba(a.width, a.height, a.pixels.to_vec()));
        let art = art.as_ref();
        let save = |name: String, page: Element<'_, ()>, size: Size| {
            let file = std::path::Path::new(&folder).join(name);
            let mut screen = iced_test::Simulator::with_size(iced::Settings::default(), size, page);
            let shot = screen.snapshot(&Theme::Dark).expect("drawing");
            assert!(shot.matches_image(file).expect("saving"));
        };
        // Four cards, as set up on the stream screen: with details and without.
        let few = |details| Config {
            cards: vec![Card::Clock, Card::Media, Card::Cpu, Card::Gpu],
            details,
            ..Config::default()
        };
        let sets = [few(true), few(false)].into_iter().flat_map(|config| {
            [96.0_f32, 140.0, 210.0, 280.0].map(|width| (config.clone(), width))
        });
        let strips = sets.map(|(config, width)| {
            let (cross, room) = (width - 8.0, 792.0 - controls::bar_length(FanBar::None, true) - GAP);
            let panels = panels(&reading, &config, Some(&song), None);
            let cards =
                view::<()>(grid(panels, cross, room, true), &styles[1], art, true, |_| (), |_, _| (), |_| ());
            let background = styles[1].background;
            iced::widget::container(cards)
                .padding(4)
                .width(width)
                .height(800.0)
                .style(move |_| background.into())
                .into()
        });
        let page = Row::with_children(strips).spacing(10);
        save("few.png".into(), page.into(), Size::new(1530.0, 800.0));
        // Side strips at the sizes on offer, on a screen 800 points high.
        for (name, at) in [("neon", 0), ("cyber", 1), ("amber", 4)] {
            let style = &styles[at];
            let strips = [72.0, 96.0, 140.0, 210.0, 280.0].map(|width| {
                strip(style, &reading, art, (width - 8.0, 792.0), true)
            });
            let page = Row::with_children(strips).spacing(10);
            save(format!("side-{name}.png"), page.into(), Size::new(1010.0, 800.0));
        }
        let strips = styles.iter().take(2).flat_map(|style| {
            [96.0, 140.0, 210.0].map(|height| {
                strip(style, &reading, art, (height - 8.0, 1415.0), false)
            })
        });
        let page = Column::with_children(strips).spacing(10);
        save("top.png".into(), page.into(), Size::new(1423.0, 940.0));
    }

    /// A minute of made-up readings, with the time of the last one.
    fn past() -> (History, Reading, Instant) {
        let mut sensors = Mock::default();
        let (mut history, start) = (History::default(), Instant::now());
        let mut reading = sensors.read(false);
        for second in 0..64 {
            reading = sensors.read(false);
            history.push(start + std::time::Duration::from_secs(second), &reading);
        }
        (history, reading, start + std::time::Duration::from_millis(63_400))
    }

    #[test]
    fn a_graph_follows_the_same_readings_as_its_dial() {
        let (history, reading, now) = past();
        let config = Config {
            cards: vec![Card::Cpu, Card::Network, Card::Clock],
            graphs: vec![Card::Cpu, Card::Network, Card::Clock],
            ..Config::default()
        };
        let panels = panels(&reading, &config, None, Some((&history, now)));
        let plot = |at: usize| match &panels[at].body {
            Body::Graph { value, plot, .. } => (value.clone(), plot.clone()),
            other => panic!("expected a graph, not {other:?}"),
        };
        let (value, cpu) = plot(0);
        assert_eq!(value, format!("{:.0}°", reading.cpu.temp_c.unwrap()));
        assert_eq!(cpu.traces[0].points.len(), 64);
        let newest = cpu.traces[0].points[63];
        assert!((newest.1 - reading.cpu.temp_c.unwrap() / 100.0).abs() < 0.001);
        // Upload and download share one scale, and neither leaves the graph.
        let (_, net) = plot(1);
        assert_eq!(net.traces.len(), 2);
        assert!(net.traces.iter().flat_map(|t| &t.points).all(|(_, l)| (0.0..=1.0).contains(l)));
        // A clock has nothing to plot.
        assert!(matches!(panels[2].body, Body::Clock { .. }));
    }

    /// A minute of a Mac with two fans, resting at first and then spinning up.
    fn two_fans() -> (History, Reading, Instant) {
        let mut sensors = Mock::default();
        let (mut history, start) = (History::default(), Instant::now());
        let mut reading = sensors.read(false);
        for second in 0..64_u32 {
            reading = sensors.read(false);
            let rpm = 90 * second.saturating_sub(30);
            reading.fans = vec![
                edgemon_core::sensors::Fan { name: "Fan 1".into(), rpm },
                edgemon_core::sensors::Fan { name: "Fan 2".into(), rpm: rpm * 9 / 10 },
            ];
            history.push(start + std::time::Duration::from_secs(second.into()), &reading);
        }
        (history, reading, start + std::time::Duration::from_millis(63_400))
    }

    #[test]
    fn both_fans_and_both_speeds_stay_with_details_off() {
        let (history, reading, now) = two_fans();
        let config = Config {
            cards: vec![Card::Fans, Card::Network, Card::Cpu],
            graphs: vec![Card::Fans, Card::Network, Card::Cpu],
            details: false,
            ..Config::default()
        };
        let panels = panels(&reading, &config, None, Some((&history, now)));
        let text = |at: usize| match &panels[at].body {
            Body::Graph { value, lines, plot } => (value.clone(), lines.clone(), plot.traces.len()),
            other => panic!("expected a graph, not {other:?}"),
        };
        assert_eq!(text(0), ("2970".into(), vec!["Fan 2 2673".into()], 2));
        assert_eq!(text(1).1.len(), 1);
        assert!(text(2).1.is_empty(), "a dial's graph has no lines with details off");
    }

    /// Two fans as a list and as a graph. Run like `snapshots`.
    #[test]
    fn fan_snapshots() {
        let Some(folder) = std::env::var_os("EDGEMON_SNAPSHOTS") else {
            return;
        };
        let (history, reading, now) = two_fans();
        let styles: Vec<Style> = edgemon_core::theme::all().iter().map(Style::new).collect();
        let mut strips: Vec<Element<'_, ()>> = Vec::new();
        for graphs in [vec![], vec![Card::Fans, Card::Network]] {
            let config = Config {
                cards: vec![Card::Fans, Card::Network],
                graphs,
                details: false,
                ..Config::default()
            };
            for width in [96.0, 210.0] {
                let cards = panels(&reading, &config, None, Some((&history, now)));
                let grid = grid(cards, width - 8.0, 292.0, true);
                let background = styles[0].background;
                let cards: Element<'_, ()> =
                    view(grid, &styles[0], None, true, |_| (), |_, _| (), |_| ());
                strips.push(
                    iced::widget::container(cards)
                        .padding(4)
                        .width(width)
                        .height(300.0)
                        .style(move |_| background.into())
                        .into(),
                );
            }
        }
        let row: Element<'_, ()> = Row::with_children(strips).spacing(10).into();
        let size = Size::new(642.0, 300.0);
        let mut screen = iced_test::Simulator::with_size(iced::Settings::default(), size, row);
        let shot = screen.snapshot(&Theme::Dark).expect("drawing");
        let file = std::path::Path::new(&folder).join("fans.png");
        assert!(shot.matches_image(file).expect("saving"));
    }

    #[test]
    fn graphs_fit_too() {
        let (history, reading, now) = past();
        let config = Config { graphs: Card::GRAPHABLE.to_vec(), ..Config::default() };
        for cross in [64.0, 88.0, 132.0, 272.0] {
            for vertical in [true, false] {
                let cards = panels(&reading, &config, None, Some((&history, now)));
                let grid = grid(cards, cross, 700.0, vertical);
                assert!(grid.length(vertical) <= 700.5, "{cross} {vertical}");
            }
        }
    }

    /// Strips with every graph, in every theme. Run like `snapshots`.
    #[test]
    fn graph_snapshots() {
        let Some(folder) = std::env::var_os("EDGEMON_SNAPSHOTS") else {
            return;
        };
        let (history, reading, now) = past();
        let styles: Vec<Style> = edgemon_core::theme::all().iter().map(Style::new).collect();
        let config = Config {
            cards: vec![Card::Cpu, Card::Gpu, Card::Ram, Card::Network],
            graphs: Card::GRAPHABLE.to_vec(),
            ..Config::default()
        };
        fn page<'a>(
            style: &'a Style,
            width: f32,
            (reading, config, past): (&Reading, &Config, (&History, Instant)),
        ) -> Element<'a, ()> {
            let cards = panels(reading, config, None, Some(past));
            let grid = grid(cards, width - 8.0, 792.0, true);
            assert!(grid.length(true) <= 792.5);
            let background = style.background;
            let cards: Element<'a, ()> = view(grid, style, None, true, |_| (), |_, _| (), |_| ());
            iced::widget::container(cards)
                .padding(4)
                .width(width)
                .height(800.0)
                .style(move |_| background.into())
                .into()
        }
        let data = (&reading, &config, (&history, now));
        let save = |name: &str, strips: Vec<Element<'_, ()>>, wide: f32| {
            let file = std::path::Path::new(&folder).join(name);
            let size = Size::new(wide, 800.0);
            let row: Element<'_, ()> = Row::with_children(strips).spacing(10).into();
            let mut screen = iced_test::Simulator::with_size(iced::Settings::default(), size, row);
            let shot = screen.snapshot(&Theme::Dark).expect("drawing");
            assert!(shot.matches_image(file).expect("saving"));
        };
        save("graph-themes.png", styles.iter().map(|s| page(s, 120.0, data)).collect(), 770.0);
        let sizes = [72.0, 96.0, 210.0, 280.0];
        save("graph-sizes.png", sizes.map(|w| page(&styles[0], w, data)).into(), 690.0);
        let drawn: Vec<&Style> = styles.iter().filter(|s| !s.art.is_empty()).collect();
        // Layered as the window is: background, artwork, then the cards.
        fn layered<'a>(style: &'a Style, shown: Grid, size: Size) -> Element<'a, ()> {
            let background = style.background;
            let strip = iced::widget::container(view::<()>(
                shown, style, None, size.height > size.width, |_| (), |_, _| (), |_| (),
            ))
            .padding(4)
            .width(size.width)
            .height(size.height);
            iced::widget::container(crate::art::behind(style, strip.into()))
                .width(size.width)
                .height(size.height)
                .style(move |_| background.into())
                .into()
        }
        for (n, half) in drawn.chunks(5).enumerate() {
            let strips = half.iter().map(|&style| {
                let cards = panels(&reading, &config, None, Some((&history, now)));
                layered(style, grid(cards, 132.0, 792.0, true), Size::new(140.0, 800.0))
            });
            save(&format!("art-{n}.png"), strips.collect(), 740.0);
        }
        // And along the top of a screen, where there is little height.
        let mut plain = config.clone();
        plain.graphs.clear();
        let tops = drawn.iter().map(|&style| {
            let cards = panels(&reading, &plain, None, None);
            layered(style, grid(cards, 72.0, 1462.0, false), Size::new(1470.0, 80.0))
        });
        let column: Element<'_, ()> = iced::widget::Column::with_children(tops).spacing(6).into();
        let size = Size::new(1470.0, 860.0);
        let mut screen = iced_test::Simulator::with_size(iced::Settings::default(), size, column);
        let shot = screen.snapshot(&Theme::Dark).expect("drawing");
        let file = std::path::Path::new(&folder).join("art-top.png");
        assert!(shot.matches_image(file).expect("saving"));
    }

    #[test]
    fn formats_numbers() {
        assert_eq!(clock(0.0), "0 MHz");
        assert_eq!(clock(4849.0), "4.85 GHz");
        assert_eq!(rate(1_250_000.0), "10.0");
        assert_eq!(uptime(90_061), "1d 1h");
        assert_eq!(size(1900 << 30), "1.9 TiB");
    }
}
