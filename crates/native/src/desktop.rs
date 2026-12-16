//! The window around the strip on macOS and Windows, and the app behind it.
//! What differs between the two is in `appkit.rs` and `win32.rs`.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use edgemon_core::autostart;
use edgemon_core::history::History;
use edgemon_core::config::{Card, Dial};
#[cfg(target_os = "macos")]
use edgemon_core::mac_media as remote;
#[cfg(windows)]
use edgemon_core::win_media as remote;
use edgemon_core::media::{self, Control, Playing};
use edgemon_core::screen;
use edgemon_core::sensors::{self, Reading, Sensors};
use edgemon_core::theme::Rgb;
use edgemon_core::{Command, Controller, Edge, Effect, Page};
use futures::channel::mpsc::{unbounded, UnboundedReceiver};
use futures::channel::oneshot;
use futures::{Stream, StreamExt};
use iced::widget::{container, image, responsive};
use iced::{keyboard, window, Color, Element, Length, Size, Subscription, Task};

#[cfg(target_os = "macos")]
use crate::appkit as platform;
use crate::art;
use crate::cards::{self, Style};
use crate::controls::FanBar;
use crate::panel::{self, Change};
#[cfg(target_os = "macos")]
use crate::room::{self, Room, Space};
use crate::shortcut::{self, Keys, Press};
use crate::strip::{self, Action, Key, Open, Scene};
#[cfg(windows)]
use crate::win32 as platform;

const VARIANT: &str = "native";
const APP_ID: &str = "app.edgemon.Native";
/// Where the window goes.
#[derive(Debug, Clone)]
pub struct Place {
    pub edge: Edge,
    pub thickness: u32,
    pub docked: bool,
    /// Screen name. `None` is the screen in use.
    pub screen: Option<String>,
    /// Size when floating.
    pub floating: (u32, u32),
    /// Keep other windows out from under it. Windows does this itself when
    /// asked; macOS needs `room`.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub reserve: bool,
    /// Screens chosen to be filled, or not.
    pub fill: BTreeMap<String, bool>,
}

/// The desktop, looked at again while the window is up.
#[derive(Debug, Clone, Default)]
pub struct Seen {
    pub screens: Vec<screen::Screen>,
    /// The screen the window is over.
    pub under: Option<String>,
    /// The mouse button is down.
    pub held: bool,
}

/// Where a window ended up.
#[derive(Debug, Clone, Default)]
pub struct Placed {
    /// The screens there are.
    pub screens: Vec<screen::Screen>,
    /// The screen it is on, and whether it has all of it.
    pub on: screen::Placement,
    /// The usable part of that screen, for keeping other windows out.
    #[cfg_attr(windows, allow(dead_code))]
    pub usable: Option<platform::Usable>,
}

/// How a page's window is put in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    /// There but see-through, while it works out how tall it is.
    Hidden,
    /// Fading in, a little out from the strip.
    Arriving,
    /// Simply moved or resized.
    Staying,
}

/// What is playing, on its way from the music thread.
static PLAYING: Mutex<Option<UnboundedReceiver<Option<Playing>>>> = Mutex::new(None);

fn playing() -> impl Stream<Item = Message> {
    let receiver = PLAYING.lock().ok().and_then(|mut slot| slot.take());
    futures::stream::iter(receiver).flatten().map(Message::Playing)
}

/// Key presses and the panel losing the keyboard, for choosing a new hotkey.
fn typed(event: iced::Event, _: iced::event::Status, id: window::Id) -> Option<Message> {
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed { physical_key, modifiers, .. }) => {
            Some(Message::Pressed(id, physical_key, modifiers))
        }
        iced::Event::Window(window::Event::Unfocused) => Some(Message::Unfocused(id)),
        _ => None,
    }
}

/// Commands from `--toggle` and the hotkey wait here for the UI to pick them up.
static COMMANDS: Mutex<Option<UnboundedReceiver<Command>>> = Mutex::new(None);

fn commands() -> impl Stream<Item = Message> {
    let receiver = COMMANDS.lock().ok().and_then(|mut slot| slot.take());
    futures::stream::iter(receiver).flatten().map(Message::Command)
}

#[derive(Debug, Clone)]
enum Message {
    Tick,
    /// Another frame of a moving graph.
    Frame,
    /// Only to have everything painted again.
    Redraw,
    /// Another frame of the menu flying in.
    Fly,
    ToggleMenu,
    Page(Page),
    Measured(f32),
    /// Time to show a new page's window.
    Reveal,
    Dial(Card, Dial),
    Startup(bool),
    Shortcut(Key),
    Pressed(window::Id, keyboard::key::Physical, keyboard::Modifiers),
    Unfocused(window::Id),
    /// Save a problem report; only offered on Windows.
    Report,
    Command(Command),
    Playing(Option<Playing>),
    Media(Control),
    MoveCard(Card, Card),
    Theme(String),
    /// The colour picker answered; `true` is the second colour.
    Picked(bool, Option<Rgb>),
    /// The window is in place.
    Placed(Placed),
    /// What the desktop looks like now.
    Looked(Seen),
    /// The new window has had time to draw: slide it on.
    Appear,
    /// The strip has finished sliding on.
    Arrived,
    /// Whether the strip is out of the way of a full-screen program.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    Aside(bool),
    /// The strip has finished sliding off; the number says for which hide.
    Gone(u64),
    Closed(window::Id),
}

/// Settings a window needs beyond the usual ones on this system.
fn window_settings(panel: bool) -> window::Settings {
    #[cfg(windows)]
    return window::Settings {
        platform_specific: window::settings::PlatformSpecific {
            skip_taskbar: true,
            corner_preference: if panel {
                window::settings::platform::CornerPreference::Round
            } else {
                window::settings::platform::CornerPreference::DoNotRound
            },
            ..Default::default()
        },
        ..Default::default()
    };
    #[cfg(target_os = "macos")]
    {
        let _ = panel;
        window::Settings::default()
    }
}

/// Give a window the keyboard.
fn focus(id: window::Id) -> Task<Message> {
    // The window library thinks a window it did not show cannot be focused.
    #[cfg(windows)]
    return window::run(id, |window| platform::focus(window)).discard();
    #[cfg(target_os = "macos")]
    window::gain_focus(id)
}

impl From<Action> for Message {
    fn from(action: Action) -> Self {
        match action {
            Action::ToggleMenu => Self::ToggleMenu,
            Action::Page(page) => Self::Page(page),
            Action::Measured(height) => Self::Measured(height),
            Action::Dial(card, dial) => Self::Dial(card, dial),
            Action::Startup(on) => Self::Startup(on),
            Action::Shortcut(key) => Self::Shortcut(key),
            // No fan control here.
            Action::FanMode(_) => Self::Redraw,
            Action::Report => Self::Report,
            Action::Redraw => Self::Redraw,
            Action::Command(command) => Self::Command(command),
            Action::Media(control) => Self::Media(control),
            Action::MoveCard(card, onto) => Self::MoveCard(card, onto),
            Action::Theme(id) => Self::Theme(id),
        }
    }
}

struct App {
    controller: Controller,
    sensors: Box<dyn Sensors>,
    reading: Reading,
    history: History,
    /// How long between graph frames, worked out from each new reading.
    graph_frame: Duration,
    /// When the menu's buttons set off; `None` while the menu is closed.
    menu: Option<Instant>,
    /// The open page's window, the page, and when its blocks set off.
    panel: Option<window::Id>,
    page: Page,
    page_opened: Instant,
    /// How tall that window is to be, once the page has said.
    height: u32,
    /// The window is open but see-through until then; counts the wait.
    waiting: Option<u32>,
    /// The hotkey, and whether the menu is waiting for a new one.
    keys: Keys,
    listening: bool,
    problem: Option<String>,
    /// EdgeMon starts when you log in.
    startup: bool,
    /// Flips on every change but a graph's frame, to have everything painted
    /// again: only those frames are trusted to repaint just what moved.
    repaint: bool,
    window: Option<window::Id>,
    /// The window is open but still see-through, waiting to slide on.
    unseen: bool,
    /// It is in place, so it can be moved.
    placed: bool,
    /// Counts slides, so a hide that was overtaken does not close the window.
    slides: u64,
    screens: Vec<String>,
    /// What is known about each, and which one the strip is on.
    monitors: Vec<screen::Screen>,
    on: screen::Placement,
    /// The menu was open when the window was rebuilt.
    reopen: bool,
    /// The usable part of the strip's screen, for keeping windows out.
    #[cfg(target_os = "macos")]
    usable: Option<platform::Usable>,
    #[cfg(target_os = "macos")]
    room: Room,
    /// Whether macOS lets us move other apps' windows.
    #[cfg(target_os = "macos")]
    trusted: bool,
    /// Standing aside for a full-screen program.
    aside: bool,
    styles: Vec<Style>,
    /// `None` with `--mock`, which has no real player behind it.
    player: Option<remote::Remote>,
    playing: Option<Playing>,
    /// The playing picture, ready to draw.
    art: Option<(u64, image::Handle)>,
}

pub fn run() -> iced::Result {
    let Some(launch) = edgemon_core::start(VARIANT) else {
        return Ok(());
    };
    let (sender, receiver) = unbounded();
    if let Ok(mut slot) = COMMANDS.lock() {
        *slot = Some(receiver);
    }
    let pressed = sender.clone();
    edgemon_core::serve(VARIANT, APP_ID, "", move |command| {
        let _ = sender.unbounded_send(command);
    });

    let controller = launch.controller;
    let mock = launch.mock;
    let player = (!mock).then(|| {
        let (sender, receiver) = unbounded();
        if let Ok(mut slot) = PLAYING.lock() {
            *slot = Some(receiver);
        }
        remote::spawn(move |playing| {
            let _ = sender.unbounded_send(playing);
        })
    });
    iced::daemon(
        move || {
            // The boot runs on the main thread, where the hotkey has to be made.
            let pressed = pressed.clone();
            let keys = Keys::new(move || {
                let _ = pressed.unbounded_send(Command::Toggle);
            });
            App::new(controller.clone(), mock, player.clone(), keys)
        },
        App::update,
        App::view,
    )
    .title(|_: &App, _| "EdgeMon".to_string())
    .subscription(App::subscription)
    .style(|app: &App, _theme| iced::theme::Style {
        background_color: app.background(),
        text_color: app.look().text,
    })
    .run()
}

impl App {
    fn new(
        controller: Controller,
        mock: bool,
        player: Option<remote::Remote>,
        mut keys: Keys,
    ) -> (Self, Task<Message>) {
        let problem = keys.set(shortcut::saved(controller.config.hotkey.as_deref())).err();
        if !mock {
            autostart::refresh(APP_ID);
        }
        let mut app = Self {
            controller,
            sensors: sensors::source(mock),
            reading: Reading::default(),
            history: History::default(),
            graph_frame: crate::graph::CALM,
            menu: None,
            panel: None,
            page: Page::default(),
            page_opened: Instant::now(),
            height: panel::HEIGHT,
            waiting: None,
            keys,
            listening: false,
            problem,
            startup: autostart::enabled(APP_ID),
            repaint: false,
            window: None,
            unseen: false,
            placed: false,
            slides: 0,
            screens: Vec::new(),
            monitors: Vec::new(),
            on: screen::Placement::default(),
            reopen: false,
            #[cfg(target_os = "macos")]
            usable: None,
            #[cfg(target_os = "macos")]
            room: Room::new(),
            #[cfg(target_os = "macos")]
            trusted: room::trusted(),
            aside: false,
            styles: Vec::new(),
            player,
            playing: None,
            art: None,
        };
        app.styles = strip::styles(&app.controller.config);
        if mock {
            app.show_playing(Some(media::mock()));
        }
        app.reading = app.sensors.read(false);
        app.history.push(Instant::now(), &app.reading);
        let task = app.open(true);
        (app, task)
    }

    /// The chosen theme, or the first one if it has gone.
    fn look(&self) -> &Style {
        let id = &self.controller.config.theme;
        self.styles
            .iter()
            .find(|style| style.id == *id)
            .unwrap_or(&self.styles[0])
    }

    /// Processes are only listed while their card is on the strip.
    fn read(&mut self) -> Reading {
        let shown = self.window.is_some();
        let processes = shown && self.controller.config.cards.contains(&Card::Processes);
        if shown && self.controller.config.cards.contains(&Card::Media) {
            if let Some(player) = &self.player {
                // The answer comes back later as `Message::Playing`.
                player.refresh();
            }
        }
        self.sensors.read(processes)
    }

    /// A new reading, kept for the graphs too.
    fn refresh(&mut self) {
        self.reading = self.read();
        self.history.push(Instant::now(), &self.reading);
        self.graph_frame = strip::graph_frame(&self.scene());
    }

    fn show_playing(&mut self, playing: Option<Playing>) {
        strip::ready_art(&mut self.art, playing.as_ref());
        self.playing = playing;
    }

    /// Where the window goes with the settings as they are.
    fn place(&self) -> Place {
        let config = &self.controller.config;
        let floating =
            strip::float_size(config, &Card::ALL, &self.reading, self.playing.as_ref());
        Place {
            edge: config.edge,
            thickness: config.thickness,
            docked: config.pinned,
            screen: config.monitor.clone(),
            floating,
            reserve: config.reserve,
            fill: config.fill.clone(),
        }
    }

    /// The same, for a window that is up: it stays on the screen it went on.
    fn placed_at(&self) -> Place {
        let mut place = self.place();
        place.screen = self.on.screen.clone().or(place.screen);
        place
    }

    /// Screens that come, go or are turned, and a window dragged to another.
    fn look_around(&self) -> Task<Message> {
        match self.window {
            Some(id) if self.placed && self.controller.visible => {
                window::run(id, |window| platform::look(window)).map(Message::Looked)
            }
            _ => Task::none(),
        }
    }

    /// Close the window and open it again as the settings now have it.
    fn rebuild(&mut self) -> Task<Message> {
        // The menu goes back up once the new window is placed.
        self.reopen = self.panel.is_some();
        let panel = self.close_panel();
        let close = self.close();
        Task::batch([panel, close, self.open(false)])
    }

    /// Open the window: `sliding` on from its edge, or simply there.
    fn open(&mut self, sliding: bool) -> Task<Message> {
        let place = self.place();
        let floating = place.floating;
        self.unseen = sliding;
        self.placed = false;
        self.aside = false;
        let config = &self.controller.config;
        // Floating is an ordinary window with a title bar to drag it by.
        let (id, opened) = window::open(window::Settings {
            size: Size::new(floating.0 as f32, floating.1 as f32),
            decorations: !config.pinned,
            resizable: false,
            level: if config.pinned { window::Level::AlwaysOnTop } else { window::Level::Normal },
            // `platform::place` shows it, once it is where it belongs.
            visible: false,
            ..window_settings(false)
        });
        self.window = Some(id);
        opened.then(move |id| {
            let place = place.clone();
            window::run(id, move |window| {
                platform::hide_from_dock();
                platform::place(window, &place, sliding)
            })
            .map(Message::Placed)
        })
    }

    /// Show the colour picker; the answer comes back as `Message::Picked`.
    fn pick(&self, second: bool) -> Task<Message> {
        let Some(id) = self.window else {
            return Task::none();
        };
        // `window::run` puts us on the main thread, where the Mac's picker has
        // to be.
        window::run(id, |_| {
            let (sender, receiver) = oneshot::channel();
            platform::pick_colour(move |colour| {
                let _ = sender.send(colour);
            });
            receiver
        })
        .then(move |receiver| {
            Task::perform(receiver, move |colour| {
                Message::Picked(second, colour.ok().flatten())
            })
        })
    }

    /// Slide the window on, or off. Off ends with `Message::Gone`.
    fn slide(&mut self, coming: bool) -> Task<Message> {
        let Some(id) = self.window else {
            return Task::none();
        };
        self.slides += 1;
        let (number, place) = (self.slides, self.placed_at());
        window::run(id, move |window| {
            let (sender, receiver) = oneshot::channel();
            let sender = Cell::new(Some(sender));
            platform::slide(window, &place, coming, move || {
                if let Some(sender) = sender.take() {
                    let _ = sender.send(());
                }
            });
            receiver
        })
        .then(move |receiver| {
            Task::perform(receiver, move |_| {
                if coming {
                    Message::Arrived
                } else {
                    Message::Gone(number)
                }
            })
        })
    }

    fn close(&mut self) -> Task<Message> {
        let Some(id) = self.window.take() else {
            return Task::none();
        };
        // Windows holds the strip's room until it is told otherwise.
        #[cfg(windows)]
        return window::run(id, |window| platform::release(window))
            .discard()
            .chain(window::close(id));
        #[cfg(target_os = "macos")]
        window::close(id)
    }

    /// Windows only: keep the docked strip where it belongs as screens, the
    /// taskbar and full-screen programs come and go.
    fn upkeep(&self) -> Task<Message> {
        #[cfg(windows)]
        if let Some(id) = self.window {
            if self.placed && self.controller.visible {
                let place = self.placed_at();
                return window::run(id, move |window| platform::upkeep(window, &place))
                    .map(Message::Aside);
            }
        }
        Task::none()
    }

    /// Open the menu's current page in its own window. It stays see-through
    /// until the page has said how tall it is.
    fn open_panel(&mut self) -> Task<Message> {
        if self.window.is_none() || self.panel.is_some() {
            return Task::none();
        }
        // A filled screen has no room beside it: the page goes over the cards.
        if self.on.fill {
            self.panel = self.window;
            self.page_opened = Instant::now();
            self.problem = None;
            self.height = panel::HEIGHT;
            return Task::none();
        }
        let (id, opened) = window::open(window::Settings {
            size: Size::new(panel::WIDTH as f32, panel::HEIGHT as f32),
            decorations: false,
            resizable: false,
            level: window::Level::AlwaysOnTop,
            // `platform::place_panel` shows it, once it is where it belongs.
            visible: false,
            ..window_settings(true)
        });
        self.panel = Some(id);
        self.problem = None;
        self.height = panel::HEIGHT;
        self.waiting = Some(0);
        opened.discard().chain(self.beside_strip(Show::Hidden))
    }

    /// Put the page's window next to the strip as it is now.
    fn beside_strip(&self, show: Show) -> Task<Message> {
        let (Some(strip), Some(panel)) = (self.window, self.panel) else {
            return Task::none();
        };
        if strip == panel {
            return Task::none();
        }
        let place = self.placed_at();
        let size = (f64::from(panel::WIDTH), f64::from(self.height));
        let end = f64::from(strip::button_end(self.page, FanBar::None, place.edge.is_vertical()));
        window::run(strip, |window| platform::frame_of(window)).then(move |strip| {
            let place = place.clone();
            window::run(panel, move |window| {
                platform::place_panel(window, &place, strip, size, end, show)
            })
            .discard()
        })
    }

    /// The page is measured, or has taken too long: let it be seen.
    fn reveal(&mut self) -> Task<Message> {
        let Some(id) = self.panel else {
            return Task::none();
        };
        self.waiting = None;
        self.page_opened = Instant::now();
        self.beside_strip(Show::Arriving).chain(focus(id))
    }

    fn close_panel(&mut self) -> Task<Message> {
        self.stop_listening();
        self.waiting = None;
        match self.panel.take().filter(|id| Some(*id) != self.window) {
            Some(id) => window::close(id),
            None => Task::none(),
        }
    }

    /// Open the menu at a page, or close that page if it is the one open.
    fn show_page(&mut self, page: Page) -> Task<Message> {
        if self.window.is_none() {
            return Task::none();
        }
        self.menu.get_or_insert_with(Instant::now);
        if self.panel.is_some() && self.page == page {
            return self.close_panel();
        }
        self.stop_listening();
        self.page = page;
        if self.panel.is_none() {
            return self.open_panel();
        }
        // The window is there: the new page flies in and says its own height.
        self.page_opened = Instant::now();
        self.beside_strip(Show::Staying)
    }

    fn close_menu(&mut self) -> Task<Message> {
        self.menu = None;
        self.close_panel()
    }

    fn toggle_menu(&mut self) -> Task<Message> {
        if self.menu.is_some() {
            return self.close_menu();
        }
        if self.window.is_some() {
            self.menu = Some(Instant::now());
        }
        Task::none()
    }

    /// Back to the saved key, if the menu had let go of it to hear a new one.
    fn stop_listening(&mut self) {
        if std::mem::take(&mut self.listening) {
            let saved = shortcut::saved(self.controller.config.hotkey.as_deref());
            self.problem = self.keys.set(saved).err();
        }
    }

    /// Try a new key; keep the old one if it cannot be had.
    fn take_keys(&mut self, key: global_hotkey::hotkey::HotKey) {
        self.listening = false;
        match self.keys.set(key) {
            Ok(()) => {
                let usual = key == shortcut::usual();
                self.controller.set_hotkey((!usual).then(|| key.into_string()));
                self.problem = None;
            }
            Err(problem) => {
                let saved = shortcut::saved(self.controller.config.hotkey.as_deref());
                let _ = self.keys.set(saved);
                self.problem = Some(problem);
            }
        }
    }

    /// Keep other windows out from under a docked strip that is showing, if asked.
    #[cfg(target_os = "macos")]
    fn keep_room(&mut self) {
        let config = &self.controller.config;
        let wanted =
            config.reserve && config.pinned && self.controller.visible && !self.on.fill;
        let space = self.usable.filter(|_| wanted).map(|screen| Space {
            screen,
            edge: config.edge,
            thickness: f64::from(config.thickness),
        });
        self.room.keep(space);
    }

    /// A change too small to see, which the drawing library takes as a reason
    /// to paint the whole window.
    fn background(&self) -> Color {
        let mut color = self.look().background;
        if self.repaint {
            color.b += if color.b < 0.5 { 1.0 / 255.0 } else { -1.0 / 255.0 };
        }
        color
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        if !matches!(message, Message::Frame) {
            self.repaint = !self.repaint;
        }
        let task = self.act(message);
        #[cfg(target_os = "macos")]
        self.keep_room();
        task
    }

    fn act(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tick => {
                #[cfg(target_os = "macos")]
                {
                    self.trusted = room::trusted();
                }
                self.refresh();
                return Task::batch([self.upkeep(), self.look_around()]);
            }
            Message::ToggleMenu => return self.toggle_menu(),
            Message::Page(page) => return self.show_page(page),
            Message::Measured(height) => {
                let height = panel::fitted(height);
                if self.panel.is_some() && height != self.height {
                    self.height = height;
                    if self.waiting.is_none() {
                        return self.beside_strip(Show::Staying);
                    }
                }
                // Measured: no more waiting than it takes to draw.
                if self.waiting.is_some() {
                    self.waiting = Some(u32::MAX);
                }
            }
            Message::Reveal => match self.waiting {
                Some(ticks) if ticks < 8 => self.waiting = Some(ticks + 1),
                Some(_) => return self.reveal(),
                None => {}
            },
            Message::Dial(card, dial) => self.controller.set_dial(card, dial),
            Message::Startup(on) => {
                if let Err(error) = autostart::set(APP_ID, on) {
                    eprintln!("edgemon: start at login not changed: {error}");
                }
                self.startup = autostart::enabled(APP_ID);
            }
            Message::Shortcut(Key::Change) => {
                // Let go of the key, or pressing it again would hide the strip.
                self.keys.clear();
                self.listening = true;
                self.problem = None;
                return self.panel.map_or_else(Task::none, focus);
            }
            Message::Shortcut(Key::Cancel) => self.stop_listening(),
            Message::Shortcut(Key::Reset) => self.take_keys(shortcut::usual()),
            Message::Pressed(id, key, held) if self.panel == Some(id) => {
                if self.listening {
                    match shortcut::read(key, held) {
                        Press::Keys(keys) => self.take_keys(keys),
                        Press::Cancel => self.stop_listening(),
                        Press::Wait => {}
                        Press::Refused(why) => self.problem = Some(why.into()),
                    }
                } else if key == keyboard::key::Physical::Code(keyboard::key::Code::Escape) {
                    return self.close_menu();
                }
            }
            Message::Unfocused(id) if self.panel == Some(id) => self.stop_listening(),
            Message::Pressed(..) | Message::Unfocused(_) | Message::Redraw => {}
            Message::Looked(seen) => {
                let floating = !self.controller.config.pinned && !self.on.fill;
                let change = screen::change(
                    &self.monitors,
                    &seen.screens,
                    self.on.screen.as_deref(),
                    seen.under.as_deref(),
                    floating,
                    seen.held,
                );
                match change {
                    screen::Change::Nothing => {}
                    // A second look may arrive before the new window is placed.
                    screen::Change::Replace if self.placed => return self.rebuild(),
                    screen::Change::Replace => {}
                    screen::Change::Moved(name) => {
                        let fills = self.monitors.iter().any(|screen| {
                            screen.name == name && screen.fills(&self.controller.config.fill)
                        });
                        let effect = self.controller.moved_to(&name, fills);
                        self.on.screen = Some(name);
                        if effect == Effect::Rebuild && self.placed {
                            return self.rebuild();
                        }
                    }
                }
            }
            Message::Placed(placed) => {
                self.screens = placed.screens.iter().map(|screen| screen.name.clone()).collect();
                self.monitors = placed.screens;
                self.on = placed.on;
                // A screen it fills is one to come back to.
                if let Some(screen) = self.on.screen.as_ref().filter(|_| self.on.fill) {
                    if self.controller.config.monitor.is_none() {
                        self.controller.remember_screen(screen);
                    }
                }
                #[cfg(target_os = "macos")]
                {
                    self.usable = placed.usable;
                }
                self.placed = true;
                if std::mem::take(&mut self.reopen) {
                    return self.open_panel();
                }
                // A new edge or size: the open page follows the strip.
                let show = if self.waiting.is_some() { Show::Hidden } else { Show::Staying };
                return self.beside_strip(show);
            }
            Message::Appear if self.unseen => {
                self.unseen = false;
                return self.slide(true);
            }
            Message::Appear => {}
            Message::Arrived => return self.upkeep(),
            Message::Aside(aside) => self.aside = aside,
            // Unless it has been asked back since.
            Message::Gone(number) if number == self.slides && !self.controller.visible => {
                return self.close();
            }
            Message::Gone(_) => {}
            Message::Playing(playing) => self.show_playing(playing),
            // Written by a second copy of ourselves, as reading everything
            // takes a few seconds.
            Message::Report => {
                let report = std::env::current_exe()
                    .and_then(|exe| std::process::Command::new(exe).arg("--report").spawn());
                if let Err(error) = report {
                    eprintln!("edgemon: could not start the problem report: {error}");
                }
            }
            Message::Media(control) => match &self.player {
                Some(player) => player.control(control),
                // With made-up music, only play and pause do anything.
                None if control == Control::PlayPause => {
                    if let Some(playing) = &mut self.playing {
                        playing.playing = !playing.playing;
                    }
                }
                None => {}
            },
            Message::MoveCard(card, onto) => self.controller.move_card(card, onto),
            Message::Theme(id) => self.controller.set_theme(&id),
            Message::Picked(second, colour) => {
                if let Some(colour) = colour {
                    self.controller.set_picked(second, colour);
                    strip::set_wallpaper(&mut self.styles, &self.controller.config);
                }
            }
            // With the strip hidden, asking for the menu brings both.
            Message::Command(command @ (Command::Menu | Command::Page(_))) => {
                let shown = if self.controller.visible {
                    Task::none()
                } else {
                    self.act(Message::Command(Command::Show))
                };
                let menu = match command {
                    Command::Page(page) => self.show_page(page),
                    _ => self.toggle_menu(),
                };
                return shown.chain(menu);
            }
            Message::Command(Command::Dial(card)) => {
                strip::step_dial(&mut self.controller, card, &self.reading);
            }
            // No fan control here: fans are only watched.
            Message::Command(Command::Boost | Command::FanAuto) => {}
            Message::Command(command) => {
                let effect = match command {
                    Command::Fill(choice) => match &self.on.screen {
                        Some(screen) => self.controller.set_fill(screen, choice),
                        None => Effect::Nothing,
                    },
                    _ => {
                        // "The next screen" counts from the one it is on.
                        let unpicked = self.controller.config.monitor.is_none();
                        if let Some(on) = self.on.screen.as_ref() {
                            if command == Command::NextScreen && unpicked {
                                self.controller.remember_screen(on);
                            }
                        }
                        self.controller.apply(command, &self.screens)
                    }
                };
                if command == Command::ToggleReserve {
                    #[cfg(target_os = "macos")]
                    {
                        self.trusted = room::trusted();
                        if self.controller.config.reserve && !self.trusted {
                            room::ask();
                        }
                    }
                    // On the Mac nothing about our own window changes.
                    let task = self.upkeep();
                    return task.chain(self.beside_strip(Show::Staying));
                }
                return match effect {
                    Effect::Nothing => Task::none(),
                    Effect::Show => {
                        // A window still sliding off turns round; else a new one.
                        let task = match self.window {
                            Some(_) if !self.unseen => self.slide(true),
                            Some(_) => Task::none(),
                            None => self.open(true),
                        };
                        // Read now, so the cards do not show old numbers.
                        self.refresh();
                        task
                    }
                    // Not seen yet, so there is nothing to slide off.
                    Effect::Hide => {
                        let panel = self.close_menu();
                        let strip = if self.unseen { self.close() } else { self.slide(false) };
                        Task::batch([panel, strip])
                    }
                    Effect::Pick(second) => self.pick(second),
                    Effect::Rebuild => {
                        // Windows go back until we know where the strip ends up.
                        #[cfg(target_os = "macos")]
                        {
                            self.usable = None;
                        }
                        self.rebuild()
                    }
                    Effect::Quit => {
                        #[cfg(target_os = "macos")]
                        self.room.stop();
                        #[cfg(windows)]
                        platform::forget();
                        std::process::exit(0)
                    }
                };
            }
            // Closed by the user, not by us: treat it as hidden.
            Message::Closed(id) if self.window == Some(id) => {
                #[cfg(windows)]
                platform::forget();
                self.window = None;
                self.controller.visible = false;
                return self.close_menu();
            }
            Message::Closed(id) if self.panel == Some(id) => {
                self.stop_listening();
                self.panel = None;
                self.waiting = None;
            }
            Message::Closed(_) | Message::Frame | Message::Fly => {}
        }
        Task::none()
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut all = vec![
            Subscription::run(commands),
            Subscription::run(playing),
            window::close_events().map(Message::Closed),
        ];
        if self.panel.is_some() {
            all.push(iced::event::listen_with(typed));
        }
        if self.waiting.is_some() {
            all.push(iced::time::every(Duration::from_millis(25)).map(|_| Message::Reveal));
        }
        // Frames for the menu only while something in it is still arriving.
        let page_moving = self.panel.is_some()
            && self.waiting.is_none()
            && panel::moving(self.page_opened);
        if self.window.is_some() && (strip::menu_moving(&self.scene()) || page_moving) {
            all.push(iced::time::every(Duration::from_millis(16)).map(|_| Message::Fly));
        }
        if self.window.is_some() && !self.aside && strip::graph_moving(&self.scene()) {
            all.push(iced::time::every(self.graph_frame).map(|_| Message::Frame));
        }
        // A moment for the new window to draw before it is seen.
        if self.unseen && self.placed {
            all.push(iced::time::every(Duration::from_millis(30)).map(|_| Message::Appear));
        }
        // Hidden means no timer, so no readings and no redraws.
        if self.window.is_some() {
            all.push(iced::time::every(Duration::from_secs(1)).map(|_| Message::Tick));
        }
        Subscription::batch(all)
    }

    fn view(&self, window: window::Id) -> Element<'_, Message> {
        if self.panel == Some(window) && self.window != Some(window) {
            return panel::view(self.panel_scene()).map(Message::from);
        }
        // `responsive` tells us how long the strip really is.
        let strip =
            container(responsive(move |size| strip::view(self.scene(), size).map(Message::from)))
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(cards::MARGIN);
        let strip = art::behind(self.look(), strip.into());
        if self.on.fill && self.panel.is_some() {
            let page = move || panel::view(self.panel_scene()).map(Message::from);
            return strip::over(strip, page, self.height);
        }
        strip
    }

    fn scene(&self) -> Scene<'_> {
        Scene {
            config: &self.controller.config,
            look: self.look(),
            reading: &self.reading,
            history: &self.history,
            playing: self.playing.as_ref(),
            art: self.art.as_ref().map(|(_, handle)| handle),
            menu: self.menu.map(|opened| Open {
                opened,
                page: self.panel.map(|_| self.page),
            }),
            fans: None,
            offered: &Card::ALL,
            filled: self.on.fill,
        }
    }

    fn on_screen(&self) -> Option<panel::OnScreen> {
        let name = self.on.screen.clone()?;
        let slim = self.monitors.iter().any(|screen| screen.name == name && screen.is_slim());
        let choice = self.controller.config.fill.get(&name).copied();
        Some(panel::OnScreen { name, filled: self.on.fill, choice, slim })
    }

    fn panel_scene(&self) -> panel::Scene<'_> {
        let saved = shortcut::saved(self.controller.config.hotkey.as_deref());
        panel::Scene {
            config: &self.controller.config,
            look: self.look(),
            themes: &self.styles,
            reading: &self.reading,
            page: self.page,
            // Nothing has set off while the window cannot be seen.
            opened: if self.waiting.is_some() { Instant::now() } else { self.page_opened },
            offered: &Card::ALL,
            screens: &self.screens,
            on: self.on_screen(),
            can_reserve: true,
            #[cfg(target_os = "macos")]
            needs_access: self.controller.config.reserve && !self.trusted,
            #[cfg(windows)]
            needs_access: false,
            startup: self.startup,
            shortcut: panel::Shortcut {
                keys: self.keys.active().map(shortcut::words),
                listening: self.listening,
                problem: self.problem.clone(),
                change: Change::Here { reset: saved != shortcut::usual() },
            },
            fans: None,
        }
    }
}
