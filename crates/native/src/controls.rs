//! Buttons: the bar pinned to the end of the strip, and the menu that flies in
//! above it.

use iced::widget::{button, column, container, float, row, text, Column, Row, Space};
use iced::{Alignment, Border, Element, Length, Theme, Vector};

use crate::cards::{Style, GAP, LETTER};
use crate::icons::{icon, Icon};

pub fn button_style(
    look: &Style,
    on: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style + 'static {
    let (rest, hover, text_color) = if !on {
        (look.button_off(), look.button_hover, look.faded())
    } else {
        (look.button_fill(), look.button_lit(), look.on_button())
    };
    let radius = if look.cyber { 0.0 } else { look.corner.min(6.0) };
    move |_theme, status| {
        let lit = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(if lit { hover.into() } else { rest.into() }),
            text_color,
            border: Border { radius: radius.into(), ..Default::default() },
            ..Default::default()
        }
    }
}

/// A button with a symbol, a label or both, as large as asked.
fn labelled<'a, M: Clone + 'a>(
    look: &Style,
    symbol: Option<Icon>,
    label: &str,
    on: bool,
    (width, height): (f32, f32),
    message: M,
) -> Element<'a, M> {
    let color = if on { look.on_button() } else { look.faded() };
    let mark = (height - 10.0).clamp(8.0, 14.0);
    let used = if symbol.is_some() { mark + 4.0 } else { 0.0 };
    let letters = label.chars().count().max(1) as f32;
    let size = 11.0_f32.min((width - used - 4.0) / (letters * LETTER)).max(6.0);
    let mut content = Row::new().spacing(4).align_y(Alignment::Center);
    if let Some(symbol) = symbol {
        content = content.push(icon(symbol, color, mark, mark));
    }
    if !label.is_empty() {
        content = content.push(
            text(label.to_string())
                .size(size)
                .font(look.font)
                .wrapping(text::Wrapping::None),
        );
    }
    button(container(content).center_x(Length::Fill).center_y(Length::Fill))
        .width(width)
        .height(height)
        .padding(0)
        .style(button_style(look, on))
        .on_press(message)
        .into()
}

/// The fan buttons, when CoolerControl is set up.
pub struct FanButtons<M> {
    /// "Boost", or the time left.
    pub label: String,
    pub auto: bool,
    pub boost: M,
    pub toggle_auto: M,
}

/// Width of the bar at the end of a top or bottom strip.
const BAR_WIDTH: f32 = 76.0;
const MENU_HEIGHT: f32 = 26.0;

/// How much of the strip's length the pinned bar takes.
pub fn bar_length(fans: bool, vertical: bool) -> f32 {
    match (vertical, fans) {
        (true, true) => 11.0 + 24.0 + 22.0 + MENU_HEIGHT + 3.0 * 3.0,
        (true, false) => MENU_HEIGHT,
        (false, true) => BAR_WIDTH,
        (false, false) => 34.0,
    }
}

/// The bar that stays put: fan controls, then the menu button.
pub fn bar<'a, M: Clone + 'a>(
    look: &Style,
    fans: Option<FanButtons<M>>,
    menu_open: bool,
    menu: M,
    cross: f32,
    vertical: bool,
) -> Element<'a, M> {
    let symbol = if menu_open { Icon::Close } else { Icon::Menu };
    let on_look = look;
    let menu_button = |size| labelled(on_look, Some(symbol), "", true, size, menu.clone());
    let Some(fans) = fans else {
        return if vertical {
            menu_button((cross, MENU_HEIGHT))
        } else {
            menu_button((34.0, cross))
        };
    };
    let auto = if fans.auto { "Auto boost: on" } else { "Auto boost: off" };
    if vertical {
        column![
            text("FANS").size(9).font(look.font).color(look.dim).height(11),
            labelled(look, Some(Icon::Fan), &fans.label, true, (cross, 24.0), fans.boost),
            labelled(look, None, auto, fans.auto, (cross, 22.0), fans.toggle_auto),
            menu_button((cross, MENU_HEIGHT)),
        ]
        .spacing(3)
        .align_x(Alignment::Center)
        .into()
    } else {
        let height = ((cross - 4.0) / 3.0).max(12.0);
        column![
            labelled(look, Some(Icon::Fan), &fans.label, true, (BAR_WIDTH, height), fans.boost),
            labelled(look, None, auto, fans.auto, (BAR_WIDTH, height), fans.toggle_auto),
            menu_button((BAR_WIDTH, height)),
        ]
        .spacing(2)
        .into()
    }
}

/// One line of the menu: one button, or a button and a small one after it.
pub struct Item<M> {
    pub label: String,
    pub on: bool,
    pub message: M,
    /// The arrow that moves a card earlier.
    pub extra: Option<(&'static str, M)>,
}

/// Time between one button starting to fly in and the next, and how long each takes.
const STAGGER: f32 = 30.0;
const FLIGHT: f32 = 170.0;

/// How long the whole menu takes to arrive, in milliseconds.
pub fn arrival(items: usize) -> f32 {
    items as f32 * STAGGER + FLIGHT
}

/// The menu, `elapsed` milliseconds after it was opened. Buttons stack up from
/// the end where the menu button is, and fly in one by one from `from`.
pub fn menu<'a, M: Clone + 'a>(
    look: &Style,
    items: Vec<Item<M>>,
    elapsed: f32,
    (cross, room): (f32, f32),
    vertical: bool,
    from: f32,
) -> Element<'a, M> {
    let count = items.len().max(1) as f32;
    let each = (room - GAP * (count - 1.0)) / count;
    let each = if vertical { each.clamp(14.0, 30.0) } else { each.clamp(30.0, 150.0) };
    let total = items.len();
    let buttons = items.into_iter().enumerate().map(|(index, item)| {
        // The one next to the menu button goes first.
        let order = (total - 1 - index) as f32;
        let progress = ((elapsed - order * STAGGER) / FLIGHT).clamp(0.0, 1.0);
        let left = (1.0 - progress).powi(3);
        let (width, height) = if vertical { (cross, each) } else { (each, cross.min(40.0)) };
        let one: Element<'a, M> = match item.extra {
            None => labelled(look, None, &item.label, item.on, (width, height), item.message),
            Some((arrow, pressed)) if vertical => row![
                labelled(look, None, &item.label, item.on, (width - 20.0, height), item.message),
                labelled(look, None, arrow, item.on, (18.0, height), pressed),
            ]
            .spacing(2)
            .into(),
            Some((arrow, pressed)) => column![
                labelled(look, None, &item.label, item.on, (width, height * 0.6), item.message),
                labelled(look, None, arrow, item.on, (width, height * 0.4), pressed),
            ]
            .spacing(2)
            .into(),
        };
        let shift = if vertical {
            Vector::new(left * from * (cross + 16.0), 0.0)
        } else {
            Vector::new(0.0, left * from * (cross + 16.0))
        };
        float(one).translate(move |_, _| shift).into()
    });
    if vertical {
        Column::with_children(
            std::iter::once(Space::new().height(Length::Fill).into()).chain(buttons),
        )
        .spacing(GAP)
        .width(cross)
        .into()
    } else {
        Row::with_children(std::iter::once(Space::new().width(Length::Fill).into()).chain(buttons))
            .spacing(GAP)
            .align_y(Alignment::Center)
            .into()
    }
}
