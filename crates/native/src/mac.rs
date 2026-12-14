//! The macOS window around the strip.

use std::cell::Cell;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use edgemon_core::history::History;
use edgemon_core::config::Card;
use edgemon_core::mac_media;
use edgemon_core::media::{self, Control, Playing};
use edgemon_core::sensors::{self, Reading, Sensors};
use edgemon_core::theme::Rgb;
use edgemon_core::{Command, Controller, Effect};
use futures::channel::mpsc::{unbounded, UnboundedReceiver};
use futures::channel::oneshot;
use futures::{Stream, StreamExt};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use iced::widget::{container, image, responsive};
use iced::{window, Element, Length, Point, Size, Subscription, Task};

use crate::appkit::{self, Place};
use crate::cards::{Pointer, Style};
use crate::room::{self, Rect, Room, Space};
use crate::strip::{self, Action, Hold, Menu, Scene};

const VARIANT: &str = "native";
const APP_ID: &str = "app.edgemon.Native";
/// What is playing, on its way from the music thread.
static PLAYING: Mutex<Option<UnboundedReceiver<Option<Playing>>>> = Mutex::new(None);

fn playing() -> impl Stream<Item = Message> {
    let receiver = PLAYING.lock().ok().and_then(|mut slot| slot.take());
    futures::stream::iter(receiver).flatten().map(Message::Playing)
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
    /// Another step of the menu flying in.
    Frame,
    Menu(Menu),
    Command(Command),
    Playing(Option<Playing>),
    Media(Control),
    Card(Pointer),
    /// A card has been held long enough to pick up.
    Lift,
    /// The pointer moved while a card was held.
    Moved(Point),
    Release,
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
            Action::Menu(page) => Self::Menu(page),
            Action::Command(command) => Self::Command(command),
            Action::Media(control) => Self::Media(control),
            Action::Card(pointer) => Self::Card(pointer),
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
    menu: Menu,
    menu_opened: Instant,
    /// The card being pressed or dragged.
    hold: Option<Hold>,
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
        move || App::new(controller.clone(), mock, player.clone()),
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
    fn new(
        controller: Controller,
        mock: bool,
        player: Option<mac_media::Remote>,
    ) -> (Self, Task<Message>) {
        let mut app = Self {
            controller,
            sensors: sensors::source(mock),
            reading: Reading::default(),
            history: History::default(),
            graph_frame: crate::graph::CALM,
            menu: Menu::Closed,
            menu_opened: Instant::now(),
            hold: None,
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
        self.hold = None;
        match self.window.take() {
            Some(id) => window::close(id),
            None => Task::none(),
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

    fn update(&mut self, message: Message) -> Task<Message> {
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
            Message::Menu(page) => {
                self.menu = page;
                self.menu_opened = Instant::now();
            }
            Message::Placed((screens, usable)) => {
                self.screens = screens;
                self.usable = usable;
                self.placed = true;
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
            Message::Card(Pointer::Press(card)) => self.hold = Some(Hold::new(card)),
            Message::Card(Pointer::Over(card)) => {
                if let Some((card, onto)) = self.hold.as_mut().and_then(|hold| hold.over(card)) {
                    self.controller.move_card(card, onto);
                }
            }
            Message::Card(Pointer::Out(card)) => {
                if let Some(hold) = &mut self.hold {
                    hold.out(card);
                }
            }
            Message::Lift => {
                if let Some(hold) = &mut self.hold {
                    hold.lift();
                }
            }
            Message::Moved(to) => {
                if let Some(hold) = &mut self.hold {
                    hold.moved(to);
                }
            }
            Message::Release => {
                if let Some(command) = self.hold.take().and_then(|hold| hold.click()) {
                    return Task::done(Message::Command(command));
                }
            }
            Message::Theme(id) => self.controller.set_theme(&id),
            Message::Picked(second, colour) => {
                if let Some(colour) = colour {
                    self.controller.set_picked(second, colour);
                    strip::set_wallpaper(&mut self.styles, &self.controller.config);
                }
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
                    Effect::Hide if self.unseen => self.close(),
                    Effect::Hide => self.slide(false),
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
            }
            Message::Closed(_) | Message::Frame => {}
        }
        Task::none()
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut all = vec![
            Subscription::run(commands),
            Subscription::run(playing),
            window::close_events().map(Message::Closed),
        ];
        // Only while the menu is arriving, so an idle strip costs nothing.
        if self.window.is_some() && strip::menu_moving(&self.scene()) {
            all.push(iced::time::every(Duration::from_millis(16)).map(|_| Message::Frame));
        } else if self.window.is_some() && strip::graph_moving(&self.scene()) {
            all.push(iced::time::every(self.graph_frame).map(|_| Message::Frame));
        }
        // A moment for the new window to draw before it is seen.
        if self.unseen && self.placed {
            all.push(iced::time::every(Duration::from_millis(30)).map(|_| Message::Appear));
        }
        // A release is always listened for: a tap can end before anything else.
        all.push(iced::event::listen_with(|event, _, _| {
            strip::released(&event).then_some(Message::Release)
        }));
        if let Some(hold) = &self.hold {
            all.push(iced::event::listen_with(|event, _, _| {
                strip::pointer(&event).map(Message::Moved)
            }));
            if hold.waiting() {
                all.push(iced::time::every(strip::HOLD).map(|_| Message::Lift));
            }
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
            themes: &self.styles,
            reading: &self.reading,
            history: &self.history,
            playing: self.playing.as_ref(),
            art: self.art.as_ref().map(|(_, handle)| handle),
            menu: self.menu,
            menu_opened: self.menu_opened,
            fans: None,
            offered: &Card::ALL,
            can_reserve: true,
            needs_access: self.controller.config.reserve && !self.trusted,
            held: self.hold.map(|hold| hold.held()),
        }
    }
}
