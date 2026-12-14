//! One sensor card: a neon arc gauge with up to three lines of detail.

use std::f32::consts::PI;

use edgemon_core::config::Dial;
use edgemon_core::sensors::{Memory, Processor, Reading};
use iced::widget::canvas;
use iced::{alignment, mouse, Color, Point, Radians, Rectangle, Renderer, Theme};

// Theme: neon arc gauges, purple to pink on black.
pub const TEXT: Color = Color::from_rgb8(0xf5, 0xe9, 0xff);
const DIM: Color = Color::from_rgb8(0xb9, 0x9c, 0xd6);
const TRACK: Color = Color::from_rgb8(0x2a, 0x17, 0x3f);
const PURPLE: (u8, u8, u8) = (0xa8, 0x55, 0xf7);
const PINK: (u8, u8, u8) = (0xec, 0x48, 0x99);

/// The arc opens at the bottom: starts at 7:30 and sweeps three quarters round.
const START: f32 = 0.75 * PI;
const SWEEP: f32 = 1.5 * PI;
/// Short arcs of slightly different colour make up the gradient.
const STEPS: usize = 24;
const LINE: f32 = 14.0;

pub struct Card {
    name: &'static str,
    /// How far round the arc goes, 0 to 100.
    fill: f32,
    /// The big number in the middle.
    value: String,
    lines: Vec<String>,
}

impl Card {
    /// The cards this machine has sensors for.
    pub fn all(reading: &Reading, cpu_dial: Dial, gpu_dial: Dial) -> Vec<Card> {
        let mut cards = vec![processor("CPU", &reading.cpu, cpu_dial)];
        cards.extend(reading.gpu.as_ref().map(|gpu| processor("GPU", gpu, gpu_dial)));
        cards.extend(reading.ram.as_ref().map(|ram| {
            let lines = vec![gib(ram.used), format!("of {}", gib(ram.total))];
            Card::percent("RAM", ram.percent(), lines)
        }));
        cards.extend(reading.vram.as_ref().map(video_memory));
        cards
    }

    fn percent(name: &'static str, percent: f32, lines: Vec<String>) -> Card {
        Card { name, fill: percent, value: format!("{percent:.0}%"), lines }
    }
}

fn gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / (1u64 << 30) as f64)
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
fn processor(name: &'static str, p: &Processor, dial: Dial) -> Card {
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
        Some(t) => Card { name, fill: t, value: format!("{t:.0}°"), lines },
        None => Card::percent(name, p.load, lines),
    }
}

fn video_memory(vram: &Memory) -> Card {
    // Three lines fit, so used and total share one.
    let used = vram.used as f64 / (1u64 << 30) as f64;
    let total = vram.total as f64 / (1u64 << 30) as f64;
    let lines = [
        Some(format!("{used:.1}/{total:.0} GiB")),
        vram.clock_mhz.map(clock),
        vram.temp_c.map(|t| format!("{t:.0} °C")),
    ];
    Card::percent("VRAM", vram.percent(), lines.into_iter().flatten().collect())
}

/// Purple at 0, pink at 1.
fn blend(share: f32) -> Color {
    let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * share) / 255.0;
    Color::from_rgb(mix(PURPLE.0, PINK.0), mix(PURPLE.1, PINK.1), mix(PURPLE.2, PINK.2))
}

impl<Message> canvas::Program<Message> for Card {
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
        // The gauge is a square: at the top of a tall card, at the left of a wide one.
        let tall = bounds.height > bounds.width;
        let side = bounds.width.min(bounds.height);
        let center = Point::new(side / 2.0, side / 2.0);
        let width = (side / 16.0).clamp(4.0, 8.0);
        let radius = (side / 2.0 - width).max(1.0);
        let share = (self.fill / 100.0).clamp(0.0, 1.0);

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
        let stroke = |width: f32, color| {
            canvas::Stroke::default()
                .with_width(width)
                .with_color(color)
                .with_line_cap(canvas::LineCap::Round)
        };

        frame.stroke(&arc(0.0, SWEEP), stroke(width, TRACK));
        let lit = SWEEP * share;
        if share > 0.005 {
            // A wide faint arc underneath gives the glow.
            let glow = Color { a: 0.25, ..blend(share) };
            frame.stroke(&arc(0.0, lit), stroke(width * 2.0, glow));
            let steps = (share * STEPS as f32).ceil() as usize;
            for step in 0..steps {
                let from = lit * step as f32 / steps as f32;
                let to = lit * (step + 1) as f32 / steps as f32;
                frame.stroke(&arc(from, to), stroke(width, blend(to / SWEEP)));
            }
        }

        let mut write = |content: String, position: Point, color: Color, size: f32| {
            frame.fill_text(canvas::Text {
                content,
                position,
                color,
                size: size.into(),
                align_x: iced::widget::text::Alignment::Center,
                align_y: alignment::Vertical::Center,
                ..Default::default()
            });
        };
        write(self.value.clone(), center, TEXT, (radius * 0.55).max(12.0));
        // The name sits in the gap at the bottom of the arc.
        let name_at = Point::new(center.x, side - 8.0);
        write(self.name.to_string(), name_at, DIM, 10.0);

        let count = self.lines.len() as f32;
        let (x, first) = if tall {
            (center.x, side + LINE / 2.0)
        } else {
            (side + (bounds.width - side) / 2.0, center.y - (count - 1.0) * LINE / 2.0)
        };
        for (index, line) in self.lines.iter().enumerate() {
            write(line.clone(), Point::new(x, first + index as f32 * LINE), TEXT, 11.0);
        }
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use edgemon_core::sensors::{Mock, Sensors};

    #[test]
    fn makes_cards_only_for_sensors_that_exist() {
        let full = Card::all(&Mock::default().read(), Dial::Temp, Dial::Load);
        let names: Vec<_> = full.iter().map(|card| card.name).collect();
        assert_eq!(names, ["CPU", "GPU", "RAM", "VRAM"]);
        assert!(full.iter().all(|card| card.lines.len() <= 3));
        assert_eq!(Card::all(&Reading::default(), Dial::Temp, Dial::Temp).len(), 1);
    }

    #[test]
    fn the_dial_shows_temperature_or_load() {
        let p = Processor { load: 7.0, temp_c: Some(61.0), ..Default::default() };
        let temp = processor("CPU", &p, Dial::Temp);
        assert_eq!((temp.value.as_str(), temp.fill), ("61°", 61.0));
        assert_eq!(temp.lines, ["7% load"]);
        let load = processor("CPU", &p, Dial::Load);
        assert_eq!((load.value.as_str(), load.fill), ("7%", 7.0));
        assert_eq!(load.lines, ["61 °C"]);
        let none = Processor { temp_c: None, ..p };
        assert_eq!(processor("CPU", &none, Dial::Temp).value, "7%");
    }

    #[test]
    fn formats_clocks() {
        assert_eq!(clock(0.0), "0 MHz");
        assert_eq!(clock(4849.0), "4.85 GHz");
    }
}
