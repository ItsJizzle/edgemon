//! Small symbols, drawn rather than written, so they do not depend on the font.

use iced::widget::canvas;
use iced::{mouse, Color, Element, Point, Rectangle, Renderer, Size, Theme};

#[derive(Debug, Clone, Copy)]
pub enum Icon {
    Previous,
    Play,
    Pause,
    Next,
    /// Stands in for a missing picture.
    Note,
    /// Three bars: the menu.
    Menu,
    Close,
    /// A fan, for the fan controls.
    Fan,
}

struct Shape(Icon, Color);

pub fn icon<'a, M: 'a>(shape: Icon, color: Color, width: f32, height: f32) -> Element<'a, M> {
    canvas(Shape(shape, color)).width(width).height(height).into()
}

impl<M> canvas::Program<M> for Shape {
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
        let Shape(icon, color) = *self;
        // Everything is laid out in a square of side `s` in the middle.
        let s = bounds.width.min(bounds.height);
        let (left, top) = ((bounds.width - s) / 2.0, (bounds.height - s) / 2.0);
        let at = |x: f32, y: f32| Point::new(left + x * s, top + y * s);
        let line = canvas::Stroke::default()
            .with_width((s * 0.12).max(1.5))
            .with_color(color)
            .with_line_cap(canvas::LineCap::Round);
        let triangle = |frame: &mut canvas::Frame, base: f32, tip: f32| {
            let path = canvas::Path::new(|p| {
                p.move_to(at(base, 0.1));
                p.line_to(at(tip, 0.5));
                p.line_to(at(base, 0.9));
                p.close();
            });
            frame.fill(&path, color);
        };
        let bar = |frame: &mut canvas::Frame, x: f32, wide: f32| {
            frame.fill_rectangle(at(x, 0.1), Size::new(wide * s, 0.8 * s), color);
        };
        match icon {
            Icon::Play => triangle(&mut frame, 0.2, 0.9),
            Icon::Pause => {
                bar(&mut frame, 0.18, 0.22);
                bar(&mut frame, 0.6, 0.22);
            }
            Icon::Previous => {
                bar(&mut frame, 0.1, 0.16);
                triangle(&mut frame, 0.9, 0.26);
            }
            Icon::Next => {
                triangle(&mut frame, 0.1, 0.74);
                bar(&mut frame, 0.74, 0.16);
            }
            Icon::Note => {
                frame.fill(&canvas::Path::circle(at(0.4, 0.68), 0.11 * s), color);
                frame.fill_rectangle(at(0.46, 0.25), Size::new(0.05 * s, 0.43 * s), color);
                frame.fill_rectangle(at(0.46, 0.25), Size::new(0.2 * s, 0.09 * s), color);
            }
            Icon::Menu => {
                for y in [0.22, 0.5, 0.78] {
                    frame.stroke(&canvas::Path::line(at(0.1, y), at(0.9, y)), line);
                }
            }
            Icon::Close => {
                frame.stroke(&canvas::Path::line(at(0.18, 0.18), at(0.82, 0.82)), line);
                frame.stroke(&canvas::Path::line(at(0.82, 0.18), at(0.18, 0.82)), line);
            }
            Icon::Fan => {
                // Four swept blades round a hub.
                for blade in 0..4 {
                    let turn = blade as f32 * std::f32::consts::FRAC_PI_2;
                    let point = |angle: f32, radius: f32| {
                        let a = turn + angle;
                        at(0.5 + radius * a.cos(), 0.5 + radius * a.sin())
                    };
                    let path = canvas::Path::new(|p| {
                        p.move_to(at(0.5, 0.5));
                        p.quadratic_curve_to(point(-0.35, 0.52), point(0.35, 0.48));
                        p.quadratic_curve_to(point(0.95, 0.36), at(0.5, 0.5));
                        p.close();
                    });
                    frame.fill(&path, color);
                }
                frame.fill(&canvas::Path::circle(at(0.5, 0.5), 0.1 * s), color);
            }
        }
        vec![frame.into_geometry()]
    }
}
