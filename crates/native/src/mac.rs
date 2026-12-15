//! The macOS window around the strip.

use std::cell::Cell;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use edgemon_core::autostart;
use edgemon_core::history::History;
use edgemon_core::config::{Card, Dial};
use edgemon_core::mac_media;
use edgemon_core::media::{self, Control, Playing};
use edgemon_core::sensors::{self, Reading, Sensors};
use edgemon_core::theme::Rgb;
use edgemon_core::{Command, Controller, Effect, Page};
use futures::channel::mpsc::{unbounded, UnboundedReceiver};
use futures::channel::oneshot;
use futures::{Stream, StreamExt};
use iced::widget::{container, image, responsive};
use iced::{keyboard, window, Color, Element, Length, Size, Subscription, Task};

use crate::appkit::{self, Place, Show};
use crate::art;
use crate::cards::{self, Style};
use crate::controls::FanBar;
use crate::panel::{self, Change};
use crate::room::{self, Rect, Room, Space};
use crate::shortcut::{self, Keys, Press};
use crate::strip::{self, Action, Key, Open, Scene};

const VARIANT: &str = "native";
const APP_ID: &str = "app.edgemon.Native";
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
    Command(Command),
    Playing(Option<Playing>),
    Media(Control),
    MoveCard(Card, Card),
    Theme(String),
    /// The colour picker answered; `true` is the second colour.
    Picked(bool, Option<Rgb>),
    /// The window is in place: the screens there are, and the usable part of
    /// the one it is on.
    Placed((Vec<String>, Option<Rect>)),
    /// The new window has had time to draw: slide it on.
    Appear,
    /// The strip has finished sliding off; the number says for which hide.
    Gone(u64),
    Closed(window::Id),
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
    /// The usable part of the strip's screen, for keeping windows out.
    usable: Option<Rect>,
    room: Room,
    /// Whether macOS lets us move other apps' windows.
    trusted: bool,
    styles: Vec<Style>,
    /// `None` with `--mock`, which has no real player behind it.
    player: Option<mac_media::Remote>,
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
        mac_media::spawn(move |playing| {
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
        player: Option<mac_media::Remote>,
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
            usable: None,
            room: Room::new(),
            trusted: room::trusted(),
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
        }
    }

    /// Open the window: `sliding` on from its edge, or simply there.
    fn open(&mut self, sliding: bool) -> Task<Message> {
        let place = self.place();
        let floating = place.floating;
        self.unseen = sliding;
        self.placed = false;
        let config = &self.controller.config;
        // Floating is an ordinary window with a title bar to drag it by.
        let (id, opened) = window::open(window::Settings {
            size: Size::new(floating.0 as f32, floating.1 as f32),
            decorations: !config.pinned,
            resizable: false,
            level: if config.pinned { window::Level::AlwaysOnTop } else { window::Level::Normal },
            // `appkit::place` shows it, once it is where it belongs.
            visible: false,
            ..Default::default()
        });
        self.window = Some(id);
        opened.then(move |id| {
            let place = place.clone();
            window::run(id, move |window| {
                appkit::hide_from_dock();
                appkit::place(window, &place, sliding)
            })
            .map(Message::Placed)
        })
    }

    /// Show the colour loupe; the answer comes back as `Message::Picked`.
    fn pick(&self, second: bool) -> Task<Message> {
        let Some(id) = self.window else {
            return Task::none();
        };
        // `window::run` puts us on the main thread, where AppKit has to be.
        window::run(id, |_| {
            let (sender, receiver) = oneshot::channel();
            appkit::pick_colour(move |colour| {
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
        let (number, place) = (self.slides, self.place());
        window::run(id, move |window| {
            let (sender, receiver) = oneshot::channel();
            let sender = Cell::new(Some(sender));
            appkit::slide(window, &place, coming, move || {
                if let Some(sender) = sender.take() {
                    let _ = sender.send(());
                }
            });
            receiver
        })
        .then(move |receiver| {
            Task::perform(receiver, move |_| {
                if coming {
                    Message::Frame
                } else {
                    Message::Gone(number)
                }
            })
        })
    }

    fn close(&mut self) -> Task<Message> {
        match self.window.take() {
            Some(id) => window::close(id),
            None => Task::none(),
        }
    }

    /// Open the menu's current page in its own window. It stays see-through
    /// until the page has said how tall it is.
    fn open_panel(&mut self) -> Task<Message> {
        if self.window.is_none() || self.panel.is_some() {
            return Task::none();
        }
        let (id, opened) = window::open(window::Settings {
            size: Size::new(panel::WIDTH as f32, panel::HEIGHT as f32),
            decorations: false,
            resizable: false,
            level: window::Level::AlwaysOnTop,
            // `appkit::place_panel` shows it, once it is where it belongs.
            visible: false,
            ..Default::default()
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
        let place = self.place();
        let size = (f64::from(panel::WIDTH), f64::from(self.height));
        let end = f64::from(strip::button_end(self.page, FanBar::None, place.edge.is_vertical()));
        window::run(strip, |window| appkit::frame_of(window)).then(move |strip| {
            let place = place.clone();
            window::run(panel, move |window| {
                appkit::place_panel(window, &place, strip, size, end, show)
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
        self.beside_strip(Show::Arriving).chain(window::gain_focus(id))
    }

    fn close_panel(&mut self) -> Task<Message> {
        self.stop_listening();
        self.waiting = None;
        match self.panel.take() {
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
    fn keep_room(&mut self) {
        let config = &self.controller.config;
        let wanted = config.reserve && config.pinned && self.controller.visible;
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
        self.keep_room();
        task
    }

    fn act(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tick => {
                self.trusted = room::trusted();
                self.refresh();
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
                return self.panel.map_or_else(Task::none, window::gain_focus);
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
            Message::Placed((screens, usable)) => {
                self.screens = screens;
                self.usable = usable;
                self.placed = true;
                // A new edge or size: the open page follows the strip.
                let show = if self.waiting.is_some() { Show::Hidden } else { Show::Staying };
                return self.beside_strip(show);
            }
            Message::Appear if self.unseen => {
                self.unseen = false;
                return self.slide(true);
            }
            Message::Appear => {}
            // Unless it has been asked back since.
            Message::Gone(number) if number == self.slides && !self.controller.visible => {
                return self.close();
            }
            Message::Gone(_) => {}
            Message::Playing(playing) => self.show_playing(playing),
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
            // No fan control here: a MacBook Air has no fans.
            Message::Command(Command::Boost | Command::FanAuto) => {}
            Message::Command(command) => {
                let effect = self.controller.apply(command, &self.screens);
                if command == Command::ToggleReserve {
                    self.trusted = room::trusted();
                    if self.controller.config.reserve && !self.trusted {
                        room::ask();
                    }
                    // Nothing about our own window changes.
                    return Task::none();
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
                        self.usable = None;
                        let close = self.close();
                        Task::batch([close, self.open(false)])
                    }
                    Effect::Quit => {
                        self.room.stop();
                        std::process::exit(0)
                    }
                };
            }
            // Closed by the user, not by us: treat it as hidden.
            Message::Closed(id) if self.window == Some(id) => {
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
        if self.window.is_some() && strip::graph_moving(&self.scene()) {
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
        if self.panel == Some(window) {
            return panel::view(self.panel_scene()).map(Message::from);
        }
        // `responsive` tells us how long the strip really is.
        let strip =
            container(responsive(move |size| strip::view(self.scene(), size).map(Message::from)))
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(cards::MARGIN);
        art::behind(self.look(), strip.into())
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
        }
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
            can_reserve: true,
            needs_access: self.controller.config.reserve && !self.trusted,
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
