//! The app switcher card: a square button with the icon of each running app.
//! Pressing one brings that app forward on the screen it is already on.

use std::cell::RefCell;
use std::collections::HashMap;

use edgemon_core::sensors::RunningApp;
use iced::widget::image::Handle;
use iced::widget::{button, column, container, image, row, text};
use iced::{Alignment, Border, Color, ContentFit, Element, Length};

use crate::cards::{self, Style, PAD};
use crate::controls::radius;

/// A button's side at full size, and the largest it grows to.
pub const SIDE: f32 = 40.0;
const MOST: f32 = 56.0;
const BETWEEN: f32 = 4.0;

/// How many columns give the largest buttons for `count` apps in this room.
pub fn columns(count: usize, width: f32, height: f32) -> (usize, f32) {
    let mut best = (1, 0.0_f32);
    for columns in 1..=count.max(1) {
        let rows = count.max(1).div_ceil(columns);
        let side = (width / columns as f32).min(height / rows as f32);
        if side > best.1 {
            best = (columns, side);
        }
    }
    best
}

thread_local! {
    /// Each icon is made ready once, not on every redraw.
    static READY: RefCell<HashMap<u64, Handle>> = RefCell::default();
}

fn handle(app: &RunningApp) -> Option<Handle> {
    let icon = app.icon.as_ref()?;
    Some(READY.with_borrow_mut(|ready| {
        ready
            .entry(icon.id)
            .or_insert_with(|| {
                Handle::from_rgba(icon.width, icon.height, icon.pixels.to_vec())
            })
            .clone()
    }))
}

/// The card filling `width` by `height` points.
pub fn view<'a, M: Clone + 'a>(
    apps: &[RunningApp],
    style: &'a Style,
    k: f32,
    (width, height): (f32, f32),
    on_press: impl Fn(u32) -> M,
) -> Element<'a, M> {
    let inner = (width - 2.0 * PAD).max(1.0);
    let tall = (height - 2.0 * PAD).max(1.0);
    let (across, side) = columns(apps.len(), inner, tall);
    let side = side.min(MOST * k.max(1.0)).floor();
    let gap = (BETWEEN * k).min(side * 0.15);
    let rows = apps.chunks(across).map(|line| {
        let buttons = line.iter().map(|app| {
            let square = side - gap;
            let picture: Element<'a, M> = match handle(app) {
                Some(handle) => image(handle)
                    .width(square * 0.82)
                    .height(square * 0.82)
                    .content_fit(ContentFit::Contain)
                    .into(),
                // No icon to be had: its first letter.
                None => text(app.name.chars().take(1).collect::<String>())
                    .size(square * 0.5)
                    .font(style.font)
                    .color(style.text)
                    .into(),
            };
            let (active, lit, hover) = (app.active, style.button_fill(), style.button_hover);
            let round = radius(style).min(square * 0.25);
            let ring = style.arc_from;
            button(container(picture).center_x(Length::Fill).center_y(Length::Fill))
                .width(square)
                .height(square)
                .padding(0)
                .on_press(on_press(app.pid))
                .style(move |_, status| {
                    let held = matches!(
                        status,
                        button::Status::Hovered | button::Status::Pressed
                    );
                    let fill = if held {
                        hover
                    } else if active {
                        lit
                    } else {
                        Color::TRANSPARENT
                    };
                    button::Style {
                        background: Some(fill.into()),
                        // The app in front is ringed.
                        border: Border {
                            radius: round.into(),
                            width: if active { 1.5 } else { 0.0 },
                            color: ring,
                        },
                        ..Default::default()
                    }
                })
                .into()
        });
        row(buttons.collect::<Vec<Element<'a, M>>>()).spacing(gap).into()
    });
    let grid = column(rows.collect::<Vec<Element<'a, M>>>())
        .spacing(gap)
        .align_x(Alignment::Center);
    if style.cyber {
        let buttons = container(grid).center_x(width).center_y(height).clip(true);
        return iced::widget::stack![cards::plate(style, k, width, height), buttons].into();
    }
    let background = style.panel;
    let corner = style.card_corner(k);
    container(grid)
        .center_x(width)
        .center_y(height)
        .clip(true)
        .style(move |_| container::Style {
            background: Some(background.into()),
            border: Border { radius: corner.into(), ..Default::default() },
            ..Default::default()
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_are_as_large_as_the_card_allows() {
        assert_eq!(columns(6, 64.0, 400.0).0, 1, "a slim side strip");
        assert_eq!(columns(6, 400.0, 48.0).0, 6, "a slim top strip");
        assert_eq!(columns(6, 120.0, 180.0).0, 2);
        let (across, side) = columns(20, 64.0, 200.0);
        assert!(across > 1 && side >= 20.0, "crowded: {across} {side}");
    }
}
