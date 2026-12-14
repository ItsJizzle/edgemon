//! The macOS window around the strip. Everything but the music card so far.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use edgemon_core::config::Card;
use edgemon_core::sensors::{self, Reading, Sensors};
use edgemon_core::{Command, Controller, Effect};
use futures::channel::mpsc::{unbounded, UnboundedReceiver};
use futures::{Stream, StreamExt};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use iced::widget::{container, responsive};
use iced::{window, Element, Length, Size, Subscription, Task};

use crate::appkit::{self, Place};
use crate::cards::Style;
use crate::strip::{self, Action, Menu, Scene};

const VARIANT: &str = "native";
const APP_ID: &str = "app.edgemon.Native";
/// Cards the Mac build can fill so far; music comes next. A card with no sensor
/// behind it (VRAM, or fans on a Mac without them) leaves itself out.
const OFFERED: [Card; 10] = [
    Card::Clock,
    Card::Cpu,
    Card::Gpu,
    Card::Ram,
    Card::Vram,
    Card::Disk,
    Card::Network,
    Card::Fans,
    Card::Uptime,
    Card::Processes,
];

/// Commands from `--toggle` and the hotkey wait here for the UI to pick them up.
static COMMANDS: Mutex<Option<UnboundedReceiver<Command>>> = Mutex::new(None);

fn commands() -> impl Stream<Item = Message> {
    let receiver = COMMANDS.lock().ok().and_then(|mut slot| slot.take());
    futures::stream::iter(receiver).flatten().map(Message::Command)
}

#[derive(Debug, Clone)]
enum Message {
    Tick,
    /// Another step of the menu flying in.
    Frame,
    Menu(Menu),
    Command(Command),
    /// The window is in place; these are the screens there are.
    Placed(Vec<String>),
    Closed(window::Id),
}

impl From<Action> for Message {
    fn from(action: Action) -> Self {
        match action {
            Action::Menu(page) => Self::Menu(page),
            Action::Command(command) => Self::Command(command),
            // There is no music card yet.
            Action::Media(_) => Self::Frame,
        }
    }
}

struct App {
    controller: Controller,
    sensors: Box<dyn Sensors>,
    reading: Reading,
    menu: Menu,
    menu_opened: Instant,
    window: Option<window::Id>,
    screens: Vec<String>,
    styles: Vec<Style>,
}

/// Control + Option + E. The manager has to be kept for the key to stay registered,
/// and has to be made on the main thread.
fn hotkey(send: impl Fn() + Send + Sync + 'static) -> Option<GlobalHotKeyManager> {
    let key = HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyE);
    let manager = GlobalHotKeyManager::new().and_then(|manager| {
        manager.register(key)?;
        Ok(manager)
    });
    match manager {
        Ok(manager) => {
            GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
                if event.id == key.id() && event.state == HotKeyState::Pressed {
                    send();
                }
            }));
            println!("edgemon: hotkey is Control+Option+E");
            Some(manager)
        }
        Err(error) => {
            eprintln!("edgemon: hotkey unavailable: {error}");
            None
        }
    }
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
    let _hotkey = hotkey(move || {
        let _ = pressed.unbounded_send(Command::Toggle);
    });

    let controller = launch.controller;
    let mock = launch.mock;
    iced::daemon(
        move || App::new(controller.clone(), mock),
        App::update,
        App::view,
    )
    .title(|_: &App, _| "EdgeMon".to_string())
    .subscription(App::subscription)
    .style(|app: &App, _theme| iced::theme::Style {
        background_color: app.look().background,
        text_color: app.look().text,
    })
    .run()
}

impl App {
    fn new(controller: Controller, mock: bool) -> (Self, Task<Message>) {
        let mut app = Self {
            controller,
            sensors: sensors::source(mock),
            reading: Reading::default(),
            menu: Menu::Closed,
            menu_opened: Instant::now(),
            window: None,
            screens: Vec::new(),
            styles: edgemon_core::theme::all().iter().map(Style::new).collect(),
        };
        app.reading = app.sensors.read(false);
        let task = app.open();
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
        let processes =
            self.window.is_some() && self.controller.config.cards.contains(&Card::Processes);
        self.sensors.read(processes)
    }

    fn open(&mut self) -> Task<Message> {
        let config = &self.controller.config;
        let floating = strip::float_size(config, &OFFERED, &self.reading, None);
        let place = Place {
            edge: config.edge,
            thickness: config.thickness,
            docked: config.pinned,
            screen: config.monitor.clone(),
            floating,
        };
        // Floating is an ordinary window with a title bar to drag it by.
        let (id, opened) = window::open(window::Settings {
            size: Size::new(floating.0 as f32, floating.1 as f32),
            decorations: !config.pinned,
            resizable: false,
            level: if config.pinned { window::Level::AlwaysOnTop } else { window::Level::Normal },
            ..Default::default()
        });
        self.window = Some(id);
        opened.then(move |id| {
            let place = place.clone();
            window::run(id, move |window| {
                appkit::hide_from_dock();
                appkit::place(window, &place)
            })
            .map(Message::Placed)
        })
    }

    fn close(&mut self) -> Task<Message> {
        match self.window.take() {
            Some(id) => window::close(id),
            None => Task::none(),
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tick => self.reading = self.read(),
            Message::Menu(page) => {
                self.menu = page;
                self.menu_opened = Instant::now();
            }
            Message::Placed(screens) => self.screens = screens,
            Message::Command(Command::Dial(card)) => {
                strip::step_dial(&mut self.controller, card, &self.reading);
            }
            // No fan control here: a MacBook Air has no fans.
            Message::Command(Command::Boost | Command::FanAuto) => {}
            Message::Command(command) => {
                return match self.controller.apply(command, &self.screens) {
                    Effect::Nothing => Task::none(),
                    Effect::Show => {
                        // Read now, so the cards do not show old numbers.
                        let task = self.open();
                        self.reading = self.read();
                        task
                    }
                    Effect::Hide => self.close(),
                    Effect::Rebuild => {
                        let close = self.close();
                        Task::batch([close, self.open()])
                    }
                    Effect::Quit => std::process::exit(0),
                };
            }
            // Closed by the user, not by us: treat it as hidden.
            Message::Closed(id) if self.window == Some(id) => {
                self.window = None;
                self.controller.visible = false;
            }
            Message::Closed(_) | Message::Frame => {}
        }
        Task::none()
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut all = vec![
            Subscription::run(commands),
            window::close_events().map(Message::Closed),
        ];
        // Only while the menu is arriving, so an idle strip costs nothing.
        if self.window.is_some() && strip::menu_moving(&self.scene()) {
            all.push(iced::time::every(Duration::from_millis(16)).map(|_| Message::Frame));
        }
        // Hidden means no timer, so no readings and no redraws.
        if self.window.is_some() {
            all.push(iced::time::every(Duration::from_secs(1)).map(|_| Message::Tick));
        }
        Subscription::batch(all)
    }

    fn view(&self, _window: window::Id) -> Element<'_, Message> {
        // `responsive` tells us how long the strip really is.
        container(responsive(move |size| strip::view(self.scene(), size).map(Message::from)))
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(4)
            .into()
    }

    fn scene(&self) -> Scene<'_> {
        Scene {
            config: &self.controller.config,
            look: self.look(),
            reading: &self.reading,
            playing: None,
            art: None,
            menu: self.menu,
            menu_opened: self.menu_opened,
            fans: None,
            offered: &OFFERED,
            can_reserve: false,
        }
    }
}
