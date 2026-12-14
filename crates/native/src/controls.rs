//! Buttons: the bar pinned to the end of the strip, and the theme tiles.

use iced::widget::{button, canvas, column, container, float, text, Row};
use iced::{Alignment, Border, Element, Length, Theme, Vector};

use crate::art;
use crate::cards::{Style, Swatch, LETTER};
use crate::icons::{icon, Icon};

/// How round a theme's buttons are. On a Mac the menu button sits in the
/// window's rounded corner, so it has to be round enough to stay inside it.
pub fn radius(look: &Style) -> f32 {
    match (look.cyber, cfg!(target_os = "macos")) {
        (true, _) => 0.0,
        (false, true) => 10.0,
        (false, false) => look.corner.min(6.0),
    }
}

pub fn button_style(
    look: &Style,
    on: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style + 'static {
    let (rest, hover, text_color) = if !on {
        (look.button_off(), look.button_hover, look.faded())
    } else {
        (look.button_fill(), look.button_lit(), look.on_button())
    };
    let radius = radius(look);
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

/// Time between one part of the menu starting to fly in and the next, and how
/// long each takes.
const STAGGER: f32 = 30.0;
const FLIGHT: f32 = 170.0;

/// How long this many parts take to arrive, in milliseconds.
pub fn arrival(parts: usize) -> f32 {
    parts as f32 * STAGGER + FLIGHT
}

/// Where the parts of the menu are while they fly in.
#[derive(Clone, Copy)]
pub struct Flight {
    /// Milliseconds since they set off.
    pub elapsed: f32,
    /// How far out they start.
    pub distance: f32,
    /// Across the screen, rather than up or down it.
    pub sideways: bool,
    /// -1 from the left or top, 1 from the right or bottom.
    pub from: f32,
}

impl Flight {
    /// `order` 0 goes first: it is the one next to the menu button.
    pub fn fly<'a, M: 'a>(
        self,
        order: usize,
        one: impl Into<Element<'a, M>>,
    ) -> Element<'a, M> {
        let progress = ((self.elapsed - order as f32 * STAGGER) / FLIGHT).clamp(0.0, 1.0);
        let left = (1.0 - progress).powi(3);
        let across = left * self.from * self.distance;
        let shift =
            if self.sideways { Vector::new(across, 0.0) } else { Vector::new(0.0, across) };
        float(one).translate(move |_, _| shift).into()
    }
}

/// A button that is one of a set: the chosen one is ringed. `bright` keeps the
/// others' lettering as clear as the chosen one's.
pub fn chip<'a, M: Clone + 'a>(
    look: &Style,
    label: impl ToString,
    chosen: bool,
    bright: bool,
    (width, height): (Length, f32),
    message: M,
) -> Element<'a, M> {
    let (rest, lit) = (look.button, look.button_hover);
    let (ring, strong, quiet) = (look.arc_from, look.text, look.dim);
    let radius = radius(look);
    let label = label.to_string();
    // Smaller where the word would not fit.
    let size = match width {
        Length::Fixed(width) => 11.0_f32.min((width - 4.0) / (label.len() as f32 * LETTER)).max(6.0),
        _ => 11.0,
    };
    button(
        container(text(label).size(size).font(look.font).wrapping(text::Wrapping::None))
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .width(width)
    .height(height)
    .padding(0)
    .style(move |_theme, status| {
        let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(if chosen || over { lit } else { rest }.into()),
            text_color: if chosen || over || bright { strong } else { quiet },
            border: Border {
                radius: radius.into(),
                width: if chosen { 1.5 } else { 0.0 },
                color: ring,
            },
            ..Default::default()
        }
    })
    .on_press(message)
    .into()
}

/// A theme to choose, shown as a tile.
pub struct Tile<'a, M> {
    pub style: &'a Style,
    pub name: String,
    pub chosen: bool,
    /// Nothing to preview yet.
    pub unset: bool,
    pub message: M,
}

pub fn tile<'a, M: Clone + 'a>(one: Tile<'a, M>, (width, height): (f32, f32)) -> Element<'a, M> {
    let style = one.style;
    let (chosen, background) = (one.chosen, style.background);
    let (ring, quiet, hover) = (style.arc_to, style.border, style.dim);
    let radius = if style.cyber { 0.0 } else { style.corner.min(8.0) };
    let card = canvas(Swatch { style, name: one.name, unset: one.unset })
        .width(Length::Fill)
        .height(Length::Fill);
    // With the theme's picture behind, as the strip will have it.
    let picture = if one.unset { card.into() } else { art::behind(style, card.into()) };
    button(picture)
        .width(width)
        .height(height)
        .padding(3)
        .on_press(one.message)
        .style(move |_theme, status| {
            let lit = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let (color, thick) = match (chosen, lit) {
                (true, _) => (ring, 2.0),
                (false, true) => (hover, 1.0),
                (false, false) => (quiet, 1.0),
            };
            button::Style {
                background: Some(background.into()),
                border: Border { radius: radius.into(), width: thick, color },
                ..Default::default()
            }
        })
        .into()
}
