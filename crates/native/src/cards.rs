//! The cards: what each one says, how big it is, and how it is drawn. A card is
//! a clock, an arc gauge with lines of detail, or a list. Colours and shapes
//! come from the theme.

use std::f32::consts::PI;

use edgemon_core::config::{Card, Config, Dial};
use edgemon_core::media::{Control, Playing};
use edgemon_core::sensors::{Disk, LocalTime, Memory, Processor, Reading};
use edgemon_core::theme::{Rgb, Theme as ThemeFile};
use iced::widget::canvas;
use iced::widget::image::Handle;
use iced::widget::text::Alignment as Align;
use iced::{alignment, mouse, Color, Element, Font, Length, Point, Radians, Rectangle, Renderer, Size, Theme};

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
    pub font: Font,
}

fn color(Rgb(r, g, b): Rgb) -> Color {
    Color::from_rgb8(r, g, b)
}

impl Style {
    /// Call once per theme: a font name is kept for the life of the program.
    pub fn new(theme: &ThemeFile) -> Self {
        let font = if theme.font.is_empty() {
            Font::DEFAULT
        } else {
            Font::with_name(theme.font.clone().leak())
        };
        Self {
            id: theme.id.clone(),
            name: theme.name.clone(),
            background: color(theme.background),
            panel: color(theme.panel),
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
            font,
        }
    }

    /// `arc_from` at 0, `arc_to` at 1.
    fn blend(&self, share: f32) -> Color {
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
/// Width of one letter as a share of the text size; fixed-width fonts are widest.
pub const LETTER: f32 = 0.62;

enum Body {
    Gauge {
        /// How far round the arc goes, 0 to 100.
        fill: f32,
        /// The big number in the middle.
        value: String,
        lines: Vec<String>,
    },
    /// Rows of name and value under a heading.
    List(Vec<(String, String)>),
    Clock {
        time: String,
        date: String,
    },
    /// Drawn by `media.rs`, which needs clickable buttons.
    Media(Option<Song>),
}

pub struct Panel {
    name: String,
    body: Body,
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

/// The cards to draw, in the chosen order.
pub fn panels(reading: &Reading, config: &Config, playing: Option<&Playing>) -> Vec<Panel> {
    let mut panels = Vec::new();
    for card in &config.cards {
        match card {
            Card::Clock => panels.extend(reading.time.map(clock_face)),
            Card::Media => panels.push(Panel {
                name: "Music".into(),
                body: Body::Media(playing.map(Song::new)),
            }),
            Card::Cpu => panels.push(processor("CPU", &reading.cpu, config.cpu_dial)),
            Card::Gpu => panels
                .extend(reading.gpu.as_ref().map(|gpu| processor("GPU", gpu, config.gpu_dial))),
            Card::Ram => panels.extend(reading.ram.as_ref().map(|ram| {
                let lines = vec![size(ram.used), format!("of {}", size(ram.total))];
                percent("RAM", ram.percent(), lines)
            })),
            Card::Vram => panels.extend(reading.vram.as_ref().map(video_memory)),
            Card::Disk => {
                let many = reading.disks.len() > 1;
                panels.extend(reading.disks.iter().enumerate().map(|(index, d)| {
                    let name = if many { format!("Disk {}", index + 1) } else { "Disk".into() };
                    disk(&name, d)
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
    panels
}

impl Panel {
    /// (width, height) at full size, with `inside` points across the strip.
    pub fn size(&self, inside: f32, vertical: bool) -> (f32, f32) {
        let room = inside - 2.0 * PAD;
        let (width, height) = match &self.body {
            Body::Media(song) => media::size(song.as_ref(), room, vertical),
            Body::Gauge { lines, .. } if vertical => (room, room + lines.len() as f32 * LINE),
            Body::Gauge { .. } => (room + 72.0, room),
            Body::Clock { .. } if vertical => (room, 2.0 * LINE + 10.0),
            Body::Clock { .. } => (96.0, room),
            Body::List(rows) if vertical => (room, (rows.len() + 1) as f32 * LINE + 2.0),
            Body::List(rows) => {
                let columns = rows.len().div_ceil(rows_per_column(room)).max(1);
                (columns as f32 * COLUMN, room)
            }
        };
        (width + 2.0 * PAD, height + 2.0 * PAD)
    }
}

fn rows_per_column(height: f32) -> usize {
    (((height - LINE) / LINE).floor() as usize).max(1)
}

/// How much to shrink cards of these lengths so that all of them, and `fixed`
/// points of other things, fit in `available`. Never more than full size.
pub fn fit(lengths: &[f32], available: f32, fixed: f32) -> f32 {
    let wanted: f32 = lengths.iter().sum();
    let room = available - fixed - GAP * lengths.len() as f32;
    if wanted <= room || wanted <= 0.0 {
        return 1.0;
    }
    (room / wanted).max(0.0)
}

fn percent(name: &str, percent: f32, lines: Vec<String>) -> Panel {
    let body = Body::Gauge { fill: percent, value: format!("{percent:.0}%"), lines };
    Panel { name: name.into(), body }
}

fn clock_face(time: LocalTime) -> Panel {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] =
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let day = DAYS[usize::from(time.weekday) % 7];
    let month = MONTHS[usize::from(time.month.max(1) - 1) % 12];
    let body = Body::Clock {
        time: format!("{:02}:{:02}", time.hour, time.minute),
        date: format!("{day} {} {month}", time.day),
    };
    Panel { name: "Clock".into(), body }
}

fn list(name: &str, rows: Vec<(String, String)>) -> Panel {
    Panel { name: name.into(), body: Body::List(rows) }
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

/// The dial shows one reading and the lines below show the rest. A machine
/// without a temperature sensor gets load on the dial.
fn processor(name: &str, p: &Processor, dial: Dial) -> Panel {
    let temp = (dial == Dial::Temp).then_some(p.temp_c).flatten();
    let lines = [
        temp.map(|_| format!("{:.0}% load", p.load)),
        p.clock_mhz.map(clock),
        p.temp_c.filter(|_| temp.is_none()).map(|t| format!("{t:.0} °C")),
        p.power_w.map(|w| format!("{w:.0} W")),
    ];
    let lines = lines.into_iter().flatten().collect();
    match temp {
        // A full circle is 100 °C.
        Some(t) => {
            let body = Body::Gauge { fill: t, value: format!("{t:.0}°"), lines };
            Panel { name: name.into(), body }
        }
        None => percent(name, p.load, lines),
    }
}

fn video_memory(vram: &Memory) -> Panel {
    // Three lines fit, so used and total share one.
    let used = vram.used as f64 / (1u64 << 30) as f64;
    let total = vram.total as f64 / (1u64 << 30) as f64;
    let lines = [
        Some(format!("{used:.1}/{total:.0} GiB")),
        vram.clock_mhz.map(clock),
        vram.temp_c.map(|t| format!("{t:.0} °C")),
    ];
    percent("VRAM", vram.percent(), lines.into_iter().flatten().collect())
}

fn disk(name: &str, disk: &Disk) -> Panel {
    let lines = [
        Some(size(disk.used)),
        Some(format!("of {}", size(disk.total))),
        disk.temp_c.map(|t| format!("{t:.0} °C")),
    ];
    percent(name, disk.percent(), lines.into_iter().flatten().collect())
}

/// The largest size up to `wanted` at which `content` fits in `width`.
fn fitted(content: &str, width: f32, wanted: f32) -> f32 {
    let letters = content.chars().count().max(1) as f32;
    wanted.min(width / (letters * LETTER))
}

/// One card as a widget, at `scale` of its full size.
pub fn view<'a, M: Clone + 'a>(
    panel: Panel,
    scale: f32,
    style: &'a Style,
    art: Option<&Handle>,
    inside: f32,
    vertical: bool,
    on_press: impl Fn(Control) -> M,
) -> Element<'a, M> {
    let (width, height) = panel.size(inside, vertical);
    if let Body::Media(song) = &panel.body {
        return media::view(song.as_ref(), art, style, scale, (width, height), vertical, on_press);
    }
    canvas(Drawn { panel, scale, style })
        .width(Length::Fixed(width * scale))
        .height(Length::Fixed(height * scale))
        .into()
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

    /// A gauge in the square of `side` at the contents' top left.
    fn gauge(&mut self, side: f32, fill: f32, k: f32) {
        let style = self.style;
        let center = Point::new(self.origin.x + side / 2.0, self.origin.y + side / 2.0);
        let width = (side / 16.0).clamp(4.0 * k, 8.0 * k) * style.arc_width;
        let radius = (side / 2.0 - width).max(1.0);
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
            let on = (share * count as f32).round() as u32;
            for index in 0..count {
                let from = step * index as f32;
                let block = arc(from, from + step * 0.7);
                if index < on {
                    if style.glow > 0.0 {
                        self.frame.stroke(&block, stroke(width * 1.8, glow));
                    }
                    let colour = style.blend(index as f32 / count as f32);
                    self.frame.stroke(&block, stroke(width, colour));
                } else {
                    self.frame.stroke(&block, stroke(width, style.track));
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

impl<Message> canvas::Program<Message> for Drawn<'_> {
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
        let (k, style) = (self.scale, self.style);
        let line = LINE * k;
        let pad = PAD * k;
        let name = &self.panel.name;

        // The card itself, inset so its one point border is not cut off.
        let outline = canvas::Path::rounded_rectangle(
            Point::new(0.5, 0.5),
            Size::new((bounds.width - 1.0).max(0.0), (bounds.height - 1.0).max(0.0)),
            (style.corner * k).into(),
        );
        frame.fill(&outline, style.panel);
        frame.stroke(
            &outline,
            canvas::Stroke::default().with_width(1.0).with_color(style.border),
        );

        let width = (bounds.width - 2.0 * pad).max(1.0);
        let height = (bounds.height - 2.0 * pad).max(1.0);
        let mut pen = Pen { frame: &mut frame, style, origin: Point::new(pad, pad) };
        match &self.panel.body {
            Body::Media(_) => {}
            Body::Gauge { fill, value, lines } => {
                // The gauge is square: at the top of a tall card, at the left of a wide one.
                let tall = height > width + 1.0 || lines.is_empty();
                let side = width.min(height);
                pen.gauge(side, *fill, k);
                let middle = side / 2.0;
                let radius = middle - (side / 16.0).clamp(4.0 * k, 8.0 * k);
                let big = (radius * 0.55).max(12.0 * k);
                pen.centred(value, middle, middle, radius * 1.7, style.text, big);
                // The name sits in the gap at the bottom of the arc.
                pen.centred(name, middle, side - 7.0 * k, side, style.dim, 10.0 * k);

                let count = lines.len() as f32;
                let (x, room, first) = if tall {
                    (width / 2.0, width, side + line / 2.0)
                } else {
                    let room = width - side;
                    (side + room / 2.0, room, middle - (count - 1.0) * line / 2.0)
                };
                for (index, text) in lines.iter().enumerate() {
                    let y = first + index as f32 * line;
                    pen.centred(text, x, y, room, style.text, 11.0 * k);
                }
            }
            Body::Clock { time, date } => {
                let middle = height / 2.0;
                let x = width / 2.0;
                pen.centred(time, x, middle - 7.0 * k, width, style.text, 24.0 * k);
                pen.centred(date, x, middle + 12.0 * k, width, style.dim, 11.0 * k);
            }
            Body::List(rows) => {
                let one_column = height + 0.5 >= (rows.len() + 1) as f32 * line;
                let per_column = if one_column {
                    rows.len().max(1)
                } else {
                    rows_per_column(height / k)
                };
                let columns = rows.len().div_ceil(per_column).max(1);
                // Columns keep a gap, or one's number runs into the next one's name.
                let gutter = if columns > 1 { 10.0 * k } else { 0.0 };
                let step = (width + gutter) / columns as f32;
                let column = step - gutter;
                pen.centred(name, width / 2.0, line / 2.0, width, style.dim, 10.0 * k);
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
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use edgemon_core::sensors::{Mock, Sensors};

    fn names(panels: &[Panel]) -> Vec<&str> {
        panels.iter().map(|panel| panel.name.as_str()).collect()
    }

    #[test]
    fn shows_the_chosen_cards_in_order() {
        let reading = Mock::default().read(true);
        let mut config = Config::default();
        assert_eq!(
            names(&panels(&reading, &config, None)),
            [
                "Clock", "Music", "CPU", "GPU", "RAM", "VRAM", "Disk", "Net Mb/s", "Fans RPM", "Uptime",
                "Top CPU"
            ]
        );
        config.cards = vec![Card::Network, Card::Cpu];
        assert_eq!(names(&panels(&reading, &config, None)), ["Net Mb/s", "CPU"]);
    }

    #[test]
    fn leaves_out_sensors_that_do_not_exist() {
        let empty = Reading::default();
        assert_eq!(names(&panels(&empty, &Config::default(), None)), ["Music", "CPU", "Top CPU"]);
        assert!(!available(Card::Fans, &empty));
    }

    #[test]
    fn everything_fits_however_little_room_there_is() {
        let reading = Mock::default().read(true);
        let all = panels(&reading, &Config::default(), Some(&edgemon_core::media::mock()));
        for inside in [64.0, 88.0, 132.0] {
            for vertical in [true, false] {
                let lengths: Vec<f32> = all
                    .iter()
                    .map(|p| p.size(inside, vertical))
                    .map(|(w, h)| if vertical { h } else { w })
                    .collect();
                for room in [400.0, 1440.0, 3440.0] {
                    let k = fit(&lengths, room, 30.0);
                    let used: f32 = lengths.iter().map(|l| l * k + GAP).sum::<f32>() + 30.0;
                    assert!(k <= 1.0 && used <= room + 0.5, "{used} in {room}");
                }
            }
        }
    }

    #[test]
    fn the_dial_shows_temperature_or_load() {
        let p = Processor { load: 7.0, temp_c: Some(61.0), ..Default::default() };
        let shown = |panel: Panel| match panel.body {
            Body::Gauge { fill, value, lines } => (value, fill, lines),
            _ => panic!("expected a gauge"),
        };
        let temp = shown(processor("CPU", &p, Dial::Temp));
        assert_eq!(temp, ("61°".into(), 61.0, vec!["7% load".to_string()]));
        let load = shown(processor("CPU", &p, Dial::Load));
        assert_eq!(load, ("7%".into(), 7.0, vec!["61 °C".to_string()]));
        let none = Processor { temp_c: None, ..p };
        assert_eq!(shown(processor("CPU", &none, Dial::Temp)).0, "7%");
    }

    #[test]
    fn the_clock_reads_like_a_clock() {
        let time = LocalTime { hour: 9, minute: 5, weekday: 0, day: 3, month: 1 };
        match clock_face(time).body {
            Body::Clock { time, date } => {
                assert_eq!((time.as_str(), date.as_str()), ("09:05", "Sun 3 Jan"));
            }
            _ => panic!("expected a clock"),
        }
    }

    /// Draws every theme to PNG files without opening a window. Run with:
    /// EDGEMON_SNAPSHOTS=/some/folder cargo test -p edgemon-native snapshots
    #[test]
    fn snapshots() {
        let Some(folder) = std::env::var_os("EDGEMON_SNAPSHOTS") else {
            return;
        };
        let mut reading = Mock::default().read(true);
        // As many fans as a full motherboard shows.
        for n in 2..=7 {
            reading.fans.push(edgemon_core::sensors::Fan { name: format!("Fan {n}"), rpm: 1450 });
        }
        let styles: Vec<Style> = edgemon_core::theme::all().iter().map(Style::new).collect();
        let song = edgemon_core::media::mock();
        let art = song.art.as_ref().map(|a| Handle::from_rgba(a.width, a.height, a.pixels.to_vec()));
        for vertical in [true, false] {
            for inside in [64.0, 88.0, 132.0] {
                let mut strips = Vec::new();
                for style in &styles {
                    let mut config = Config::default();
                    if !vertical {
                        config.cards.truncate(10);
                    }
                    let drawn = panels(&reading, &config, Some(&song)).into_iter().map(|panel| {
                        view(panel, 1.0, style, art.as_ref(), inside, vertical, |_| ())
                    });
                    let background = style.background;
                    let strip: iced::Element<()> = if vertical {
                        iced::widget::Column::with_children(drawn).spacing(GAP).into()
                    } else {
                        iced::widget::Row::with_children(drawn).spacing(GAP).into()
                    };
                    strips.push(iced::Element::from(
                        iced::widget::container(strip)
                            .padding(4)
                            .style(move |_| background.into()),
                    ));
                }
                let (page, size): (iced::Element<()>, Size) = if vertical {
                    let width = 6.0 * (inside + 8.0) + 50.0;
                    let page = iced::widget::Row::with_children(strips).spacing(10);
                    (page.into(), Size::new(width, 1440.0))
                } else {
                    let height = 6.0 * (inside + 8.0) + 50.0;
                    let page = iced::widget::Column::with_children(strips).spacing(10);
                    (page.into(), Size::new(1500.0, height))
                };
                let way = if vertical { "side" } else { "top" };
                let file = std::path::Path::new(&folder).join(format!("{way}-{inside}.png"));
                let mut screen =
                    iced_test::Simulator::with_size(iced::Settings::default(), size, page);
                let shot = screen.snapshot(&Theme::Dark).expect("drawing");
                assert!(shot.matches_image(file).expect("saving"));
            }
        }
    }

    /// The media card with nothing playing, and playing without a picture.
    #[test]
    fn media_snapshots() {
        let Some(folder) = std::env::var_os("EDGEMON_SNAPSHOTS") else {
            return;
        };
        let style = Style::new(&edgemon_core::theme::all()[0]);
        let config = Config { cards: vec![Card::Media], ..Config::default() };
        let song = edgemon_core::media::mock();
        let states = [None, Some(&song)];
        for vertical in [true, false] {
            let cards = [64.0, 88.0, 132.0].into_iter().flat_map(|inside| {
                states.map(|playing| {
                    let panel = panels(&Reading::default(), &config, playing).remove(0);
                    view::<()>(panel, 1.0, &style, None, inside, vertical, |_| ())
                })
            });
            let page: Element<()> =
                iced::widget::Row::with_children(cards).spacing(10).padding(6).into();
            let way = if vertical { "side" } else { "top" };
            let file = std::path::Path::new(&folder).join(format!("media-{way}.png"));
            let mut screen =
                iced_test::Simulator::with_size(iced::Settings::default(), Size::new(900.0, 220.0), page);
            let shot = screen.snapshot(&Theme::Dark).expect("drawing");
            assert!(shot.matches_image(file).expect("saving"));
        }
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
