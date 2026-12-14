//! The media card. Its buttons have to be clickable, so unlike the other cards
//! it is built from widgets rather than painted in one go.

use edgemon_core::media::{Control, Playing};
use iced::widget::image::Handle;
use iced::widget::{button, column, container, image, row, stack, text, Space};
use iced::{Alignment, Color, ContentFit, Element, Length};

use crate::cards::{self, Style, LETTER, LINE, PAD};
use crate::controls::button_style;
use crate::icons::{icon, Icon};

/// Height of the row of buttons at full size.
const BUTTONS: f32 = 20.0;
/// Width beside the picture when there is room to put them side by side.
pub const BESIDE: f32 = 132.0;
pub const SPACE: f32 = 4.0;
/// Title, artist and buttons under the picture.
pub const UNDER: f32 = 2.0 * LINE + BUTTONS;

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

/// The card filling `width` by `height` points, with text at scale `k`.
pub fn view<'a, M: Clone + 'a>(
    song: Option<&Song>,
    art: Option<&Handle>,
    style: &'a Style,
    k: f32,
    (width, height): (f32, f32),
    // Picked up to be dragged: outlined.
    lifted: bool,
    on_press: impl Fn(Control) -> M,
) -> Element<'a, M> {
    let inner = (width - 2.0 * PAD * k).max(1.0);
    let tall = (height - 2.0 * PAD * k).max(1.0);
    let content: Element<'a, M> = match song {
        None => column![
            line(shorten("Nothing", inner, 11.0 * k), style, style.dim, k, inner),
            line(shorten("playing", inner, 11.0 * k), style, style.dim, k, inner),
        ]
        .into(),
        Some(song) => {
            let beside = inner >= 1.9 * tall;
            let side = if beside {
                tall.min(inner * 0.4)
            } else {
                inner.min(tall - UNDER * k - SPACE * k)
            };
            let room = if beside { inner - side - SPACE * k } else { inner };
            // Too small a space for a picture is better left to the words.
            let picture: Option<Element<'a, M>> = (side >= 20.0).then(|| match art {
                Some(handle) => image(handle.clone())
                    .width(side)
                    .height(side)
                    .content_fit(ContentFit::Contain)
                    .into(),
                None => icon(Icon::Note, style.dim, side, side),
            });
            let press = |control: Control, shape: Icon, can: bool| {
                let color = if can { style.on_button() } else { style.faded() };
                let across = (room - 4.0 * k) / 3.0;
                let glyph = icon(shape, color, across.min(BUTTONS * k), (BUTTONS - 8.0) * k);
                button(container(glyph).center_x(Length::Fill).center_y(Length::Fill))
                    .width(across)
                    .height(BUTTONS * k)
                    .padding(0)
                    .style(button_style(style, can))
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
            match picture {
                None => words.into(),
                Some(picture) if beside => {
                    row![picture, Space::new().width(SPACE * k), words]
                        .align_y(Alignment::Center)
                        .into()
                }
                Some(picture) => column![picture, Space::new().height(SPACE * k), words]
                    .align_x(Alignment::Center)
                    .into(),
            }
        }
    };
    if style.cyber {
        // The same cut plate as the drawn cards, behind the widgets.
        let words = container(content).center_x(width).center_y(height).clip(true);
        let color = style.arc_from;
        let words = words.style(move |_| container::Style {
            border: iced::Border { width: if lifted { 2.0 * k } else { 0.0 }, color, ..Default::default() },
            ..Default::default()
        });
        return stack![cards::plate(style, k, width, height), words].into();
    }
    let background = style.panel;
    let radius = style.corner * k;
    let edge = if lifted { 2.0 * k } else { 0.0 };
    let color = style.arc_from;
    container(content)
        .center_x(width)
        .center_y(height)
        .clip(true)
        .style(move |_| container::Style {
            background: Some(background.into()),
            border: iced::Border { radius: radius.into(), width: edge, color },
            ..Default::default()
        })
        .into()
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
