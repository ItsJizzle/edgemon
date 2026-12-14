//! Buttons: the bar pinned to the end of the strip, and the menu that flies in
//! above it.

use iced::widget::{button, canvas, column, container, float, row, text, Column, Row, Space};
use iced::{Alignment, Border, Element, Length, Theme, Vector};

use crate::cards::{Style, Swatch, GAP, LETTER};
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

/// One menu line as a widget of this size.
fn line<'a, M: Clone + 'a>(
    look: &Style,
    item: Item<M>,
    (width, height): (f32, f32),
    vertical: bool,
) -> Element<'a, M> {
    match item.extra {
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
    }
}

/// Where each part of the menu is while it flies in.
#[derive(Clone, Copy)]
struct Flight {
    /// Milliseconds since the menu was opened.
    elapsed: f32,
    cross: f32,
    vertical: bool,
    from: f32,
}

impl Flight {
    /// `order` 0 goes first: it is the one next to the menu button.
    fn fly<'a, M: 'a>(self, order: usize, one: impl Into<Element<'a, M>>) -> Element<'a, M> {
        let progress = ((self.elapsed - order as f32 * STAGGER) / FLIGHT).clamp(0.0, 1.0);
        let left = (1.0 - progress).powi(3);
        let across = left * self.from * (self.cross + 16.0);
        let shift = if self.vertical { Vector::new(across, 0.0) } else { Vector::new(0.0, across) };
        float(one).translate(move |_, _| shift).into()
    }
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
    let flight = Flight { elapsed, cross, vertical, from };
    let total = items.len();
    let buttons = items.into_iter().enumerate().map(|(index, item)| {
        let size = if vertical { (cross, each) } else { (each, cross.min(40.0)) };
        flight.fly(total - 1 - index, line(look, item, size, vertical))
    });
    stack(buttons.collect(), cross, vertical)
}

/// Parts of the menu in a line, pushed up against the menu button.
fn stack<'a, M: 'a>(parts: Vec<Element<'a, M>>, cross: f32, vertical: bool) -> Element<'a, M> {
    if vertical {
        Column::with_children(std::iter::once(Space::new().height(Length::Fill).into()).chain(parts))
            .spacing(GAP)
            .width(cross)
            .into()
    } else {
        Row::with_children(std::iter::once(Space::new().width(Length::Fill).into()).chain(parts))
            .spacing(GAP)
            .align_y(Alignment::Center)
            .into()
    }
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

fn tile<'a, M: Clone + 'a>(one: Tile<'a, M>, (width, height): (f32, f32)) -> Element<'a, M> {
    let style = one.style;
    let (chosen, background) = (one.chosen, style.background);
    let (ring, quiet, hover) = (style.arc_to, style.border, style.dim);
    let radius = if style.cyber { 0.0 } else { style.corner.min(8.0) };
    let picture = canvas(Swatch { style, name: one.name, unset: one.unset })
        .width(Length::Fill)
        .height(Length::Fill);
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

/// The size of each tile, and how many sit side by side, on a side strip.
pub fn tile_grid(count: usize, buttons: usize, (cross, room): (f32, f32)) -> (usize, f32, f32) {
    let free = room - buttons as f32 * (BUTTON + GAP);
    // More columns when the strip is wide, or the tiles would be squashed.
    let mut columns = if cross >= 130.0 { 2 } else { 1 };
    loop {
        let rows = count.div_ceil(columns).max(1);
        let width = (cross - GAP * (columns as f32 - 1.0)) / columns as f32;
        let height = (free / rows as f32 - GAP).min(width).min(100.0);
        if height >= 44.0 || width < 90.0 {
            return (columns, width, height.max(22.0));
        }
        columns += 1;
    }
}

/// Height of the buttons above and below the tiles.
const BUTTON: f32 = 26.0;

/// The theme page: Back, a tile for every theme, then the other buttons.
pub fn looks<'a, M: Clone + 'a>(
    look: &Style,
    back: Item<M>,
    tiles: Vec<Tile<'a, M>>,
    after: Vec<Item<M>>,
    elapsed: f32,
    (cross, room): (f32, f32),
    vertical: bool,
    from: f32,
) -> Element<'a, M> {
    let flight = Flight { elapsed, cross, vertical, from };
    // What is nearest the menu button flies in first.
    let mut order = 1 + tiles.len() + after.len();
    let mut next = move || {
        order -= 1;
        order
    };
    let mut parts = Vec::new();
    if vertical {
        let (columns, width, height) = tile_grid(tiles.len(), 1 + after.len(), (cross, room));
        parts.push(flight.fly(next(), line(look, back, (cross, BUTTON), true)));
        let mut tiles = tiles.into_iter().peekable();
        while tiles.peek().is_some() {
            let side_by_side = tiles.by_ref().take(columns);
            let row = side_by_side.map(|one| flight.fly(next(), tile(one, (width, height))));
            parts.push(Row::with_children(row.collect::<Vec<_>>()).spacing(GAP).into());
        }
        for item in after {
            parts.push(flight.fly(next(), line(look, item, (cross, BUTTON), true)));
        }
    } else {
        let count = tiles.len().max(1) as f32;
        let (back_width, side_width) = (48.0, 92.0);
        let free = room - back_width - side_width - 2.0 * GAP;
        let width = (free / count - GAP).clamp(30.0, 104.0);
        parts.push(flight.fly(next(), line(look, back, (back_width, cross.min(40.0)), false)));
        for one in tiles {
            parts.push(flight.fly(next(), tile(one, (width, cross))));
        }
        // The other buttons share one column.
        let each = (cross - 2.0 * (after.len().max(1) as f32 - 1.0)) / after.len().max(1) as f32;
        let column: Vec<Element<'a, M>> = after
            .into_iter()
            .map(|item| flight.fly(next(), line(look, item, (side_width, each.min(30.0)), false)))
            .collect();
        parts.push(Column::with_children(column).spacing(2).into());
    }
    stack(parts, cross, vertical)
}
