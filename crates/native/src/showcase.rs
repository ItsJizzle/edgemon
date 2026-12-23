//! The pictures on the GitHub page, drawn by the app's own code with made-up
//! readings, so nothing from a real desktop ends up in them.
//!
//! The animations are played: each window stays alive between frames, gets
//! real pointer events, and what it says back changes the settings through the
//! same code the app uses. Each window is saved on its own with a list of
//! where it goes; `scripts/showcase.py` puts them together.
//!
//! Run it with that script. It does nothing without `EDGEMON_SHOWCASE`.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use edgemon_core::config::{Card, Config};
use edgemon_core::fans::{FanMode, FanState};
use edgemon_core::history::History;
use edgemon_core::media::{Art, Control, Playing};
use edgemon_core::sensors::{
    Disk, Fan, LocalTime, Memory, Network, Process, Processor, Reading, RunningApp,
};
use edgemon_core::theme::Rgb;
use edgemon_core::{Command, Controller, Edge, Page};
use iced::theme::Base;
use iced::widget::{container, image};
use iced::{mouse, window, Element, Event, Font, Pixels, Point, Size, Theme};
use iced_test::core::clipboard;
use iced_test::core::renderer::{Headless, Style as TextStyle};
use iced_test::runtime::user_interface::{Cache, UserInterface};

use crate::art;
use crate::cards::{self, Style};
use crate::controls::FanBar;
use crate::panel::{self, Change, Shortcut};
use crate::strip::{self, Action, FanLabels, Key, Open};

/// Long after everything has flown in.
const SETTLED: u64 = 5000;
/// The virtual second the pictures start at.
const START: f64 = 90.0;
/// Pixels for each point.
const SHARP: f32 = 2.0;
/// Between the strip and a menu page.
const GAP: f32 = 8.0;
/// One frame of anything that moves.
const FRAME: u64 = 40;

/// A wandering value between 0 and 1, the same every run.
fn wander(t: f64, seed: f64) -> f64 {
    let wave = 0.55 * (t * 0.11 + seed).sin()
        + 0.30 * (t * 0.37 + seed * 2.0).sin()
        + 0.15 * (t * 0.93 + seed * 3.0).sin();
    0.5 + 0.5 * wave
}

fn reading(t: f64, fans: bool) -> Reading {
    let processor = |load: f64, cool: f64, warm: f64| Processor {
        load: load as f32,
        clock_mhz: Some((2400.0 + load * 24.0) as f32),
        temp_c: Some((cool + (warm - cool) * load / 100.0) as f32),
        power_w: Some((28.0 + load * 1.6) as f32),
    };
    let memory = |share: f64, gib: u64| Memory {
        used: (share * (gib << 30) as f64) as u64,
        total: gib << 30,
        clock_mhz: None,
        temp_c: None,
    };
    let second = t.floor();
    let fan = |name: &str, rpm: f64| Fan { name: name.into(), rpm: rpm as u32 };
    Reading {
        time: Some(LocalTime { hour: 20, minute: 24, weekday: 2, day: 15, month: 12 }),
        cpu: processor(8.0 + 70.0 * wander(second, 1.0), 42.0, 78.0),
        ram: Some(memory(0.42 + 0.08 * wander(second * 0.3, 4.0), 32)),
        gpu: Some(processor(20.0 + 75.0 * wander(second, 2.4), 45.0, 74.0)),
        vram: Some(memory(0.3 + 0.1 * wander(second * 0.5, 5.0), 16)),
        disks: vec![Disk {
            used: 640 << 30,
            free: 1260 << 30,
            total: 1900 << 30,
            temp_c: Some(39.0),
        }],
        network: Some(Network {
            down: 5.5e6 * wander(second * 1.7, 6.0).powi(2),
            up: 0.6e6 * wander(second * 1.3, 8.0),
        }),
        fans: if fans {
            vec![
                fan("Rad", 900.0 + 80.0 * wander(second, 3.0)),
                fan("GPU", 1100.0 + 90.0 * wander(second, 7.0)),
            ]
        } else {
            Vec::new()
        },
        uptime_secs: Some(183_900),
        apps: apps(APP_IN_FRONT),
        processes: [("game", 38.0), ("obs", 11.0), ("browser", 4.0)]
            .map(|(name, cpu)| Process { name: name.into(), cpu })
            .to_vec(),
    }
}

const APP_IN_FRONT: u32 = 3;

/// An icon of our own for a made-up app: a rounded square with a simple mark.
fn mark(at: u32, colour: [u8; 3]) -> Art {
    const SIDE: i32 = 96;
    let mut pixels = Vec::new();
    for y in 0..SIDE {
        for x in 0..SIDE {
            let (dx, dy) = (x as f32 - 47.5, y as f32 - 47.5);
            let corner = |d: f32| (d.abs() - 24.0).max(0.0);
            let inside = corner(dx).hypot(corner(dy)) <= 20.0;
            let far = dx.hypot(dy);
            let white = match at {
                // A globe, an envelope, lines of code, a note, a page.
                1 => (far - 24.0).abs() < 3.0 || (dy.abs() < 3.0 && far < 24.0) || {
                    (dx.hypot(dy * 0.45) - 11.0).abs() < 2.5
                },
                2 => {
                    let edge = (dx.abs() - 27.0).abs() < 3.0 && dy.abs() < 21.0;
                    let ends = (dy.abs() - 18.0).abs() < 3.0 && dx.abs() < 28.0;
                    let flap = (dy - (6.0 - dx.abs() * 0.85)).abs() < 3.0 && dx.abs() < 27.0;
                    edge || ends || flap
                }
                3 => [(-16.0, -8.0, 18.0), (-4.0, 0.0, 26.0), (8.0, -8.0, 8.0), (20.0, -2.0, 20.0)]
                    .iter()
                    .any(|&(row, left, long)| {
                        (dy - row).abs() < 3.0 && dx > left - 14.0 && dx < left - 14.0 + long + 8.0
                    }),
                4 => {
                    let head = (dx + 10.0).hypot(dy - 15.0) < 10.0;
                    let stem = (dx - 0.0).abs() < 2.5 && dy > -24.0 && dy < 15.0;
                    let flag = (dy - (-22.0 + dx * 0.5)).abs() < 4.0 && dx > 0.0 && dx < 18.0;
                    head || stem || flag
                }
                _ => dx.abs() < 20.0 && [-18.0, -6.0, 6.0, 18.0].iter().any(|r| (dy - r).abs() < 3.0),
            };
            pixels.extend(if white { [255, 255, 255] } else { colour });
            pixels.push(if inside { 255 } else { 0 });
        }
    }
    Art {
        id: 1000 + u64::from(at),
        width: SIDE as u32,
        height: SIDE as u32,
        pixels: std::sync::Arc::new(pixels),
    }
}

/// Made-up apps, so no real program's name or icon is shown.
fn apps(front: u32) -> Vec<RunningApp> {
    static MARKS: std::sync::OnceLock<Vec<Art>> = std::sync::OnceLock::new();
    let marks = MARKS.get_or_init(|| {
        let colours =
            [[52, 120, 220], [214, 96, 60], [86, 74, 168], [200, 62, 120], [72, 150, 100]];
        colours.into_iter().zip(1..).map(|(colour, at)| mark(at, colour)).collect()
    });
    ["Browser", "Mail", "Editor", "Music", "Notes"]
        .iter()
        .zip(marks)
        .zip(1..)
        .map(|((name, icon), pid)| RunningApp {
            pid,
            name: (*name).into(),
            active: pid == front,
            icon: Some(icon.clone()),
        })
        .collect()
}

/// The minute of readings up to virtual second `t`, ending now.
fn history(t: f64, fans: bool) -> History {
    let mut history = History::default();
    let now = Instant::now();
    for i in (t - 63.0).ceil() as i64..=t.floor() as i64 {
        history.push(now - Duration::from_secs_f64(t - i as f64), &reading(i as f64, fans));
    }
    history
}

/// A made-up song, and a made-up cover: a low sun over bands of colour.
fn song() -> (Playing, image::Handle) {
    const SIDE: u32 = 128;
    let mut pixels = Vec::new();
    for y in 0..SIDE {
        for x in 0..SIDE {
            let (dx, dy) = (x as f32 - 64.0, y as f32 - 58.0);
            let down = y as f32 / SIDE as f32;
            let colour = if (dx * dx + dy * dy).sqrt() < 30.0 {
                [255, 196, 120]
            } else if y > 88 && (y / 7) % 2 == 0 {
                [70, 44, 120]
            } else {
                [(40.0 + 190.0 * down) as u8, 40, (120.0 - 30.0 * down) as u8]
            };
            pixels.extend(colour);
            pixels.push(255);
        }
    }
    let playing = Playing {
        player: "demo".into(),
        title: "Test Signal".into(),
        artist: "Sine Waves".into(),
        playing: true,
        can_previous: true,
        can_play_pause: true,
        can_next: true,
        art: None,
    };
    (playing, image::Handle::from_rgba(SIDE, SIDE, pixels))
}

fn renderer() -> iced::Renderer {
    futures::executor::block_on(<iced::Renderer as Headless>::new(
        Font::with_name("Fira Sans"),
        Pixels(16.0),
        None,
    ))
    .expect("a renderer without a window")
}

/// One window's worth of drawing: events in, messages and pixels out. The
/// cache carries each widget's state to the next frame, as in the app.
fn draw(
    cache: &mut Cache,
    content: Element<'_, Action>,
    size: Size,
    events: &[Event],
    cursor: mouse::Cursor,
) -> (Vec<Action>, Vec<u8>) {
    let mut renderer = renderer();
    let mut ui = UserInterface::build(content, size, std::mem::take(cache), &mut renderer);
    let mut messages = Vec::new();
    let _ = ui.update(events, cursor, &mut renderer, &mut clipboard::Null, &mut messages);
    let theme = Theme::Dark;
    let base = theme.base();
    ui.draw(&mut renderer, &theme, &TextStyle { text_color: base.text_color }, cursor);
    let physical = iced::Size::new(
        (size.width * SHARP).round() as u32,
        (size.height * SHARP).round() as u32,
    );
    let pixels = renderer.screenshot(physical, SHARP, base.background_color);
    *cache = ui.into_cache();
    (messages, pixels)
}

/// The windows saved so far; the same picture is only kept once.
struct Folder {
    path: PathBuf,
    saved: HashSet<u64>,
}

impl Folder {
    fn keep(&mut self, pixels: &[u8], size: Size) -> String {
        let (width, height) =
            ((size.width * SHARP).round() as u32, (size.height * SHARP).round() as u32);
        let mut hasher = DefaultHasher::new();
        (width, height, pixels).hash(&mut hasher);
        let id = hasher.finish();
        let name = format!("w{id:016x}_{width}x{height}");
        if self.saved.insert(id) {
            std::fs::write(self.path.join(format!("{name}.rgba")), pixels).expect("saving");
        }
        name
    }
}

/// The Modes the pretend CoolerControl steps through.
const MODES: [&str; 3] = ["Standard", "Quiet night", "Gaming"];

/// Everything one animation is made of.
struct World<'f> {
    folder: &'f mut Folder,
    controller: Controller,
    /// The made-up app in front.
    front: u32,
    playing: Playing,
    cover: image::Handle,
    /// The room the strip is in: a screen, or just enough for it.
    screen: Size,
    /// Where the strip is kept from the canvas edge.
    margin: f32,
    fans: bool,
    /// The fan Mode that is on, a place in `MODES`.
    mode: usize,
    /// When Boost was pressed.
    boost: Option<u64>,
    startup: bool,
    hotkey: String,
    listening: bool,
    hidden: bool,
    /// How far the strip is slid off its edge, 0 to 1.
    away: f32,
    /// When ☰ was pressed, and the open page with when it was.
    menu: Option<u64>,
    page: Option<(Page, u64)>,
    page_height: f32,
    /// How tall the open page's contents are, and how far down it is turned.
    contents: f32,
    scrolled: f32,
    /// Milliseconds since the animation began.
    clock: u64,
    base: Instant,
    pointer: Point,
    pointing: bool,
    pressed: bool,
    events: Vec<Event>,
    strip_cache: Cache,
    page_cache: Cache,
    /// Shapes under the windows, and the keys shown over them.
    under: Vec<String>,
    keys: Option<String>,
    /// The middle of the keys and their top.
    keys_at: Point,
    frames: Vec<(u64, Vec<String>)>,
}

impl<'f> World<'f> {
    fn new(folder: &'f mut Folder, config: Config, screen: Size, margin: f32) -> Self {
        let (playing, cover) = song();
        Self {
            folder,
            controller: Controller::new(config, None),
            front: APP_IN_FRONT,
            playing,
            cover,
            screen,
            margin,
            fans: false,
            mode: 0,
            boost: None,
            startup: false,
            hotkey: "Control + Option + E".into(),
            listening: false,
            hidden: false,
            away: 0.0,
            menu: None,
            page: None,
            page_height: panel::HEIGHT as f32,
            contents: 0.0,
            scrolled: 0.0,
            clock: 0,
            base: Instant::now(),
            pointer: Point::new(screen.width * 0.5, screen.height * 0.5),
            pointing: false,
            pressed: false,
            events: Vec::new(),
            strip_cache: Cache::default(),
            page_cache: Cache::default(),
            under: Vec::new(),
            keys: None,
            keys_at: Point::new(screen.width / 2.0, screen.height - 110.0),
            frames: Vec::new(),
        }
    }

    fn config(&self) -> &Config {
        &self.controller.config
    }

    fn fan_bar(&self) -> FanBar {
        match self.fans {
            true => FanBar::Boost,
            false => FanBar::None,
        }
    }

    /// The made-up Modes, as CoolerControl would report them.
    fn fan_state(&self) -> FanState {
        let mode = |name: &str| FanMode { uid: name.into(), name: name.into() };
        let on = if self.boost.is_some() { "Boost" } else { MODES[self.mode] };
        FanState {
            ready: self.fans,
            modes: ["Standard", "Quiet night", "Gaming", "Boost"].map(mode).to_vec(),
            active: Some(on.into()),
            can_boost: true,
            boosting: self.boost.is_some(),
            until: None,
            refused: false,
        }
    }

    fn seconds(&self) -> f64 {
        START + self.clock as f64 / 1000.0
    }

    /// Where the strip's window is, on the screen it is docked to.
    fn strip_window(&self) -> (Point, Size) {
        let config = self.config();
        let (w, h, m) = (self.screen.width, self.screen.height, self.margin);
        let thick = config.breadth() as f32;
        let size = if config.edge.is_vertical() {
            Size::new(thick, h - 2.0 * m)
        } else {
            Size::new(w - 2.0 * m, thick)
        };
        let slid = self.away * (thick + m);
        let at = match config.edge {
            Edge::Left => Point::new(m - slid, m),
            Edge::Right => Point::new(w - m - thick + slid, m),
            Edge::Top => Point::new(m, m - slid),
            Edge::Bottom => Point::new(m, h - m - thick + slid),
        };
        (at, size)
    }

    /// Where the open page's window is: beside the strip, level with its button.
    fn page_window(&self) -> Option<(Point, Size)> {
        let (page, _) = self.page?;
        let (strip, size) = self.strip_window();
        let edge = self.config().edge;
        let (wide, tall) = (panel::WIDTH as f32, self.page_height);
        let end = strip::button_end(page, self.fan_bar(), edge.is_vertical());
        let keep = |value: f32, most: f32| value.clamp(0.0, most.max(0.0));
        let at = if edge.is_vertical() {
            let x = match edge {
                Edge::Left => strip.x + size.width + GAP,
                _ => strip.x - GAP - wide,
            };
            let y = strip.y + size.height - end - tall;
            Point::new(x, keep(y, self.screen.height - tall))
        } else {
            let x = strip.x + size.width - end - wide;
            let y = match edge {
                Edge::Top => strip.y + size.height + GAP,
                _ => strip.y - GAP - tall,
            };
            Point::new(keep(x, self.screen.width - wide), y)
        };
        Some((at, Size::new(wide, tall)))
    }

    fn strip_view<'a>(
        &'a self,
        look: &'a Style,
        reading: &'a Reading,
        history: &'a History,
        size: Size,
    ) -> Element<'a, Action> {
        let ago = |when: u64| {
            Instant::now() - Duration::from_millis((self.clock - when).min(SETTLED))
        };
        let scene = strip::Scene {
            config: self.config(),
            look,
            reading,
            history,
            playing: Some(&self.playing),
            art: Some(&self.cover),
            menu: self.menu.map(|opened| Open {
                opened: ago(opened),
                page: self.page.map(|(page, _)| page),
            }),
            fans: self.fans.then(|| FanLabels {
                mode: self.fan_state().mode_name().to_string(),
                boost: Some(match self.boost {
                    None => "Boost".into(),
                    Some(since) => {
                        let left = 600 - (self.clock - since) / 1000;
                        format!("{}:{:02}", left / 60, left % 60)
                    }
                }),
            }),
            offered: &Card::ALL,
        };
        let inner = Size::new(size.width - 2.0 * cards::MARGIN, size.height - 2.0 * cards::MARGIN);
        let strip = container(strip::view(scene, inner))
            .width(size.width)
            .height(size.height)
            .padding(cards::MARGIN);
        let background = look.background;
        container(art::behind(look, strip.into())).style(move |_| background.into()).into()
    }

    fn styles(&self) -> Vec<Style> {
        strip::styles(self.config())
    }

    fn chosen<'a>(&self, styles: &'a [Style]) -> &'a Style {
        styles.iter().find(|s| s.id == self.config().theme).unwrap_or(&styles[0])
    }

    fn page_view<'a>(
        &'a self,
        themes: &'a [Style],
        reading: &'a Reading,
        screens: &'a [String],
        fans: &'a FanState,
        page: Page,
        since: u64,
    ) -> Element<'a, Action> {
        panel::view(panel::Scene {
            config: self.config(),
            look: self.chosen(themes),
            themes,
            reading,
            page,
            opened: Instant::now() - Duration::from_millis(since.min(SETTLED)),
            offered: &Card::ALL,
            screens,
            can_reserve: true,
            can_auto_hide: true,
            needs_access: false,
            startup: self.startup,
            shortcut: Shortcut {
                keys: Some(self.hotkey.clone()),
                listening: self.listening,
                problem: None,
                change: Change::Here { reset: false },
            },
            fans: self.fans.then_some(fans),
        })
    }

    fn measured(&mut self, contents: f32) {
        self.contents = contents;
        self.page_height = panel::fitted(contents) as f32;
        // Shorter contents pull a turned page back.
        self.scrolled = self.scrolled.min((contents - self.page_height + 24.0).max(0.0));
    }

    /// Ask the open page how tall it wants to be, before it is first drawn.
    fn measure(&mut self) {
        let Some((page, _)) = self.page else { return };
        let (themes, reading) = (self.styles(), reading(self.seconds(), self.fans));
        let full = Size::new(panel::WIDTH as f32, panel::HEIGHT as f32);
        let fans = self.fan_state();
        let now = Event::Window(window::Event::RedrawRequested(Instant::now()));
        let (messages, _) = draw(
            &mut Cache::default(),
            self.page_view(&themes, &reading, &[], &fans, page, SETTLED),
            full,
            &[now],
            mouse::Cursor::Unavailable,
        );
        for message in messages {
            if let Action::Measured(contents) = message {
                self.measured(contents);
            }
        }
    }

    /// Draw the windows as they are now, and keep it as a frame.
    fn snap(&mut self, ms: u64) {
        let events = std::mem::take(&mut self.events);
        let now = Event::Window(window::Event::RedrawRequested(
            self.base + Duration::from_millis(self.clock),
        ));
        let mut reading = reading(self.seconds(), self.fans);
        reading.apps = apps(self.front);
        let history = history(self.seconds(), self.fans);
        let themes = self.styles();
        let pointer = self.pointer;
        let pointing = self.pointing;
        // The window the pointer is over gets the events.
        let within = |at: Point, size: Size| {
            let local = Point::new(pointer.x - at.x, pointer.y - at.y);
            let inside = local.x >= 0.0
                && local.y >= 0.0
                && local.x < size.width
                && local.y < size.height;
            (pointing && inside).then_some(local)
        };

        let mut said = Vec::new();
        let mut layers = self.under.clone();
        let page = self.page_window().filter(|_| !self.hidden);
        let over_page = page.and_then(|(at, size)| within(at, size));
        if !self.hidden {
            let (at, size) = self.strip_window();
            // A carried card keeps the pointer even past the strip's edge.
            let local = within(at, size).or_else(|| {
                (self.pressed && over_page.is_none())
                    .then(|| Point::new(pointer.x - at.x, pointer.y - at.y))
            });
            let mut cache = std::mem::take(&mut self.strip_cache);
            let mut mine = if local.is_some() { events.clone() } else { Vec::new() };
            mine.push(now.clone());
            let cursor = local.map_or(mouse::Cursor::Unavailable, mouse::Cursor::Available);
            let content = self.strip_view(self.chosen(&themes), &reading, &history, size);
            let (messages, pixels) = draw(&mut cache, content, size, &mine, cursor);
            self.strip_cache = cache;
            said.extend(messages);
            let name = self.folder.keep(&pixels, size);
            layers.push(format!("W {name} {} {}", at.x, at.y));
        }
        if let (Some((at, size)), Some((which, since))) = (page, self.page) {
            let screens = ["Built-in Display".to_string()];
            let mut cache = std::mem::take(&mut self.page_cache);
            let mut mine = if over_page.is_some() { events } else { Vec::new() };
            mine.push(now);
            let cursor = over_page.map_or(mouse::Cursor::Unavailable, mouse::Cursor::Available);
            let fans = self.fan_state();
            let since = self.clock - since;
            let content = self.page_view(&themes, &reading, &screens, &fans, which, since);
            let (messages, pixels) = draw(&mut cache, content, size, &mine, cursor);
            self.page_cache = cache;
            said.extend(messages);
            let name = self.folder.keep(&pixels, size);
            layers.push(format!("W {name} {} {}", at.x, at.y));
        }
        if let Some(keys) = &self.keys {
            layers.push(format!("K {} {} {keys}", self.keys_at.x, self.keys_at.y));
        }
        if self.pointing {
            layers.push(format!("P {} {} {}", pointer.x, pointer.y, u8::from(self.pressed)));
        }
        self.frames.push((ms, layers));
        self.clock += ms;
        for action in said {
            self.apply(action);
        }
    }

    /// What the app does with what a window says.
    fn apply(&mut self, action: Action) {
        match action {
            Action::ToggleMenu => {
                self.menu = match self.menu {
                    Some(_) => None,
                    None => Some(self.clock),
                };
                self.page = None;
            }
            Action::Page(page) => {
                if self.page.is_some_and(|(open, _)| open == page) {
                    self.page = None;
                } else {
                    self.page = Some((page, self.clock));
                    self.page_cache = Cache::default();
                    self.scrolled = 0.0;
                    self.measure();
                }
            }
            Action::Measured(contents) => self.measured(contents),
            Action::MoveCard(card, onto) => self.controller.move_card(card, onto),
            Action::Theme(id) => self.controller.set_theme(&id),
            Action::Dial(card, dial) => self.controller.set_dial(card, dial),
            Action::Media(Control::PlayPause) => self.playing.playing = !self.playing.playing,
            Action::App(pid) => self.front = pid,
            Action::Startup(on) => self.startup = on,
            Action::Shortcut(Key::Change) => self.listening = true,
            Action::Command(Command::Dial(card)) => {
                let now = reading(self.seconds(), self.fans);
                strip::step_dial(&mut self.controller, card, &now);
            }
            Action::Command(Command::NextFanMode) => {
                self.mode = (self.mode + 1) % MODES.len();
                self.boost = None;
            }
            Action::FanMode(name) => {
                self.mode = MODES.iter().position(|mode| **mode == name).unwrap_or(0);
                self.boost = None;
            }
            Action::Command(Command::Boost) => {
                self.boost = match self.boost {
                    Some(_) => None,
                    None => Some(self.clock),
                };
            }
            Action::Command(command) => {
                let window = (self.config().edge, self.config().breadth());
                self.controller.apply(command, &[]);
                // A new edge or size is a new window.
                if window != (self.config().edge, self.config().breadth()) {
                    self.strip_cache = Cache::default();
                }
            }
            _ => {}
        }
    }

    // ---- what a person does ----

    fn wait(&mut self, ms: u64) {
        self.snap(ms);
    }

    /// Frames for something that is moving on its own.
    fn watch(&mut self, ms: u64) {
        for _ in 0..ms / FRAME {
            self.snap(FRAME);
        }
    }

    /// The pointer goes to `to` in `steps` frames, easing in and out.
    fn travel(&mut self, to: Point, steps: u32) {
        let from = self.pointer;
        self.pointing = true;
        for step in 1..=steps {
            let t = step as f32 / steps as f32;
            let t = t * t * (3.0 - 2.0 * t);
            self.pointer = Point::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
            self.events.push(Event::Mouse(mouse::Event::CursorMoved { position: self.pointer }));
            self.snap(FRAME);
        }
    }

    fn glide(&mut self, to: Point) {
        let steps = ((self.pointer.distance(to) / 45.0) as u32).clamp(4, 10);
        self.travel(to, steps);
    }

    fn down(&mut self) {
        self.pressed = true;
        self.events.push(Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));
    }

    fn up(&mut self) {
        self.pressed = false;
        self.events.push(Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)));
    }

    fn click(&mut self, at: Point) {
        self.glide(at);
        self.wait(120);
        self.down();
        self.snap(140);
        self.up();
        self.snap(FRAME);
        self.snap(FRAME);
    }

    /// Turn the wheel until these words are comfortably on show.
    fn scroll_to(&mut self, words: &str) {
        let (at, size) = self.page_window().expect("a page is open");
        let y = self.place_of(words).1;
        let most = (self.contents - size.height + 24.0).max(0.0);
        let by = (y - size.height * 0.55).clamp(0.0, most) - self.scrolled;
        if by.abs() < 24.0 {
            return;
        }
        self.glide(Point::new(at.x + size.width / 2.0, at.y + size.height / 2.0));
        let steps = 8;
        for _ in 0..steps {
            let delta = mouse::ScrollDelta::Pixels { x: 0.0, y: -by / steps as f32 };
            self.events.push(Event::Mouse(mouse::Event::WheelScrolled { delta }));
            self.scrolled += by / steps as f32;
            self.snap(FRAME);
        }
        self.wait(200);
    }

    // ---- where things are ----

    /// The middle of the stretch of the strip that answers like `wanted`.
    fn on_strip(&self, wanted: impl Fn(&Action) -> bool) -> Point {
        let (at, size) = self.strip_window();
        let reading = reading(self.seconds(), self.fans);
        let history = history(self.seconds(), self.fans);
        let themes = self.styles();
        let mut found = Vec::new();
        let x = size.width / 2.0;
        let mut y = 6.0;
        while y < size.height {
            let content = self.strip_view(self.chosen(&themes), &reading, &history, size);
            let mut screen =
                iced_test::Simulator::with_size(iced::Settings::default(), size, content);
            screen.point_at(Point::new(x, y));
            screen.simulate(iced_test::simulator::click());
            if screen.into_messages().any(|action| wanted(&action)) {
                found.push(y);
            }
            y += 6.0;
        }
        assert!(!found.is_empty(), "nothing on the strip answers like that");
        Point::new(at.x + x, at.y + (found[0] + found[found.len() - 1]) / 2.0)
    }

    fn card(&self, card: Card) -> Point {
        self.on_strip(|action| match action {
            Action::Command(Command::ClockFormat) => card == Card::Clock,
            Action::Command(Command::Dial(of)) => *of == card,
            _ => false,
        })
    }

    /// The ☰ button, or ✕ while the menu is open.
    fn menu_button(&self) -> Point {
        let (at, size) = self.strip_window();
        if self.config().edge.is_vertical() {
            Point::new(at.x + size.width / 2.0, at.y + size.height - cards::MARGIN - 13.0)
        } else {
            Point::new(at.x + size.width - cards::MARGIN - 17.0, at.y + size.height / 2.0)
        }
    }

    fn page_button(&self, page: Page) -> Point {
        let (at, size) = self.strip_window();
        let vertical = self.config().edge.is_vertical();
        let end = strip::button_end(page, self.fan_bar(), vertical);
        if vertical {
            Point::new(at.x + size.width / 2.0, at.y + size.height - end - 13.0)
        } else {
            Point::new(at.x + size.width - end - 32.0, at.y + size.height / 2.0)
        }
    }

    /// The middle of the first words like these on the open page, before any
    /// turning of it.
    fn place_of(&self, words: &str) -> (f32, f32) {
        let (page, _) = self.page.expect("a page is open");
        let (_, size) = self.page_window().expect("a page is open");
        let (themes, reading) = (self.styles(), reading(self.seconds(), self.fans));
        let fans = self.fan_state();
        let content = self.page_view(&themes, &reading, &[], &fans, page, SETTLED);
        let mut screen = iced_test::Simulator::with_size(iced::Settings::default(), size, content);
        let found = screen.find(words).unwrap_or_else(|_| panic!("no {words} on the page"));
        let middle = found.bounds();
        (middle.center_x(), middle.center_y())
    }

    /// Where those words are on the screen now.
    fn label(&self, words: &str) -> Point {
        let (at, size) = self.page_window().expect("a page is open");
        let (x, y) = self.place_of(words);
        let y = y - self.scrolled;
        assert!(y > 0.0 && y < size.height, "{words} is scrolled off");
        Point::new(at.x + x, at.y + y)
    }

    /// On the open page, `x` points across, level with some words and `down`
    /// below them.
    fn beside_label(&self, words: &str, x: f32, down: f32) -> Point {
        let (at, _) = self.page_window().expect("a page is open");
        Point::new(at.x + x, self.label(words).y + down)
    }

    fn open_menu(&mut self, page: Page) {
        self.click(self.menu_button());
        self.watch(320);
        self.click(self.page_button(page));
        self.watch(440);
        assert!(self.page.is_some_and(|(open, _)| open == page), "{page:?} did not open");
    }

    fn close_menu(&mut self) {
        self.click(self.menu_button());
        assert!(self.menu.is_none(), "the menu did not close");
    }

    /// Save the list the script puts together.
    fn finish(self, name: &str, percent: u32) {
        let mut lines =
            vec![format!("C {} {} {percent}", self.screen.width, self.screen.height)];
        for (ms, layers) in self.frames {
            lines.push(format!("F {ms}"));
            lines.extend(layers);
        }
        std::fs::write(self.folder.path.join(format!("{name}.frames")), lines.join("\n"))
            .expect("saving");
    }
}

fn config(theme: &str, cards: &[Card], graphs: &[Card]) -> Config {
    Config {
        edge: Edge::Right,
        theme: theme.into(),
        cards: cards.to_vec(),
        graphs: graphs.to_vec(),
        ..Config::default()
    }
}

use Card::{Clock, Cpu, Disk as Drive, Gpu, Media, Network as Net, Processes, Ram, Uptime};

const USUAL: [Card; 7] = [Clock, Media, Cpu, Gpu, Ram, Drive, Net];
const MARGIN: f32 = 24.0;
/// Room for a strip, a page beside it and a little around them.
const WITH_PAGE: Size = Size::new(2.0 * MARGIN + 320.0 + GAP + 96.0, 920.0);

fn menu(folder: &mut Folder) {
    let mut w = World::new(folder, config("neon", &USUAL, &[Cpu, Net]), WITH_PAGE, MARGIN);
    w.wait(900);
    w.open_menu(Page::Cards);
    w.wait(900);
    w.click(w.page_button(Page::Themes));
    w.watch(440);
    w.wait(600);
    // Two tiles of the page, as laid out in its six hundred points.
    let (at, _) = w.page_window().expect("the themes page");
    w.click(Point::new(at.x + 232.0, at.y + 406.0));
    w.wait(1300);
    assert_eq!(w.config().theme, "catppuccin-latte");
    w.click(Point::new(at.x + 82.0, at.y + 520.0));
    w.wait(1300);
    w.close_menu();
    w.wait(900);
    assert_eq!(w.config().theme, "jetbrains-dark");
    w.finish("menu", 50);
}

fn drag(folder: &mut Folder) {
    let screen = Size::new(96.0 + 2.0 * MARGIN, 760.0);
    let cards = [Clock, Cpu, Gpu, Ram, Drive, Net];
    let mut w = World::new(folder, config("arc", &cards, &[Net]), screen, MARGIN);
    w.wait(900);
    let (cpu, ram, net) = (w.card(Cpu), w.card(Ram), w.card(Net));
    // Where a card is picked up, and where it is carried to.
    for (from, to) in [(ram, Point::new(cpu.x, cpu.y - 30.0)), (net, ram)] {
        w.glide(from);
        w.wait(300);
        w.down();
        w.watch(520);
        w.travel(to, 24);
        w.watch(240);
        w.up();
        w.watch(600);
        w.wait(700);
    }
    assert_ne!(w.config().cards, cards.to_vec(), "nothing moved");
    w.finish("drag", 75);
}

fn clicks(folder: &mut Folder) {
    let screen = Size::new(96.0 + 2.0 * MARGIN, 700.0);
    let cards = [Clock, Media, Cpu, Gpu, Ram];
    let mut w = World::new(folder, config("neon", &cards, &[]), screen, MARGIN);
    w.wait(900);
    let cpu = w.card(Cpu);
    for _ in 0..3 {
        w.click(cpu);
        w.wait(900);
    }
    let clock = w.card(Clock);
    w.click(clock);
    w.wait(900);
    let pause = w.on_strip(|a| matches!(a, Action::Media(Control::PlayPause)));
    w.click(pause);
    w.wait(900);
    w.click(pause);
    w.wait(900);
    assert!(w.config().clock_12h);
    w.finish("clicks", 75);
}

fn views(folder: &mut Folder) {
    let cards = [Clock, Media, Cpu, Gpu, Ram, Drive, Net, Uptime, Processes];
    let mut w =
        World::new(folder, config("synthwave", &cards, &[Cpu, Gpu, Net]), WITH_PAGE, MARGIN);
    w.wait(1800);
    w.open_menu(Page::Cards);
    w.wait(500);
    w.click(w.beside_label("Details under dials", 270.0, 0.0));
    w.wait(800);
    for words in ["CPU", "GPU"] {
        w.scroll_to(words);
        w.click(w.beside_label(words, 86.0, 64.0));
        w.wait(350);
    }
    // Switch the busy ones off.
    for words in ["Music", "Disk", "Network", "Uptime", "Top processes"] {
        w.scroll_to(words);
        w.click(w.beside_label(words, 201.0, 0.0));
        w.wait(350);
    }
    w.close_menu();
    w.wait(2500);
    assert_eq!(w.config().cards, [Clock, Cpu, Gpu, Ram]);
    assert!(!w.config().details);
    assert!(!w.config().graphs.contains(&Cpu) && !w.config().graphs.contains(&Gpu));
    w.finish("views", 50);
}

const DESK: Size = Size::new(1280.0, 800.0);

fn edges(folder: &mut Folder) {
    let mut w = World::new(folder, config("aurora", &USUAL, &[Cpu, Net]), DESK, 0.0);
    w.wait(900);
    w.open_menu(Page::Position);
    w.wait(600);
    for words in ["Bottom", "Left", "Top", "Right"] {
        w.click(w.label(words));
        w.wait(1400);
    }
    w.close_menu();
    w.wait(900);
    assert_eq!(w.config().edge, Edge::Right);
    w.finish("edges", 40);
}

fn sizes(folder: &mut Folder) {
    let screen = Size::new(720.0, 800.0);
    let mut w = World::new(folder, config("lava", &USUAL, &[Cpu, Net]), screen, 0.0);
    w.wait(900);
    w.open_menu(Page::Position);
    w.wait(500);
    for words in ["XS", "M", "L", "XL", "S"] {
        w.click(w.label(words));
        w.wait(1400);
    }
    w.close_menu();
    w.wait(900);
    assert_eq!(w.config().thickness, 96);
    w.finish("sizes", 50);
}

/// The Mac's slide, from `appkit.rs`: how long, and the easing curve.
fn slide(w: &mut World<'_>, coming: bool) {
    let (time, [x1, y1, x2, y2]) = if coming {
        (240.0_f32, [0.16_f32, 1.0, 0.3, 1.0])
    } else {
        (170.0, [0.5, 0.0, 0.85, 0.4])
    };
    let bezier = |a: f32, b: f32, t: f32| {
        3.0 * a * t * (1.0 - t) * (1.0 - t) + 3.0 * b * t * t * (1.0 - t) + t * t * t
    };
    let step = 20;
    w.hidden = false;
    for n in 1..=(time as u64 / step) {
        let x = (n * step) as f32 / time;
        // Find the point on the curve that far through the time.
        let (mut low, mut high) = (0.0_f32, 1.0_f32);
        for _ in 0..30 {
            let middle = (low + high) / 2.0;
            if bezier(x1, x2, middle) < x {
                low = middle;
            } else {
                high = middle;
            }
        }
        let done = bezier(y1, y2, low);
        w.away = if coming { 1.0 - done } else { done };
        w.snap(step);
    }
    w.away = if coming { 0.0 } else { 1.0 };
    w.hidden = !coming;
}

const KEYS: &str = "control option E";

fn hide(folder: &mut Folder) {
    let screen = Size::new(560.0, 800.0);
    let mut w = World::new(folder, config("sakura", &USUAL, &[Cpu, Net]), screen, 0.0);
    w.wait(1200);
    for _ in 0..2 {
        for coming in [false, true] {
            w.keys = Some(KEYS.into());
            w.wait(350);
            slide(&mut w, coming);
            w.wait(300);
            w.keys = None;
            w.wait(800);
        }
    }
    w.finish("hide", 50);
}

/// A plain window of no particular program, `wide` points across.
fn plain_window(wide: f32) -> String {
    format!("R 60 130 {wide} 440")
}

fn windows(folder: &mut Folder) {
    let screen = Size::new(960.0, 800.0);
    let mut w = World::new(folder, config("deep", &USUAL, &[Cpu, Net]), screen, 0.0);
    // It reaches under the strip to the screen's edge.
    let (under, beside) = (plain_window(900.0), plain_window(960.0 - 96.0 - 60.0));
    w.under = vec![under.clone()];
    w.wait(1200);
    w.open_menu(Page::Position);
    w.wait(500);
    w.click(w.beside_label("Move windows out of the way", 270.0, 0.0));
    w.wait(250);
    w.under = vec![beside.clone()];
    w.wait(1500);
    w.close_menu();
    w.wait(900);
    // Hidden, the window goes back; shown, it makes room again.
    w.pointing = false;
    for coming in [false, true] {
        w.keys = Some(KEYS.into());
        w.wait(350);
        slide(&mut w, coming);
        w.wait(250);
        w.under = vec![if coming { beside.clone() } else { under.clone() }];
        w.wait(400);
        w.keys = None;
        w.wait(1100);
    }
    assert!(w.config().reserve);
    w.finish("windows", 50);
}

/// Clicking round the app switcher.
fn switcher(folder: &mut Folder) {
    let screen = Size::new(96.0 + 2.0 * MARGIN, 700.0);
    let cards = [Clock, Card::Apps, Cpu, Gpu];
    let mut w = World::new(folder, config("arc", &cards, &[]), screen, MARGIN);
    w.wait(1100);
    for app in [1, 4, 2] {
        let button = w.on_strip(move |a| matches!(a, Action::App(pid) if *pid == app));
        w.click(button);
        w.wait(1000);
        assert_eq!(w.front, app);
    }
    w.finish("switcher", 75);
}

/// A window covers the strip, the pointer calls it back, the window leaves.
fn autohide(folder: &mut Folder) {
    let screen = Size::new(960.0, 800.0);
    let mut w = World::new(folder, config("aurora", &USUAL, &[Cpu, Net]), screen, 0.0);
    let (short, long) = (760.0, 900.0);
    let grow = |w: &mut World<'_>, from: f32, to: f32| {
        for step in 1..=8 {
            let width = from + (to - from) * step as f32 / 8.0;
            w.under = vec![plain_window(width)];
            w.snap(FRAME);
        }
    };
    w.under = vec![plain_window(short)];
    w.wait(1400);
    grow(&mut w, short, long);
    w.wait(400);
    slide(&mut w, false);
    w.wait(1100);
    w.glide(Point::new(screen.width - 2.0, 400.0));
    w.wait(150);
    slide(&mut w, true);
    w.wait(1500);
    w.glide(Point::new(420.0, 420.0));
    w.wait(400);
    slide(&mut w, false);
    w.wait(900);
    grow(&mut w, long, short);
    w.wait(400);
    slide(&mut w, true);
    w.wait(1200);
    w.finish("autohide", 50);
}

fn centre(folder: &mut Folder) {
    let cards = [Clock, Cpu, Gpu, Ram];
    let mut w = World::new(folder, config("deep", &cards, &[]), WITH_PAGE, MARGIN);
    w.wait(900);
    w.open_menu(Page::Position);
    w.wait(500);
    for _ in 0..2 {
        w.click(w.beside_label("Centre the cards", 270.0, 0.0));
        w.wait(1400);
    }
    w.close_menu();
    w.wait(600);
    w.finish("centre", 50);
}

fn settings(folder: &mut Folder) {
    let screen = Size::new(520.0, WITH_PAGE.height);
    let mut w = World::new(folder, config("samurai", &USUAL, &[Cpu, Net]), screen, MARGIN);
    // Clear of the page and the strip.
    w.keys_at = Point::new(200.0, 260.0);
    w.wait(900);
    w.open_menu(Page::Settings);
    w.wait(500);
    w.click(w.beside_label("Start when you log in", 270.0, 0.0));
    w.wait(900);
    w.click(w.label("Change"));
    w.wait(900);
    w.keys = Some("control option space".into());
    w.wait(500);
    w.listening = false;
    w.hotkey = "Control + Option + Space".into();
    w.wait(900);
    w.keys = None;
    w.wait(1400);
    assert!(w.startup);
    w.finish("settings", 50);
}

fn modes(folder: &mut Folder) {
    let screen = Size::new(520.0, WITH_PAGE.height);
    let cards = [Clock, Cpu, Gpu, Card::Fans];
    let mut w = World::new(folder, config("scanner", &cards, &[]), screen, MARGIN);
    w.fans = true;
    w.wait(900);
    w.open_menu(Page::Settings);
    w.wait(500);
    w.scroll_to("Gaming");
    for name in ["Gaming", "Quiet night", "Standard"] {
        w.click(w.label(name));
        assert_eq!(MODES[w.mode], name, "the Mode was not picked");
        w.wait(1100);
    }
    w.finish("modes", 50);
}

fn wallpaper(folder: &mut Folder) {
    // A made-up wallpaper: a few big patches of colour.
    let patches = [
        (130.0, 180.0, 150.0, Rgb(0x1f, 0x8a, 0x8a)),
        (90.0, 440.0, 160.0, Rgb(0xd9, 0x6c, 0x2f)),
        (190.0, 690.0, 150.0, Rgb(0x8a, 0x3f, 0xb8)),
    ];
    let start = Config {
        wallpaper_main: Some(patches[0].3.hex()),
        wallpaper_second: Some(patches[0].3.hex()),
        ..config("wallpaper", &[Clock, Cpu, Gpu, Ram], &[Cpu])
    };
    let screen = Size::new(820.0, 800.0);
    let mut w = World::new(folder, start, screen, MARGIN);
    w.under = patches
        .iter()
        .map(|(x, y, r, colour)| format!("B {x} {y} {r} {}", colour.hex()))
        .collect();
    w.wait(900);
    w.open_menu(Page::Themes);
    w.wait(600);
    for (patch, second) in [(1, false), (2, true), (0, false)] {
        let words = if second { "Pick end colour" } else { "Pick main colour" };
        w.click(w.label(words));
        w.wait(300);
        let (x, y, _, colour) = patches[patch];
        w.click(Point::new(x, y));
        w.controller.set_picked(second, colour);
        w.wait(1500);
    }
    w.close_menu();
    w.wait(900);
    w.finish("wallpaper", 50);
}

fn boost(folder: &mut Folder) {
    let screen = Size::new(96.0 + 2.0 * MARGIN, 700.0);
    let cards = [Clock, Cpu, Gpu, Card::Fans];
    let mut w = World::new(folder, config("scanner", &cards, &[]), screen, MARGIN);
    w.fans = true;
    w.wait(1100);
    let (at, size) = w.strip_window();
    // The Mode button: each press is the next Mode.
    let mode = Point::new(at.x + size.width / 2.0, at.y + size.height - cards::MARGIN - 92.0);
    for after in ["Quiet night", "Gaming", "Standard"] {
        w.click(mode);
        assert_eq!(MODES[w.mode], after, "the Mode button was not pressed");
        w.wait(900);
    }
    // The Boost button, above the auto switch and the menu button.
    let button = Point::new(at.x + size.width / 2.0, at.y + size.height - cards::MARGIN - 66.0);
    w.click(button);
    for _ in 0..5 {
        w.wait(700);
    }
    assert!(w.boost.is_some(), "Boost was not pressed");
    w.click(button);
    w.wait(1400);
    w.finish("boost", 75);
}

/// Three strips side by side with their graphs moving.
fn live(folder: &mut Folder) {
    let themes = ["arc", "lava", "sakura"];
    let size = Size::new(96.0, 560.0);
    let mut together: Vec<Vec<String>> = vec![Vec::new(); 60];
    for (i, theme) in themes.iter().enumerate() {
        let graphs = [Cpu, Gpu, Net];
        let mut w =
            World::new(folder, config(theme, &[Clock, Cpu, Gpu, Net], &graphs), size, 0.0);
        for _ in 0..60 {
            w.snap(100);
        }
        let x = MARGIN + i as f32 * (size.width + 12.0);
        for (frame, (_, layers)) in w.frames.iter().enumerate() {
            let name = layers[0].split(' ').nth(1).expect("a window");
            together[frame].push(format!("W {name} {x} {MARGIN}"));
        }
    }
    let width = 2.0 * MARGIN + 3.0 * size.width + 2.0 * 12.0;
    let mut lines = vec![format!("C {width} {} 50", size.height + 2.0 * MARGIN)];
    for layers in together {
        lines.push("F 100".into());
        lines.extend(layers);
    }
    std::fs::write(folder.path.join("live.frames"), lines.join("\n")).expect("saving");
}

/// The still pictures, each one frame of its own.
fn stills(folder: &mut Folder) {
    // The strip with its menu open, for the top of the page.
    let mut w = World::new(folder, config("arc", &USUAL, &[Cpu, Net]), WITH_PAGE, MARGIN);
    w.menu = Some(0);
    w.page = Some((Page::Cards, 0));
    w.clock = SETTLED;
    w.measure();
    w.snap(0);
    w.finish("hero", 100);

    // Along the top of a screen.
    let mut top = config("synthwave", &USUAL, &[]);
    top.edge = Edge::Top;
    let screen = Size::new(1200.0 + 2.0 * MARGIN, 96.0 + 2.0 * MARGIN);
    let mut w = World::new(folder, top, screen, MARGIN);
    w.snap(0);
    w.finish("top", 75);

    // Every theme, those that match a code editor in a picture of their own.
    let (mut list, mut editors) = (Vec::new(), Vec::new());
    let editor = ["catppuccin-", "jetbrains-", "everforest-"];
    for theme in edgemon_core::theme::all() {
        let strip = Size::new(96.0, 560.0);
        let cards = [Clock, Cpu, Gpu, Ram];
        let mut w = World::new(folder, config(&theme.id, &cards, &[Cpu]), strip, 0.0);
        w.snap(0);
        let name = w.frames[0].1[0].split(' ').nth(1).expect("a window").to_string();
        let matches = editor.iter().any(|family| theme.id.starts_with(family));
        if matches { &mut editors } else { &mut list }.push(format!("{name} {}", theme.name));
    }
    std::fs::write(folder.path.join("themes.list"), list.join("\n")).expect("saving");
    std::fs::write(folder.path.join("editors.list"), editors.join("\n")).expect("saving");
}

/// A named scene and what draws it.
type Made = (&'static str, fn(&mut Folder));

#[test]
fn showcase() {
    let Some(path) = std::env::var_os("EDGEMON_SHOWCASE") else {
        return;
    };
    let mut folder = Folder { path: path.into(), saved: HashSet::new() };
    let only = std::env::var("EDGEMON_ONLY").unwrap_or_default();
    let all: [Made; 17] = [
        ("stills", stills),
        ("menu", menu),
        ("drag", drag),
        ("clicks", clicks),
        ("views", views),
        ("edges", edges),
        ("sizes", sizes),
        ("hide", hide),
        ("windows", windows),
        ("settings", settings),
        ("wallpaper", wallpaper),
        ("boost", boost),
        ("modes", modes),
        ("live", live),
        ("switcher", switcher),
        ("autohide", autohide),
        ("centre", centre),
    ];
    for (name, make) in all {
        if only.is_empty() || only.split(',').any(|wanted| wanted == name) {
            println!("drawing {name}");
            make(&mut folder);
        }
    }
}
