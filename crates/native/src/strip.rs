//! What is on the strip, the same on every system: the cards, with the fan and
//! menu buttons pinned at the end. The menu itself is `panel.rs`, and the
//! windows around both belong to `app.rs` (Linux) and `mac.rs`.

use std::time::{Duration, Instant};

use edgemon_core::config::{Card, Config, Dial};
use edgemon_core::history::History;
use edgemon_core::media::{Control, Playing};
use edgemon_core::sensors::Reading;
use edgemon_core::theme;
use edgemon_core::{Command, Controller};
use iced::widget::{container, image, Column, Row};
use iced::{Alignment, Element, Length, Size};

use crate::graph;
use crate::cards::{self, Style, GAP};
use crate::controls::{self, FanButtons};
use crate::panel::Page;

/// Something pressed, on the strip or its menu.
#[derive(Debug, Clone)]
pub enum Action {
    /// Open the menu panel, or close it.
    TogglePanel,
    /// Go to another page of it.
    Page(Page),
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
    /// Nothing to change, only to draw again.
    Redraw,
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
    /// The menu panel is open, so its button closes it.
    pub menu_open: bool,
    /// The Boost button's label, when fan control is set up.
    pub fans: Option<String>,
    /// The cards this build can fill.
    pub offered: &'a [Card],
}

/// The cards, with the fan and menu buttons pinned at the end.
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
    let toggle = Action::TogglePanel;
    let bar = controls::bar(look, fans, scene.menu_open, toggle, cross, vertical);

    let past = Some((scene.history, Instant::now()));
    let panels = panels(config, scene.offered, scene.reading, scene.playing, past);
    let grid = cards::grid(panels, cross, room, vertical);
    let dial = |card| match card {
        Card::Clock => Action::Command(Command::ClockFormat),
        card => Action::Command(Command::Dial(card)),
    };
    let body = cards::view(grid, look, scene.art, vertical, Action::Media, Action::MoveCard, dial);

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
            menu_open: false,
            fans: None,
            offered: &Card::ALL,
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
            menu_open: false,
            fans: None,
            offered: &Card::ALL,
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
                        menu_open: false,
                        fans: None,
                        offered: &Card::ALL,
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
}
