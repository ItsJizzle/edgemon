//! What is on the strip, the same on every system: the cards, with the fan and
//! menu buttons pinned at the end. The menu itself is `panel.rs`, and the
//! windows around both belong to `app.rs` (Linux) and `mac.rs`.

use std::time::{Duration, Instant};

use edgemon_core::config::{Card, Config, Dial};
use edgemon_core::history::History;
use edgemon_core::media::{Control, Playing};
use edgemon_core::sensors::Reading;
use edgemon_core::theme;
use edgemon_core::{Command, Controller, Edge, Page};
use iced::widget::{container, image, Column, Row};
use iced::{Alignment, Element, Length, Size};

use crate::graph;
use crate::cards::{self, Style, GAP};
use crate::controls::{self, FanBar, FanButtons, Flight};

/// Something pressed, on the strip or its menu.
#[derive(Debug, Clone)]
pub enum Action {
    /// Open the menu's buttons, or close the menu.
    ToggleMenu,
    /// Open a page of the menu; the open one closes.
    Page(Page),
    /// The open page is this tall.
    Measured(f32),
    Command(Command),
    Media(Control),
    /// A card was dragged, or stepped, onto another.
    MoveCard(Card, Card),
    /// A theme tile was pressed.
    Theme(String),
    /// What a card's dial should show.
    Dial(Card, Dial),
    /// Start at log in, or not.
    Startup(bool),
    /// Something about the show and hide key.
    Shortcut(Key),
    /// Switch to the fan Mode with this uid.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    FanMode(String),
    /// Save a problem report to the desktop.
    #[cfg_attr(not(windows), allow(dead_code))]
    Report,
    /// Nothing to change, only to draw again.
    Redraw,
}

/// The menu, while it is open.
#[derive(Debug, Clone, Copy)]
pub struct Open {
    /// When its buttons set off.
    pub opened: Instant,
    /// The page on show, if one is.
    pub page: Option<Page>,
}

/// The buttons for the show and hide key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Change,
    Cancel,
    /// Back to the usual key.
    Reset,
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
    pub menu: Option<Open>,
    /// What the fan buttons say, when fan control is set up.
    pub fans: Option<FanLabels>,
    /// The cards this build can fill.
    pub offered: &'a [Card],
    /// The strip has a whole screen, not an edge of one.
    pub filled: bool,
}

/// What the fan buttons say.
#[derive(Debug, Clone, PartialEq)]
pub struct FanLabels {
    /// The fan Mode that is on.
    pub mode: String,
    /// The Boost button's label, when there is a Mode of that name.
    pub boost: Option<String>,
}

impl FanLabels {
    pub fn bar(labels: Option<&Self>) -> FanBar {
        match labels {
            None => FanBar::None,
            Some(FanLabels { boost: None, .. }) => FanBar::Modes,
            Some(_) => FanBar::Boost,
        }
    }
}

/// Across the buttons beside a filled screen's cards, or under them.
const FILL_SIDE: f32 = 72.0;
const FILL_UNDER: f32 = 48.0;

/// The room a filled screen's buttons take off the side of a wide one, or off
/// the bottom of a tall one.
fn fill_bar(wide: bool) -> f32 {
    if wide {
        FILL_SIDE
    } else {
        FILL_UNDER
    }
}

/// The cards, with the fan and menu buttons pinned at the end. A filled screen
/// has them down the right if it is wide, along the bottom if it is tall.
pub fn view<'a>(scene: Scene<'a>, size: Size) -> Element<'a, Action> {
    let config = scene.config;
    let filled = scene.filled;
    let (vertical, cross, edge) = if filled {
        let wide = size.width >= size.height;
        (wide, fill_bar(wide), if wide { Edge::Right } else { Edge::Bottom })
    } else {
        (config.edge.is_vertical(), config.thickness.saturating_sub(8) as f32, config.edge)
    };
    let look = scene.look;

    let held = FanLabels::bar(scene.fans.as_ref());
    let fans = scene.fans.clone().map(|labels| FanButtons {
        mode: labels.mode,
        next_mode: Action::Command(Command::NextFanMode),
        boost: labels.boost.map(|label| (label, Action::Command(Command::Boost))),
        auto: config.fan_auto,
        toggle_auto: Action::Command(Command::FanAuto),
    });
    let along = if vertical { size.height } else { size.width };
    let mut room = along - controls::bar_length(held, vertical) - GAP;
    let toggle = Action::ToggleMenu;
    let bar = controls::bar(look, fans, scene.menu.is_some(), toggle, cross, vertical);
    // The cards make way for the menu's buttons.
    let menu = scene.menu.map(|open| {
        room -= buttons_length(vertical) + GAP;
        page_buttons(look, edge, open, cross)
    });

    let past = Some((scene.history, Instant::now()));
    let panels = panels(config, scene.offered, scene.reading, scene.playing, past);
    let dial = |card| match card {
        Card::Clock => Action::Command(Command::ClockFormat),
        card => Action::Command(Command::Dial(card)),
    };
    let grid = if filled {
        let beside = cross + GAP;
        if vertical {
            cards::tiles(panels, size.width - beside, size.height)
        } else {
            let buttons = menu.as_ref().map_or(0.0, |_| PAGE_UNDER + GAP);
            cards::tiles(panels, size.width, size.height - beside - buttons)
        }
    } else {
        cards::grid(panels, cross, room, vertical)
    };
    // A filled screen's cards are in rows, whichever way it is turned.
    let rows = filled || vertical;
    let body = cards::view(grid, look, scene.art, rows, Action::Media, Action::MoveCard, dial);

    let body = container(body).width(Length::Fill).height(Length::Fill);
    if filled {
        let body = body.center_x(Length::Fill).center_y(Length::Fill);
        return if vertical {
            let buttons = Column::new()
                .push(iced::widget::Space::new().height(Length::Fill))
                .push(menu)
                .push(bar)
                .spacing(GAP)
                .width(cross)
                .align_x(Alignment::Center);
            Row::new().push(body).push(buttons).spacing(GAP).into()
        } else {
            let right = |part| container(part).align_right(Length::Fill);
            Column::new()
                .push(body)
                .push(menu.map(right))
                .push(right(container(bar).height(cross).into()))
                .spacing(GAP)
                .into()
        };
    }
    if vertical {
        Column::new()
            .push(body.center_x(Length::Fill))
            .push(menu)
            .push(bar)
            .spacing(GAP)
            .width(Length::Fill)
            .align_x(Alignment::Center)
            .into()
    } else {
        Row::new()
            .push(body.center_y(Length::Fill))
            .push(menu)
            .push(bar)
            .spacing(GAP)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .into()
    }
}

/// A page button's size along the strip: its height on a side strip, its width
/// on a top or bottom one.
const PAGE_HEIGHT: f32 = controls::MENU_HEIGHT;
const PAGE_WIDTH: f32 = 64.0;
/// The page buttons' height when they are in a row under a filled screen.
const PAGE_UNDER: f32 = if FILL_UNDER < 40.0 { FILL_UNDER } else { 40.0 };

fn button_along(vertical: bool) -> f32 {
    if vertical {
        PAGE_HEIGHT
    } else {
        PAGE_WIDTH
    }
}

fn buttons_length(vertical: bool) -> f32 {
    let count = Page::ALL.len() as f32;
    count * button_along(vertical) + (count - 1.0) * GAP
}

/// How far a page's button is from the end of the strip that has the menu
/// button: where its page lines up.
pub fn button_end(page: Page, fans: FanBar, vertical: bool) -> f32 {
    let at = Page::ALL.iter().position(|p| *p == page).unwrap_or(0);
    let after = (Page::ALL.len() - 1 - at) as f32;
    let bar = controls::bar_length(fans, vertical);
    cards::MARGIN + bar + GAP + after * (button_along(vertical) + GAP)
}

/// A button for each page, flying in one by one to stack against the menu button.
fn page_buttons<'a>(look: &Style, edge: Edge, open: Open, cross: f32) -> Element<'a, Action> {
    let vertical = edge.is_vertical();
    let flight = Flight {
        elapsed: open.opened.elapsed().as_secs_f32() * 1000.0,
        distance: cross + 16.0,
        sideways: vertical,
        // In from the screen edge the strip is on.
        from: if matches!(edge, Edge::Left | Edge::Top) { -1.0 } else { 1.0 },
    };
    let size = if vertical {
        (Length::Fixed(cross), PAGE_HEIGHT)
    } else {
        (Length::Fixed(PAGE_WIDTH), cross.min(40.0))
    };
    let last = Page::ALL.len() - 1;
    let buttons = Page::ALL.into_iter().enumerate().map(|(at, page)| {
        let chosen = open.page == Some(page);
        let button = controls::chip(look, page.name(), chosen, true, size, Action::Page(page));
        flight.fly(last - at, button)
    });
    if vertical {
        Column::with_children(buttons.collect::<Vec<_>>()).spacing(GAP).into()
    } else {
        Row::with_children(buttons.collect::<Vec<_>>())
            .spacing(GAP)
            .align_y(Alignment::Center)
            .into()
    }
}

/// A menu page drawn over a filled screen, next to the buttons, where the
/// screen is too full for a window beside it.
pub fn over<'a, M: 'a + Clone>(
    cards: Element<'a, M>,
    page: impl Fn() -> Element<'a, M> + 'a,
    height: u32,
) -> Element<'a, M> {
    let page = iced::widget::responsive(move |size| {
        let wide = size.width >= size.height;
        // Past the buttons: beside them, or above both rows of them.
        let (right, bottom) = if wide {
            (cards::MARGIN + FILL_SIDE + GAP, cards::MARGIN)
        } else {
            (cards::MARGIN, cards::MARGIN + FILL_UNDER + PAGE_UNDER + 2.0 * GAP)
        };
        let tall = (height as f32).min(size.height - bottom - cards::MARGIN).max(80.0);
        let wide = (crate::panel::WIDTH as f32).min(size.width - right - cards::MARGIN);
        // Presses on the page stay on it, off the cards underneath.
        let page = iced::widget::opaque(container(page()).width(wide).height(tall));
        container(page)
            .align_right(Length::Fill)
            .align_bottom(Length::Fill)
            .padding(iced::Padding { right, bottom, ..iced::Padding::ZERO })
            .into()
    });
    iced::widget::stack![cards, page].into()
}

/// True while the menu's buttons are still arriving, so more frames are needed.
pub fn menu_moving(scene: &Scene) -> bool {
    scene.menu.is_some_and(|open| {
        let since = open.opened.elapsed().as_secs_f32() * 1000.0;
        since < controls::arrival(Page::ALL.len()) + 50.0
    })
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


/// True while there is a graph on show, which scrolls all the time.
pub fn graph_moving(scene: &Scene) -> bool {
    let config = scene.config;
    config.cards.iter().any(|card| {
            config.graphs.contains(card)
                && scene.offered.contains(card)
                && cards::available(*card, scene.reading)
        })
}

/// How long until the next graph frame, from what the graphs hold now.
pub fn graph_frame(scene: &Scene) -> Duration {
    // Across a whole screen every frame costs as much as several on a strip,
    // so those stay at the calmer rate to keep under 1 % of the machine.
    if scene.filled {
        return crate::graph::CALM;
    }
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
    let length = cards + controls::bar_length(FanBar::Boost, vertical) + GAP + 8.0;
    if vertical {
        (config.thickness, length.clamp(360.0, 1300.0) as u32)
    } else {
        (length.clamp(870.0, 3000.0) as u32, config.thickness)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::{mouse, Point};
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

    /// Presses, frames and moves on the drawn strip.
    #[test]
    fn a_held_card_dragged_down_the_strip_asks_to_move() {
        let config = Config { cards: vec![Card::Cpu, Card::Gpu, Card::Ram], ..Config::default() };
        let all = styles(&config);
        let history = History::default();
        let mut sensors = edgemon_core::sensors::Mock::default();
        let reading = edgemon_core::sensors::Sensors::read(&mut sensors, false);
        let size = Size::new(96.0, 800.0);
        let scene = Scene {
            config: &config,
            look: &all[0],
            reading: &reading,
            history: &history,
            playing: None,
            art: None,
            menu: None,
            fans: None,
            offered: &Card::ALL,
            filled: false,
        };
        let mut screen =
            iced_test::Simulator::with_size(iced::Settings::default(), size, view(scene, size));
        let start = Instant::now();
        let frame = |ms| {
            let at = start + Duration::from_millis(ms);
            iced::Event::Window(iced::window::Event::RedrawRequested(at))
        };
        let press = iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let lift = iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        let to = |y| {
            let position = Point::new(48.0, y);
            iced::Event::Mouse(mouse::Event::CursorMoved { position })
        };
        // The first card, near its top.
        screen.point_at(Point::new(48.0, 40.0));
        screen.simulate([press, frame(0), frame(150)]);
        screen.simulate([frame(320), frame(340), frame(360)]);
        screen.point_at(Point::new(48.0, 200.0));
        screen.simulate([to(200.0), frame(380)]);
        // Carried, as it looks: `EDGEMON_SNAPSHOTS=/folder`.
        if let Some(folder) = std::env::var_os("EDGEMON_SNAPSHOTS") {
            screen.simulate((400..900).step_by(16).map(frame));
            let file = std::path::Path::new(&folder).join("carried.png");
            let shot = screen.snapshot(&iced::Theme::Dark).unwrap();
            assert!(shot.matches_image(file).unwrap());
        }
        screen.simulate([lift]);
        let said: Vec<Action> = screen.into_messages().collect();
        assert!(
            matches!(said[..], [Action::MoveCard(Card::Cpu, Card::Gpu), ..]),
            "{said:?}"
        );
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
            reading: &reading,
            history: &history,
            playing: None,
            art: None,
            menu: None,
            fans: None,
            offered: &Card::ALL,
            filled: false,
        };
        let size = Size::new(96.0, 600.0);
        let strip = view(scene, size);
        let mut screen = iced_test::Simulator::with_size(iced::Settings::default(), size, strip);
        screen.point_at(iced::Point::new(48.0, 24.0));
        screen.simulate(iced_test::simulator::click());
        let said: Vec<Action> = screen.into_messages().collect();
        assert!(matches!(said[..], [Action::Command(Command::ClockFormat)]), "{said:?}");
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
                        reading,
                        history,
                        playing: Some(playing),
                        art: None,
                        menu: None,
                        fans: None,
                        offered: &Card::ALL,
                        filled: false,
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

    /// A filled screen: everything on it, nothing outside it, clickable.
    #[test]
    fn a_filled_screen_holds_every_card() {
        let mut sensors = edgemon_core::sensors::Mock::default();
        let reading = edgemon_core::sensors::Sensors::read(&mut sensors, true);
        let playing = edgemon_core::media::mock();
        let config = Config::default();
        let made = panels(&config, &Card::ALL, &reading, Some(&playing), None);
        // Case screens at their usual scaling, upright too, and ordinary ones.
        let sizes = [
            (1635.0, 480.0),
            (1848.0, 480.0),
            (472.0, 1900.0),
            (472.0, 1200.0),
            (1350.0, 800.0),
            (722.0, 480.0),
        ];
        for (width, height) in sizes {
            let grid = cards::tiles(made.clone(), width, height);
            let cells: usize = grid.lanes.iter().map(Vec::len).sum();
            assert_eq!(cells, made.len(), "{width}x{height}");
            let tall: f32 = grid.lanes.iter().map(|lane| lane[0].height + GAP).sum();
            assert!((tall - GAP - height).abs() < 1.0, "{width}x{height}: {tall}");
            for lane in &grid.lanes {
                let wide: f32 = lane.iter().map(|cell| cell.width + GAP).sum();
                assert!((wide - GAP - width).abs() < 1.0, "{width}x{height}: {wide}");
            }
            // Nothing is too small to read.
            let small = grid.lanes.iter().flatten().map(|cell| cell.scale).fold(9.0, f32::min);
            assert!(small >= 0.8, "{width}x{height}: text at {small}");
        }
    }

    /// Filled screens as they are drawn: `EDGEMON_SNAPSHOTS=/folder`.
    #[test]
    fn fill_snapshots() {
        let Some(folder) = std::env::var_os("EDGEMON_SNAPSHOTS") else {
            return;
        };
        use edgemon_core::sensors::Sensors;
        let mut sensors = edgemon_core::sensors::Mock::default();
        let (mut history, start) = (History::default(), Instant::now() - Duration::from_secs(64));
        let mut reading = sensors.read(true);
        for second in 0..64 {
            reading = sensors.read(true);
            history.push(start + Duration::from_secs(second), &reading);
        }
        let playing = edgemon_core::media::mock();
        let folder = std::path::Path::new(&folder);
        let shots: [(&str, (f32, f32), &str, bool, bool); 8] = [
            ("edge", (1707.0, 480.0), "neon", false, false),
            ("edge-menu", (1707.0, 480.0), "crimson", true, false),
            ("lian-li", (1920.0, 480.0), "cyberpunk", false, false),
            ("upright", (480.0, 1920.0), "dracula", false, false),
            ("upright-menu", (480.0, 1280.0), "synthwave", true, false),
            ("stream", (1422.0, 800.0), "neon", false, false),
            ("stream-page", (1422.0, 800.0), "neon", true, true),
            ("upright-page", (480.0, 1280.0), "mono", true, true),
        ];
        for (name, (width, height), theme, open, page) in shots {
            let config = Config {
                theme: theme.into(),
                graphs: vec![Card::Cpu, Card::Network],
                ..Config::default()
            };
            let all = styles(&config);
            let look = all.iter().find(|s| s.id == theme).unwrap_or(&all[0]);
            let size = Size::new(width, height);
            let scene = || Scene {
                config: &config,
                look,
                reading: &reading,
                history: &history,
                playing: Some(&playing),
                art: None,
                menu: open.then(|| Open {
                    opened: Instant::now() - Duration::from_secs(5),
                    page: page.then_some(Page::Settings),
                }),
                fans: None,
                offered: &Card::ALL,
                filled: true,
            };
            let inner = Size::new(width - 8.0, height - 8.0);
            let whole: Element<'_, Action> = container(view(scene(), inner))
                .width(width)
                .height(height)
                .padding(cards::MARGIN)
                .into();
            let whole = crate::art::behind(look, whole);
            let whole = if page {
                let settings = || -> Element<'_, Action> {
                    crate::panel::view(crate::panel::Scene {
                        config: &config,
                        look,
                        themes: &all,
                        reading: &reading,
                        page: Page::Settings,
                        opened: Instant::now() - Duration::from_secs(5),
                        offered: &Card::ALL,
                        screens: &[],
                        on: None,
                        can_reserve: true,
                        needs_access: false,
                        startup: false,
                        shortcut: crate::panel::Shortcut {
                            keys: None,
                            listening: false,
                            problem: None,
                            change: crate::panel::Change::Elsewhere,
                        },
                        fans: None,
                    })
                };
                over(whole, settings, 360)
            } else {
                whole
            };
            let background = look.background;
            let whole: Element<'_, Action> =
                container(whole).style(move |_| background.into()).into();
            let mut screen =
                iced_test::Simulator::with_size(iced::Settings::default(), size, whole);
            let shot = screen.snapshot(&Theme::Dark).expect("drawing");
            assert!(shot.matches_image(folder.join(format!("fill-{name}.png"))).expect("saving"));
        }
    }

    /// A strip with its menu open, `since` after ☰ was pressed.
    fn with_menu<'a>(
        config: &'a Config,
        all: &'a [Style],
        reading: &'a Reading,
        history: &'a History,
        since: u64,
    ) -> Scene<'a> {
        Scene {
            config,
            look: &all[0],
            reading,
            history,
            playing: None,
            art: None,
            menu: Some(Open {
                opened: Instant::now() - Duration::from_millis(since),
                page: Some(Page::Themes),
            }),
            fans: None,
            offered: &Card::ALL,
            filled: false,
        }
    }

    #[test]
    fn each_page_button_sits_where_its_page_will_open() {
        let config = Config { edge: Edge::Right, ..Config::default() };
        let all = styles(&config);
        let (history, reading) = (History::default(), Reading::default());
        let size = Size::new(96.0, 800.0);
        for page in Page::ALL {
            let scene = with_menu(&config, &all, &reading, &history, 5000);
            let strip = view(scene, size);
            let mut screen =
                iced_test::Simulator::with_size(iced::Settings::default(), size, strip);
            // The strip is padded in its window, which the offset counts.
            let bottom = size.height - (button_end(page, FanBar::None, true) - cards::MARGIN);
            screen.point_at(Point::new(48.0, bottom - PAGE_HEIGHT / 2.0));
            screen.simulate(iced_test::simulator::click());
            let said: Vec<Action> = screen.into_messages().collect();
            assert!(matches!(said[..], [Action::Page(p)] if p == page), "{page:?}: {said:?}");
        }
    }

    /// The buttons on their way in and arrived, on a side strip and a top one.
    #[test]
    fn menu_snapshots() {
        let Some(folder) = std::env::var_os("EDGEMON_SNAPSHOTS") else {
            return;
        };
        let side = Config { edge: Edge::Right, ..Config::default() };
        let all = styles(&side);
        let history = History::default();
        let reading = {
            use edgemon_core::sensors::Sensors;
            edgemon_core::sensors::Mock::default().read(true)
        };
        let folder = std::path::Path::new(&folder);
        for (name, since) in [("menu-flying.png", 100), ("menu-open.png", 5000)] {
            let size = Size::new(96.0, 873.0);
            let strip = view(with_menu(&side, &all, &reading, &history, since), size);
            let mut screen =
                iced_test::Simulator::with_size(iced::Settings::default(), size, strip);
            let shot = screen.snapshot(&Theme::Dark).expect("drawing");
            assert!(shot.matches_image(folder.join(name)).expect("saving"));
        }
        let top = Config { edge: Edge::Top, ..Config::default() };
        let size = Size::new(1470.0, 96.0);
        let strip = view(with_menu(&top, &all, &reading, &history, 5000), size);
        let mut screen = iced_test::Simulator::with_size(iced::Settings::default(), size, strip);
        let shot = screen.snapshot(&Theme::Dark).expect("drawing");
        assert!(shot.matches_image(folder.join("menu-top.png")).expect("saving"));
    }
}
