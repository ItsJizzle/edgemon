//! What is on the strip, the same on every system: the cards or the menu, with
//! the fan and menu buttons pinned at the end. The window around it belongs to
//! `app.rs` (Linux) and `mac.rs`.

use std::time::{Duration, Instant};

use edgemon_core::config::{Card, Config, Dial};
use edgemon_core::history::History;
use edgemon_core::media::{Control, Playing};
use edgemon_core::sensors::Reading;
use edgemon_core::{Command, Controller, Edge};
use iced::widget::{container, image, Column, Row};
use iced::{Alignment, Element, Length, Size};

use crate::graph;
use crate::cards::{self, Style, GAP};
use crate::controls::{self, FanButtons, Item};

/// What the strip is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    Closed,
    Main,
    /// Choosing which cards to show, and their order.
    Cards,
    /// What each dial shows.
    Dials,
    /// Which cards are line graphs.
    Graphs,
    /// Theme and size.
    Look,
    /// Where the strip sits.
    Window,
}

/// Something pressed on the strip.
#[derive(Debug, Clone)]
pub enum Action {
    Menu(Menu),
    Command(Command),
    Media(Control),
}

/// Everything needed to draw the strip.
pub struct Scene<'a> {
    pub config: &'a Config,
    pub look: &'a Style,
    pub reading: &'a Reading,
    /// Earlier readings, for graphs.
    pub history: &'a History,
    pub playing: Option<&'a Playing>,
    pub art: Option<&'a image::Handle>,
    pub menu: Menu,
    pub menu_opened: Instant,
    /// The Boost button's label, when fan control is set up.
    pub fans: Option<String>,
    /// The cards this build can fill.
    pub offered: &'a [Card],
    /// Whether other windows can be kept out from under the strip.
    pub can_reserve: bool,
}

/// The cards (or the menu), with the fan and menu buttons pinned at the end.
pub fn view<'a>(scene: Scene<'a>, size: Size) -> Element<'a, Action> {
    let config = scene.config;
    let vertical = config.edge.is_vertical();
    let cross = config.thickness.saturating_sub(8) as f32;
    let look = scene.look;

    let fans = scene.fans.clone().map(|label| FanButtons {
        label,
        auto: config.fan_auto,
        boost: Action::Command(Command::Boost),
        toggle_auto: Action::Command(Command::FanAuto),
    });
    let along = if vertical { size.height } else { size.width };
    let room = along - controls::bar_length(fans.is_some(), vertical) - GAP;
    let open = scene.menu != Menu::Closed;
    let toggle = Action::Menu(if open { Menu::Closed } else { Menu::Main });
    let bar = controls::bar(look, fans, open, toggle, cross, vertical);

    let body: Element<'a, Action> = if open {
        let items = menu_items(&scene, vertical);
        let elapsed = scene.menu_opened.elapsed().as_secs_f32() * 1000.0;
        // Buttons come in from the screen edge the strip is on.
        let from = if matches!(config.edge, Edge::Left | Edge::Top) { -1.0 } else { 1.0 };
        controls::menu(look, items, elapsed, (cross, room), vertical, from)
    } else {
        let past = Some((scene.history, Instant::now()));
        let panels = panels(config, scene.offered, scene.reading, scene.playing, past);
        let grid = cards::grid(panels, cross, room, vertical);
        let dial = |card| Action::Command(Command::Dial(card));
        cards::view(grid, look, scene.art, vertical, Action::Media, dial)
    };

    let body = container(body).width(Length::Fill).height(Length::Fill);
    if vertical {
        Column::new()
            .push(body.center_x(Length::Fill))
            .push(bar)
            .spacing(GAP)
            .width(Length::Fill)
            .align_x(Alignment::Center)
            .into()
    } else {
        Row::new()
            .push(body.center_y(Length::Fill))
            .push(bar)
            .spacing(GAP)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .into()
    }
}

/// The chosen cards, leaving out any this build cannot fill.
fn panels(
    config: &Config,
    offered: &[Card],
    reading: &Reading,
    playing: Option<&Playing>,
    past: Option<(&History, Instant)>,
) -> Vec<cards::Panel> {
    let mut config = config.clone();
    config.cards.retain(|card| offered.contains(card));
    cards::panels(reading, &config, playing, past)
}

/// The buttons on the page that is open. Each sub-page starts with Back.
fn menu_items(scene: &Scene, vertical: bool) -> Vec<Item<Action>> {
    let config = scene.config;
    let page = |label: &str, menu| (label.to_string(), Action::Menu(menu));
    let button = |label: &str, c: Command| (label.to_string(), Action::Command(c));
    let back = page("Back", Menu::Main);
    let buttons = match scene.menu {
        Menu::Closed => Vec::new(),
        Menu::Cards => return card_menu(scene, vertical),
        Menu::Main => vec![
            page("Cards", Menu::Cards),
            page("Dials", Menu::Dials),
            page("Graphs", Menu::Graphs),
            page("Look", Menu::Look),
            page("Window", Menu::Window),
            button("Quit", Command::Quit),
        ],
        Menu::Dials => {
            let details = if config.details { "Details: on" } else { "Details: off" };
            let mut buttons = vec![back, button(details, Command::Details)];
            // One button for each dial card on show that has a choice.
            for card in config.cards.iter().filter(|card| scene.offered.contains(card)) {
                let options = cards::dial_options(*card, scene.reading);
                if let Some(dial) = config.dial(*card).filter(|_| options.len() > 1) {
                    let shown = if options.contains(&dial) { dial } else { options[0] };
                    let press = Action::Command(Command::Dial(*card));
                    buttons.push((dial_label(*card, shown), press));
                }
            }
            buttons
        }
        Menu::Graphs => {
            let mut items = vec![Item {
                label: "Back".into(),
                on: true,
                message: Action::Menu(Menu::Main),
                extra: None,
            }];
            // One button for each card on show that can be a graph, lit when it is.
            for card in config.cards.iter().copied() {
                if Card::GRAPHABLE.contains(&card)
                    && scene.offered.contains(&card)
                    && cards::available(card, scene.reading)
                {
                    let on = config.graphs.contains(&card);
                    let kind = match card {
                        _ if on => "graph",
                        Card::Network | Card::Fans => "list",
                        _ => "dial",
                    };
                    items.push(Item {
                        label: format!("{}: {kind}", card_label(card)),
                        on,
                        message: Action::Command(Command::Graph(card)),
                        extra: None,
                    });
                }
            }
            return items;
        }
        Menu::Look => vec![
            back,
            button(&scene.look.name, Command::NextTheme),
            button("Next size", Command::NextSize),
        ],
        Menu::Window => {
            let mut buttons = vec![
                back,
                button("Move edge", Command::NextEdge),
                button(if config.pinned { "Docked" } else { "Floating" }, Command::TogglePin),
            ];
            if scene.can_reserve {
                let reserve = if config.reserve { "Windows: beside" } else { "Windows: under" };
                buttons.push(button(reserve, Command::ToggleReserve));
            }
            buttons.push(button("Next screen", Command::NextScreen));
            buttons.push(button("Hide", Command::Hide));
            buttons
        }
    };
    buttons
        .into_iter()
        .map(|(label, message)| Item { label, on: true, message, extra: None })
        .collect()
}

/// Shown cards first, in their order, then the hidden ones. Each has a
/// button to show or hide it, and an arrow to move it earlier.
fn card_menu(scene: &Scene, vertical: bool) -> Vec<Item<Action>> {
    let shown = &scene.config.cards;
    let hidden = Card::ALL.iter().filter(|card| !shown.contains(card));
    let mut items = vec![Item {
        label: "Back".into(),
        on: true,
        message: Action::Menu(Menu::Main),
        extra: None,
    }];
    for card in shown.iter().chain(hidden).copied() {
        if !scene.offered.contains(&card) || !cards::available(card, scene.reading) {
            continue;
        }
        let arrow = if vertical { "↑" } else { "←" };
        items.push(Item {
            label: card_label(card).into(),
            on: shown.contains(&card),
            message: Action::Command(Command::ToggleCard(card)),
            extra: Some((arrow, Action::Command(Command::CardUp(card)))),
        });
    }
    items
}

/// True while menu buttons are still flying in.
pub fn menu_moving(scene: &Scene) -> bool {
    if scene.menu == Menu::Closed {
        return false;
    }
    let items = menu_items(scene, scene.config.edge.is_vertical()).len();
    scene.menu_opened.elapsed().as_secs_f32() * 1000.0 < controls::arrival(items) + 50.0
}

/// True while there is a graph on show, which scrolls all the time.
pub fn graph_moving(scene: &Scene) -> bool {
    let config = scene.config;
    scene.menu == Menu::Closed
        && config.cards.iter().any(|card| {
            config.graphs.contains(card)
                && scene.offered.contains(card)
                && cards::available(*card, scene.reading)
        })
}

/// How long until the next graph frame, from what the graphs hold now.
pub fn graph_frame(scene: &Scene) -> Duration {
    let past = Some((scene.history, Instant::now()));
    let panels = panels(scene.config, scene.offered, scene.reading, scene.playing, past);
    // About the height of a plot on a side edge.
    let tall = (scene.config.thickness as f32 * 0.5).clamp(30.0, 64.0);
    let frames = panels.iter().filter_map(cards::Panel::plot).map(|plot| graph::frame(plot, tall));
    frames.min().unwrap_or(graph::CALM)
}

/// Make the cover picture ready once, not on every redraw.
pub fn ready_art(ready: &mut Option<(u64, image::Handle)>, playing: Option<&Playing>) {
    let art = playing.and_then(|p| p.art.as_ref());
    if art.map(|a| a.id) != ready.as_ref().map(|(id, _)| *id) {
        *ready = art.map(|a| {
            let pixels = a.pixels.to_vec();
            (a.id, image::Handle::from_rgba(a.width, a.height, pixels))
        });
    }
}

/// Move a card's dial to the next reading this computer has.
pub fn step_dial(controller: &mut Controller, card: Card, reading: &Reading) {
    let options = cards::dial_options(card, reading);
    if let (Some(now), false) = (controller.config.dial(card), options.is_empty()) {
        let next = options.iter().position(|d| *d == now).map_or(0, |at| at + 1);
        controller.set_dial(card, options[next % options.len()]);
    }
}

/// The size of the floating window: long enough for the cards and the buttons.
pub fn float_size(
    config: &Config,
    offered: &[Card],
    reading: &Reading,
    playing: Option<&Playing>,
) -> (u32, u32) {
    let vertical = config.edge.is_vertical();
    let cross = config.thickness.saturating_sub(8) as f32;
    let panels = panels(config, offered, reading, playing, None);
    let cards = cards::grid(panels, cross, f32::MAX, vertical).length(vertical);
    let length = cards + controls::bar_length(true, vertical) + GAP + 8.0;
    if vertical {
        (config.thickness, length.clamp(360.0, 1300.0) as u32)
    } else {
        (length.clamp(870.0, 3000.0) as u32, config.thickness)
    }
}

fn card_label(card: Card) -> &'static str {
    match card {
        Card::Clock => "Clock",
        Card::Media => "Music",
        Card::Cpu => "CPU",
        Card::Gpu => "GPU",
        Card::Ram => "RAM",
        Card::Vram => "VRAM",
        Card::Disk => "Disk",
        Card::Network => "Net",
        Card::Fans => "Fans",
        Card::Uptime => "Uptime",
        Card::Processes => "Top",
    }
}

fn dial_label(card: Card, dial: Dial) -> String {
    let reading = match dial {
        Dial::Load if !matches!(card, Card::Cpu | Card::Gpu) => "used",
        other => other.name(),
    };
    format!("{}: {reading}", card_label(card))
}
