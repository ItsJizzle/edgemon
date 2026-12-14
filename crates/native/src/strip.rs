//! What is on the strip, the same on every system: the cards or the menu, with
//! the fan and menu buttons pinned at the end. The window around it belongs to
//! `app.rs` (Linux) and `mac.rs`.

use std::time::{Duration, Instant};

use edgemon_core::config::{Card, Config, Dial};
use edgemon_core::history::History;
use edgemon_core::media::{Control, Playing};
use edgemon_core::sensors::Reading;
use edgemon_core::theme::{self, WALLPAPER};
use edgemon_core::{Command, Controller, Edge};
use iced::widget::{container, image, Column, Row};
use iced::{mouse, touch, Alignment, Element, Length, Point, Size};

use crate::graph;
use crate::cards::{self, Style, GAP};
use crate::controls::{self, FanButtons, Item, Tile};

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

/// How long a card is held before it is picked up.
pub const HOLD: Duration = Duration::from_millis(300);
/// How far the pointer travels after one swap before there can be another, so
/// cards settling under a still pointer do not swap for ever.
const TRAVEL: f32 = 6.0;

/// A press on a card: a click if let go soon, a drag if held.
#[derive(Debug, Clone, Copy)]
pub struct Hold {
    card: Card,
    lifted: bool,
    /// The pointer left before the card was picked up: neither click nor drag.
    gone: bool,
    /// The card last swapped with, so staying on it does not swap back.
    last: Option<Card>,
    at: Point,
    swapped_at: Option<Point>,
}

impl Hold {
    pub fn new(card: Card) -> Self {
        let at = Point::ORIGIN;
        Self { card, lifted: false, gone: false, last: None, at, swapped_at: None }
    }

    /// The card, and whether it has been picked up.
    pub fn held(&self) -> (Card, bool) {
        (self.card, self.lifted)
    }

    /// Still to be picked up, so the clock is running.
    pub fn waiting(&self) -> bool {
        !self.lifted && !self.gone
    }

    pub fn lift(&mut self) {
        self.lifted = !self.gone;
    }

    pub fn moved(&mut self, to: Point) {
        self.at = to;
    }

    /// The pointer is over a card. Answers with the dragged card and the one
    /// whose place it should take.
    pub fn over(&mut self, card: Card) -> Option<(Card, Card)> {
        if card == self.card {
            self.last = None;
            return None;
        }
        let settled = self.swapped_at.is_none_or(|from| from.distance(self.at) >= TRAVEL);
        if !self.lifted || self.last == Some(card) || !settled {
            return None;
        }
        self.last = Some(card);
        self.swapped_at = Some(self.at);
        Some((self.card, card))
    }

    pub fn out(&mut self, card: Card) {
        if !self.lifted && card == self.card {
            self.gone = true;
        }
    }

    /// Let go: what a plain click on the card does.
    pub fn click(&self) -> Option<Command> {
        self.waiting().then_some(match self.card {
            Card::Clock => Command::ClockFormat,
            card => Command::Dial(card),
        })
    }
}

/// The left button (or a finger) came up, wherever that was.
pub fn released(event: &iced::Event) -> bool {
    matches!(
        event,
        iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | iced::Event::Touch(touch::Event::FingerLifted { .. })
    )
}

/// Where the pointer has got to, if this is it moving.
pub fn pointer(event: &iced::Event) -> Option<Point> {
    match event {
        iced::Event::Mouse(mouse::Event::CursorMoved { position }) => Some(*position),
        iced::Event::Touch(touch::Event::FingerMoved { position, .. }) => Some(*position),
        _ => None,
    }
}

/// Something pressed on the strip.
#[derive(Debug, Clone)]
pub enum Action {
    Menu(Menu),
    Command(Command),
    Media(Control),
    Card(cards::Pointer),
    /// A theme tile was pressed.
    Theme(String),
}

/// Everything needed to draw the strip.
pub struct Scene<'a> {
    pub config: &'a Config,
    pub look: &'a Style,
    /// Every theme there is, for the tiles.
    pub themes: &'a [Style],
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
    /// That is switched on, but the system has not allowed it yet (macOS).
    pub needs_access: bool,
    /// The card being pressed, and whether it has been picked up.
    pub held: Option<(Card, bool)>,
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
        if scene.menu == Menu::Look {
            let mut items = items;
            let back = items.remove(0);
            let tiles = tiles(&scene);
            controls::looks(look, back, tiles, items, elapsed, (cross, room), vertical, from)
        } else {
            controls::menu(look, items, elapsed, (cross, room), vertical, from)
        }
    } else {
        let past = Some((scene.history, Instant::now()));
        let panels = panels(config, scene.offered, scene.reading, scene.playing, past);
        let grid = cards::grid(panels, cross, room, vertical);
        cards::view(grid, look, scene.art, vertical, scene.held, Action::Media, Action::Card)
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
        // The theme tiles go between Back and the rest.
        Menu::Look => {
            let mut buttons = vec![back, button("Next size", Command::NextSize)];
            if scene.look.id == WALLPAPER {
                buttons.push(button("Main colour", Command::Pick(false)));
                buttons.push(button("End colour", Command::Pick(true)));
            }
            buttons
        }
        Menu::Window => {
            let mut buttons = vec![
                back,
                button("Move edge", Command::NextEdge),
                button(if config.pinned { "Docked" } else { "Floating" }, Command::TogglePin),
            ];
            if scene.can_reserve {
                let reserve = match (config.reserve, scene.needs_access) {
                    (true, true) => "Windows: no access",
                    (true, false) => "Windows: beside",
                    (false, _) => "Windows: under",
                };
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

/// A tile for every theme, and one to make the wallpaper theme if it is new.
fn tiles<'a>(scene: &Scene<'a>) -> Vec<Tile<'a, Action>> {
    let mut tiles: Vec<Tile<'a, Action>> = scene
        .themes
        .iter()
        .map(|style| Tile {
            style,
            name: style.name.clone(),
            chosen: style.id == scene.look.id,
            unset: false,
            message: Action::Theme(style.id.clone()),
        })
        .collect();
    if !scene.themes.iter().any(|style| style.id == WALLPAPER) {
        tiles.push(Tile {
            style: scene.look,
            name: "Wallpaper".into(),
            chosen: false,
            unset: true,
            message: Action::Command(Command::Pick(false)),
        });
    }
    tiles
}

/// Every theme ready to draw, the wallpaper one too if it has its colours.
pub fn styles(config: &Config) -> Vec<Style> {
    let mut styles: Vec<Style> = theme::all().iter().map(Style::new).collect();
    set_wallpaper(&mut styles, config);
    styles
}

/// Put the wallpaper theme in, or bring it up to date with new colours.
pub fn set_wallpaper(styles: &mut Vec<Style>, config: &Config) {
    let Some(theme) = config.wallpaper_theme() else { return };
    let style = Style::new(&theme);
    match styles.iter_mut().find(|old| old.id == style.id) {
        Some(old) => *old = style,
        None => styles.push(style),
    }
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
    let mut items = menu_items(scene, scene.config.edge.is_vertical()).len();
    if scene.menu == Menu::Look {
        items += tiles(scene).len();
    }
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

/// A docked strip part way on or off its edge, for the window that has to move
/// itself (macOS does its own in `appkit.rs`). Amounts are the share of the
/// strip that is off the screen, 0 to 1.
#[cfg_attr(target_os = "macos", allow(dead_code))]
#[derive(Debug, Clone, Copy)]
pub struct Slide {
    pub from: f32,
    pub to: f32,
    pub began: Instant,
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
impl Slide {
    pub fn leaving(&self) -> bool {
        self.to > 0.5
    }

    /// Where the strip is now, and whether it has arrived. Coming on is quick
    /// to start and soft to land; leaving is shorter and speeds up.
    pub fn at(&self, now: Instant) -> (f32, bool) {
        let seconds = if self.leaving() { 0.17 } else { 0.24 };
        let t = (now.saturating_duration_since(self.began).as_secs_f32() / seconds).min(1.0);
        let eased = if self.leaving() { t.powi(3) } else { 1.0 - (1.0 - t).powi(4) };
        (self.from + (self.to - self.from) * eased, t >= 1.0)
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::Pointer;
    use iced::widget::responsive;
    use iced::Theme;

    #[test]
    fn a_slide_runs_from_one_end_to_the_other_without_turning_back() {
        let began = Instant::now();
        for (from, to) in [(1.0, 0.0), (0.0, 1.0), (0.4, 0.0)] {
            let slide = Slide { from, to, began };
            assert_eq!(slide.at(began - Duration::from_millis(40)), (from, false));
            let mut last = from;
            for ms in 0..=300 {
                let (share, _) = slide.at(began + Duration::from_millis(ms));
                assert!((share - last) * (to - from) >= 0.0, "{from} {to} {ms}");
                last = share;
            }
            assert_eq!(slide.at(began + Duration::from_secs(1)), (to, true));
        }
    }

    #[test]
    fn a_short_press_clicks_and_a_long_one_drags() {
        let mut hold = Hold::new(Card::Cpu);
        assert_eq!(hold.click(), Some(Command::Dial(Card::Cpu)));
        assert_eq!(hold.over(Card::Gpu), None, "not picked up yet");
        hold.lift();
        assert_eq!(hold.click(), None, "a drag is not a click");
        assert_eq!(hold.over(Card::Gpu), Some((Card::Cpu, Card::Gpu)));
        assert_eq!(hold.over(Card::Gpu), None, "once");
        // Cards moving under a pointer that has not.
        assert_eq!(hold.over(Card::Ram), None);
        hold.moved(Point::new(0.0, 20.0));
        assert_eq!(hold.over(Card::Ram), Some((Card::Cpu, Card::Ram)));

        let mut left = Hold::new(Card::Cpu);
        left.out(Card::Cpu);
        left.lift();
        assert_eq!((left.click(), left.held()), (None, (Card::Cpu, false)));
    }

    /// Presses and moves on the drawn strip, through to the new order.
    #[test]
    fn dragging_a_card_onto_another_reorders_them() {
        let mut config = Config {
            cards: vec![Card::Cpu, Card::Gpu, Card::Ram],
            ..Config::default()
        };
        let all = styles(&config);
        let history = History::default();
        let mut sensors = edgemon_core::sensors::Mock::default();
        let reading = edgemon_core::sensors::Sensors::read(&mut sensors, false);
        let size = Size::new(96.0, 800.0);
        // Where each card sits, found by pressing down the strip.
        let said = |config: &Config, held, y: f32, press: bool| -> Vec<Action> {
            let scene = Scene {
                config,
                look: &all[0],
                themes: &all,
                reading: &reading,
                history: &history,
                playing: None,
                art: None,
                menu: Menu::Closed,
                menu_opened: Instant::now(),
                fans: None,
                offered: &Card::ALL,
                can_reserve: false,
                needs_access: false,
                held,
            };
            let strip = view(scene, size);
            let mut screen =
                iced_test::Simulator::with_size(iced::Settings::default(), size, strip);
            let at = Point::new(48.0, y);
            screen.point_at(at);
            if press {
                screen.simulate(iced_test::simulator::click());
            } else {
                screen.simulate([iced::Event::Mouse(mouse::Event::CursorMoved { position: at })]);
            }
            screen.into_messages().collect()
        };
        let middle = |config: &Config, wanted: Card| -> f32 {
            let rows: Vec<f32> = (0..800)
                .step_by(8)
                .map(|y| y as f32)
                .filter(|y| {
                    matches!(said(config, None, *y, true)[..],
                        [Action::Card(Pointer::Press(card))] if card == wanted)
                })
                .collect();
            rows[rows.len() / 2]
        };
        let (cpu, ram) = (middle(&config, Card::Cpu), middle(&config, Card::Ram));
        assert!(cpu < ram);

        let mut hold = Hold::new(Card::Cpu);
        hold.lift();
        let messages = said(&config, Some(hold.held()), ram, false);
        for message in messages {
            if let Action::Card(Pointer::Over(card)) = message {
                if let Some((card, onto)) = hold.over(card) {
                    let from = config.cards.iter().position(|c| *c == card).unwrap();
                    let to = config.cards.iter().position(|c| *c == onto).unwrap();
                    let card = config.cards.remove(from);
                    config.cards.insert(to, card);
                }
            }
        }
        assert_eq!(config.cards, [Card::Gpu, Card::Ram, Card::Cpu]);
    }

    #[test]
    fn clicking_the_clock_changes_its_hours() {
        let config = Config { cards: vec![Card::Clock], ..Config::default() };
        let all = styles(&config);
        let history = History::default();
        let time = edgemon_core::sensors::LocalTime { hour: 14, minute: 5, weekday: 1, day: 14, month: 12 };
        let reading = Reading { time: Some(time), ..Reading::default() };
        let scene = Scene {
            config: &config,
            look: &all[0],
            themes: &all,
            reading: &reading,
            history: &history,
            playing: None,
            art: None,
            menu: Menu::Closed,
            menu_opened: Instant::now(),
            fans: None,
            offered: &Card::ALL,
            can_reserve: false,
            needs_access: false,
            held: None,
        };
        let size = Size::new(96.0, 600.0);
        let strip = view(scene, size);
        let mut screen = iced_test::Simulator::with_size(iced::Settings::default(), size, strip);
        screen.point_at(iced::Point::new(48.0, 24.0));
        screen.simulate(iced_test::simulator::click());
        let said: Vec<Action> = screen.into_messages().collect();
        assert!(
            matches!(said[..], [Action::Card(Pointer::Press(Card::Clock))]),
            "{said:?}"
        );
        assert_eq!(Hold::new(Card::Clock).click(), Some(Command::ClockFormat));
    }

    /// Draws whole strips as they are used, to judge the room between cards.
    #[test]
    fn spacing_snapshots() {
        let Some(folder) = std::env::var_os("EDGEMON_SNAPSHOTS") else {
            return;
        };
        use edgemon_core::sensors::Sensors;
        let mut sensors = edgemon_core::sensors::Mock::default();
        let (mut history, start) = (History::default(), Instant::now() - Duration::from_secs(64));
        let mut reading = sensors.read(true);
        for second in 0..64 {
            reading = sensors.read(true);
            // As a Mac without fans or graphics memory of its own.
            reading.vram = None;
            reading.fans.clear();
            history.push(start + Duration::from_secs(second), &reading);
        }
        let playing = edgemon_core::media::mock();
        let cards = vec![
            Card::Clock,
            Card::Media,
            Card::Cpu,
            Card::Gpu,
            Card::Ram,
            Card::Processes,
        ];
        let strips: Vec<(Config, f32)> = [
            (96.0, vec![]),
            (96.0, vec![Card::Gpu, Card::Ram]),
            (96.0, vec![Card::Cpu, Card::Gpu, Card::Ram]),
            (160.0, vec![Card::Gpu, Card::Ram]),
        ]
        .into_iter()
        .map(|(width, graphs)| {
            let config = Config {
                cards: cards.clone(),
                graphs,
                details: false,
                thickness: width as u32,
                ..Config::default()
            };
            (config, width)
        })
        .collect();
        let all = styles(&strips[0].0);
        let pages: Vec<Element<'_, Action>> = strips
            .iter()
            .map(|(config, width)| {
                let (all, reading, history, playing) = (&all, &reading, &history, &playing);
                let look = all.iter().find(|s| s.id == config.theme).unwrap_or(&all[0]);
                let page = responsive(move |size| {
                    let scene = Scene {
                        config,
                        look,
                        themes: all,
                        reading,
                        history,
                        playing: Some(playing),
                        art: None,
                        menu: Menu::Closed,
                        menu_opened: start,
                        fans: None,
                        offered: &Card::ALL,
                        can_reserve: false,
                        needs_access: false,
                        held: None,
                    };
                    view(scene, size)
                });
                let background = look.background;
                container(page)
                    .padding(4)
                    .width(*width)
                    .height(873.0)
                    .style(move |_| background.into())
                    .into()
            })
            .collect();
        let wide = strips.iter().map(|s| s.1 + 10.0).sum();
        let row: Element<'_, Action> = Row::with_children(pages).spacing(10).into();
        let size = Size::new(wide, 873.0);
        let mut screen = iced_test::Simulator::with_size(iced::Settings::default(), size, row);
        let shot = screen.snapshot(&Theme::Dark).expect("drawing");
        let file = std::path::Path::new(&folder).join("spacing.png");
        assert!(shot.matches_image(file).expect("saving"));
    }

    /// Draws the theme page, at every strip size. Run like `cards`' snapshots.
    #[test]
    fn theme_page_snapshots() {
        let Some(folder) = std::env::var_os("EDGEMON_SNAPSHOTS") else {
            return;
        };
        let reading = Reading::default();
        let history = History::default();
        let opened = Instant::now() - Duration::from_secs(5);
        let picked = Config {
            theme: WALLPAPER.into(),
            wallpaper_main: Some("#2f6f8f".into()),
            wallpaper_second: Some("#e8a23c".into()),
            ..Config::default()
        };
        let shot = |name: &str, config: &Config, sizes: &[(f32, f32)]| {
            let all = styles(config);
            let strips = sizes.iter().map(|&(width, height)| {
                let mut config = config.clone();
                let vertical = height > width;
                config.thickness = if vertical { width } else { height } as u32;
                config.edge = if vertical { Edge::Right } else { Edge::Bottom };
                let look = all.iter().find(|s| s.id == config.theme).unwrap_or(&all[0]);
                (config, look, width, height)
            });
            let strips: Vec<_> = strips.collect();
            let along = strips.iter().all(|(c, ..)| c.edge.is_vertical());
            let pages = strips.iter().map(|(config, look, width, height)| {
                let page = responsive(|size| {
                    let scene = Scene {
                        config,
                        look,
                        themes: &all,
                        reading: &reading,
                        history: &history,
                        playing: None,
                        art: None,
                        menu: Menu::Look,
                        menu_opened: opened,
                        fans: None,
                        offered: &Card::ALL,
                        can_reserve: false,
                        needs_access: false,
                        held: None,
                    };
                    view(scene, size)
                });
                let background = look.background;
                container(page)
                    .padding(4)
                    .width(*width)
                    .height(*height)
                    .style(move |_| background.into())
                    .into()
            });
            let pages: Vec<Element<'_, Action>> = pages.collect();
            let (whole, both): (Element<'_, Action>, Size) = if along {
                let wide = sizes.iter().map(|s| s.0 + 10.0).sum();
                (Row::with_children(pages).spacing(10).into(), Size::new(wide, sizes[0].1))
            } else {
                let tall = sizes.iter().map(|s| s.1 + 10.0).sum();
                (Column::with_children(pages).spacing(10).into(), Size::new(sizes[0].0, tall))
            };
            let file = std::path::Path::new(&folder).join(name);
            let mut screen = iced_test::Simulator::with_size(iced::Settings::default(), both, whole);
            let drawn = screen.snapshot(&Theme::Dark).expect("drawing");
            assert!(drawn.matches_image(file).expect("saving"));
        };
        let sides = [(72.0, 800.0), (96.0, 800.0), (132.0, 800.0), (210.0, 800.0), (280.0, 800.0)];
        shot("themes-new.png", &Config::default(), &sides);
        shot("themes-picked.png", &picked, &sides);
        shot("themes-across.png", &picked, &[(1470.0, 72.0), (1470.0, 96.0), (1470.0, 132.0)]);
    }
}
