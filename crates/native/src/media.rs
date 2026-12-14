//! The media card. Its buttons have to be clickable, so unlike the other cards
//! it is built from widgets rather than painted in one go.

use edgemon_core::media::{Control, Playing};
use iced::widget::image::Handle;
use iced::widget::{button, canvas, column, container, image, row, text, Space};
use iced::{mouse, Alignment, Border, Color, ContentFit, Element, Length, Point, Rectangle, Renderer, Size, Theme};

use crate::cards::{Style, LETTER, LINE, PAD};

/// Height of the row of buttons at full size.
const BUTTONS: f32 = 20.0;
/// Width beside the picture in a top or bottom strip.
const BESIDE: f32 = 132.0;
const SPACE: f32 = 4.0;

/// What the card needs to know.
#[derive(Debug, Clone, PartialEq)]
pub struct Song {
    title: String,
    artist: String,
    playing: bool,
    can: [bool; 3],
}

impl Song {
    pub fn new(p: &Playing) -> Self {
        Self {
            title: p.title.clone(),
            artist: p.artist.clone(),
            playing: p.playing,
            can: [p.can_previous, p.can_play_pause, p.can_next],
        }
    }
}

/// (width, height) of the contents, inside the card's edge.
pub fn size(song: Option<&Song>, room: f32, vertical: bool) -> (f32, f32) {
    match (song, vertical) {
        (Some(_), true) => (room, room + SPACE + 2.0 * LINE + BUTTONS),
        (Some(_), false) => (room + SPACE + BESIDE, room),
        (None, true) => (room, 2.0 * LINE),
        (None, false) => (96.0, room),
    }
}

/// Cut to what fits in `width`, with an ellipsis to show there was more.
fn shorten(content: &str, width: f32, size: f32) -> String {
    let room = (width / (size * LETTER)).floor().max(1.0) as usize;
    if content.chars().count() <= room {
        return content.to_string();
    }
    let kept: String = content.chars().take(room.saturating_sub(1)).collect();
    format!("{}…", kept.trim_end())
}

fn line<'a, M: 'a>(content: String, style: &Style, color: Color, k: f32, width: f32) -> Element<'a, M> {
    text(content)
        .size(11.0 * k)
        .font(style.font)
        .color(color)
        .wrapping(text::Wrapping::None)
        .width(width)
        .height(LINE * k)
        .center()
        .into()
}

pub fn view<'a, M: Clone + 'a>(
    song: Option<&Song>,
    art: Option<&Handle>,
    style: &Style,
    k: f32,
    (width, height): (f32, f32),
    vertical: bool,
    on_press: impl Fn(Control) -> M,
) -> Element<'a, M> {
    let inner = (width - 2.0 * PAD) * k;
    let content: Element<'a, M> = match song {
        None => column![
            line(shorten("Nothing", inner, 11.0 * k), style, style.dim, k, inner),
            line(shorten("playing", inner, 11.0 * k), style, style.dim, k, inner),
        ]
        .into(),
        Some(song) => {
            let side = if vertical { inner } else { (height - 2.0 * PAD) * k };
            let picture: Element<'a, M> = match art {
                Some(handle) => image(handle.clone())
                    .width(side)
                    .height(side)
                    .content_fit(ContentFit::Contain)
                    .into(),
                None => icon(Icon::Note, style.dim, side, side),
            };
            let room = if vertical { inner } else { BESIDE * k };
            let press = |control: Control, shape: Icon, can: bool| {
                let color = if can { style.text } else { Color { a: 0.35, ..style.dim } };
                let (rest, hover, radius) = (style.button, style.button_hover, style.corner.min(6.0));
                let border = style.border;
                let across = (room - 4.0 * k) / 3.0;
                let glyph = icon(shape, color, across.min(BUTTONS * k), (BUTTONS - 8.0) * k);
                button(container(glyph).center_x(Length::Fill).center_y(Length::Fill))
                    .width(across)
                    .height(BUTTONS * k)
                    .padding(0)
                    .style(move |_: &Theme, status| {
                        let lit = matches!(status, button::Status::Hovered | button::Status::Pressed);
                        button::Style {
                            background: Some(if lit { hover.into() } else { rest.into() }),
                            border: Border { color: border, width: 1.0, radius: radius.into() },
                            ..Default::default()
                        }
                    })
                    .on_press_maybe(can.then(|| on_press(control)))
            };
            let middle = if song.playing { Icon::Pause } else { Icon::Play };
            let buttons = row![
                press(Control::Previous, Icon::Previous, song.can[0]),
                press(Control::PlayPause, middle, song.can[1]),
                press(Control::Next, Icon::Next, song.can[2]),
            ]
            .spacing(2.0 * k);
            let words = column![
                line(shorten(&song.title, room, 11.0 * k), style, style.text, k, room),
                line(shorten(&song.artist, room, 11.0 * k), style, style.dim, k, room),
                buttons,
            ]
            .align_x(Alignment::Center);
            if vertical {
                column![picture, Space::new().height(SPACE * k), words]
                    .align_x(Alignment::Center)
                    .into()
            } else {
                row![picture, Space::new().width(SPACE * k), words]
                    .align_y(Alignment::Center)
                    .into()
            }
        }
    };
    let (panel, border, radius) = (style.panel, style.border, style.corner * k);
    container(content)
        .center_x(width * k)
        .center_y(height * k)
        .clip(true)
        .style(move |_| container::Style {
            background: Some(panel.into()),
            border: Border { color: border, width: 1.0, radius: radius.into() },
            ..Default::default()
        })
        .into()
}

#[derive(Debug, Clone, Copy)]
enum Icon {
    Previous,
    Play,
    Pause,
    Next,
    /// Stands in for a missing picture.
    Note,
}

/// Drawn rather than written, so it does not depend on the font having symbols.
struct Shape(Icon, Color);

fn icon<'a, M: 'a>(shape: Icon, color: Color, width: f32, height: f32) -> Element<'a, M> {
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
        }
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_titles_end_in_an_ellipsis() {
        assert_eq!(shorten("Short", 100.0, 10.0), "Short");
        assert_eq!(shorten("A much longer title", 62.0, 10.0), "A much lo…");
    }
}
