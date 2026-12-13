//! The one arc gauge. Colours and shape match the Tauri build.

use std::f32::consts::PI;

use iced::widget::canvas;
use iced::{alignment, mouse, Color, Radians, Rectangle, Renderer, Theme};

pub const TEXT: Color = Color::from_rgb8(0xf5, 0xe9, 0xff);
const TRACK: Color = Color::from_rgb8(0x2a, 0x17, 0x3f);
const PURPLE: (u8, u8, u8) = (0xa8, 0x55, 0xf7);
const PINK: (u8, u8, u8) = (0xec, 0x48, 0x99);

/// The arc opens at the bottom: starts at 7:30 and sweeps three quarters round.
const START: f32 = 0.75 * PI;
const SWEEP: f32 = 1.5 * PI;

pub struct Gauge {
    pub load: f32,
}

/// Purple at 0 %, pink at 100 %.
fn blend(share: f32) -> Color {
    let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * share) / 255.0;
    Color::from_rgb(mix(PURPLE.0, PINK.0), mix(PURPLE.1, PINK.1), mix(PURPLE.2, PINK.2))
}

impl<Message> canvas::Program<Message> for Gauge {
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
        let center = frame.center();
        let width = 6.0;
        let radius = (bounds.width.min(bounds.height) / 2.0 - width).max(1.0);
        let share = (self.load / 100.0).clamp(0.0, 1.0);

        let arc = |sweep: f32| {
            canvas::Path::new(|path| {
                path.arc(canvas::path::Arc {
                    center,
                    radius,
                    start_angle: Radians(START),
                    end_angle: Radians(START + sweep),
                });
            })
        };
        let stroke = |color| canvas::Stroke::default().with_width(width).with_color(color);

        frame.stroke(&arc(SWEEP), stroke(TRACK));
        if share > 0.005 {
            frame.stroke(&arc(SWEEP * share), stroke(blend(share)));
        }
        frame.fill_text(canvas::Text {
            content: format!("{:.0}%", self.load),
            position: center,
            color: TEXT,
            size: (radius * 0.55).into(),
            align_x: iced::widget::text::Alignment::Center,
            align_y: alignment::Vertical::Center,
            ..Default::default()
        });
        vec![frame.into_geometry()]
    }
}
