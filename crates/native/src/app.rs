use std::sync::Mutex;
use std::time::{Duration, Instant};

use edgemon_core::config::{Card, Config, Dial};
use edgemon_core::coolercontrol::{self, FanState};
use edgemon_core::media::{self, Control, Playing};
use edgemon_core::mpris;
use edgemon_core::sensors::{self, Reading, Sensors};
use edgemon_core::{Command, Controller, Edge, Effect};
use futures::channel::mpsc::{unbounded, UnboundedReceiver};
use futures::{Stream, StreamExt};
use iced::widget::{container, image, responsive, Column, Row};
use iced::{window, Alignment, Color, Element, Length, Size, Subscription, Task};
use iced_exwlshell::actions::IcedXdgWindowSettings;
use iced_exwlshell::daemon;
use iced_exwlshell::reexport::{
    Anchor, KeyboardInteractivity, Layer, LayerSize, NewLayerShellSettings, OutputOption, PixelSize,
};
use iced_exwlshell::settings::{ExWlSettings, LayerShellSettings, StartMode};
use iced_exwlshell::to_layer_message;
use iced_wayland_subscriber::shell::{self, ShellEvent, ShellReceiver};

use crate::cards::{self, Style, GAP};
use crate::controls::{self, FanButtons, Item};

const VARIANT: &str = "native";
const APP_ID: &str = "app.edgemon.Native";
const TRIGGER: &str = "CTRL+ALT+e";

/// What is playing, on its way from the media thread.
static PLAYING: Mutex<Option<UnboundedReceiver<Option<Playing>>>> = Mutex::new(None);

fn playing() -> impl Stream<Item = Message> {
    let receiver = PLAYING.lock().ok().and_then(|mut slot| slot.take());
    futures::stream::iter(receiver).flatten().map(Message::Playing)
}

/// What the fans are doing, on its way from the fan thread.
static FANS: Mutex<Option<UnboundedReceiver<FanState>>> = Mutex::new(None);

fn fans() -> impl Stream<Item = Message> {
    let receiver = FANS.lock().ok().and_then(|mut slot| slot.take());
    futures::stream::iter(receiver).flatten().map(Message::Fans)
}

/// Commands from `--toggle` and the hotkey wait here for the UI to pick them up.
static COMMANDS: Mutex<Option<UnboundedReceiver<Command>>> = Mutex::new(None);

fn commands() -> impl Stream<Item = Message> {
    let receiver = COMMANDS.lock().ok().and_then(|mut slot| slot.take());
    futures::stream::iter(receiver).flatten().map(Message::Command)
}

#[to_layer_message(multi)]
#[derive(Debug, Clone)]
enum Message {
    Tick,
    /// Another step of the menu flying in.
    Frame,
    Menu(Menu),
    Command(Command),
    Playing(Option<Playing>),
    Media(Control),
    Fans(FanState),
    ScreenAdded(String),
    ScreenRemoved(String),
    Closed(window::Id),
}

/// What the strip is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Menu {
    Closed,
    Main,
    /// Choosing which cards to show, and their order.
    Cards,
    /// What each dial shows.
    Dials,
    /// Theme and size.
    Look,
    /// Where the strip sits.
    Window,
}

struct App {
    controller: Controller,
    sensors: Box<dyn Sensors>,
    reading: Reading,
    menu: Menu,
    window: Option<window::Id>,
    screens: Vec<String>,
    shell: ShellReceiver,
    styles: Vec<Style>,
    /// `None` with `--mock`, which has no real player behind it.
    player: Option<mpris::Remote>,
    playing: Option<Playing>,
    /// The playing picture, ready to draw.
    art: Option<(u64, image::Handle)>,
    /// `None` until the user has given EdgeMon a CoolerControl token.
    fans: Option<coolercontrol::Remote>,
    fan_state: FanState,
    menu_opened: Instant,
    /// Flips on every change, to have the whole strip painted again.
    repaint: bool,
}

pub fn run() -> Result<(), iced_exwlshell::Error> {
    let Some(launch) = edgemon_core::start(VARIANT) else {
        return Ok(());
    };
    let (sender, receiver) = unbounded();
    if let Ok(mut slot) = COMMANDS.lock() {
        *slot = Some(receiver);
    }
    edgemon_core::serve(VARIANT, APP_ID, TRIGGER, move |command| {
        let _ = sender.unbounded_send(command);
    });

    let (shell_broadcast, shell_events) = shell::channel();
    let mock = launch.mock;
    let player = (!mock).then(|| {
        let (sender, receiver) = unbounded();
        if let Ok(mut slot) = PLAYING.lock() {
            *slot = Some(receiver);
        }
        mpris::spawn(move |playing| {
            let _ = sender.unbounded_send(playing);
        })
    });
    let controller = launch.controller;
    // Made-up readings must never move a real fan.
    let fan_remote = (!mock)
        .then(|| {
            let (sender, receiver) = unbounded();
            if let Ok(mut slot) = FANS.lock() {
                *slot = Some(receiver);
            }
            coolercontrol::spawn(VARIANT, move |state| {
                let _ = sender.unbounded_send(state);
            })
        })
        .flatten();
    daemon(
        move || App::new(controller.clone(), mock, shell_events.clone(), player.clone(), fan_remote.clone()),
        || "edgemon".to_string(),
        App::update,
        App::view,
    )
    .subscription(App::subscription)
    .style(|app: &App, _theme| iced::theme::Style {
        background_color: app.background(),
        text_color: app.look().text,
    })
    .wl_settings(ExWlSettings {
        layer_settings: LayerShellSettings {
            // Open no window by itself; `open` below does it.
            start_mode: StartMode::Background,
            ..Default::default()
        },
        shell_broadcast,
        ..Default::default()
    })
    .run()
}

impl App {
    fn new(
        controller: Controller,
        mock: bool,
        shell: ShellReceiver,
        player: Option<mpris::Remote>,
        fans: Option<coolercontrol::Remote>,
    ) -> (Self, Task<Message>) {
        let mut app = Self {
            controller,
            sensors: sensors::source(mock),
            reading: Reading::default(),
            menu: Menu::Closed,
            window: None,
            screens: Vec::new(),
            shell,
            styles: edgemon_core::theme::all().iter().map(Style::new).collect(),
            player,
            playing: None,
            art: None,
            fans,
            fan_state: FanState::default(),
            menu_opened: Instant::now(),
            repaint: false,
        };
        app.send_fan_rule();
        if mock {
            app.show_playing(Some(media::mock()));
        }
        app.reading = app.read();
        let task = app.open();
        if let Some(player) = &app.player {
            player.refresh();
        }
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

    /// The drawing library repaints only what changed, and at fractional screen
    /// scales (135 % and the like) that leaves seams and flashing edges. A change
    /// of background, too small to see, makes it paint everything.
    fn background(&self) -> Color {
        let mut color = self.look().background;
        if self.repaint {
            color.b += if color.b < 0.5 { 1.0 / 255.0 } else { -1.0 / 255.0 };
        }
        color
    }

    /// Docked: a layer-shell surface. Floating: an ordinary window.
    fn open(&mut self) -> Task<Message> {
        let config = &self.controller.config;
        let thickness = config.thickness;
        let (id, task) = if config.pinned {
            let (anchor, size) = match config.edge {
                Edge::Left => (
                    Anchor::Left | Anchor::Top | Anchor::Bottom,
                    LayerSize::fill_height(thickness),
                ),
                Edge::Right => (
                    Anchor::Right | Anchor::Top | Anchor::Bottom,
                    LayerSize::fill_height(thickness),
                ),
                Edge::Top => (
                    Anchor::Top | Anchor::Left | Anchor::Right,
                    LayerSize::fill_width(thickness),
                ),
                Edge::Bottom => (
                    Anchor::Bottom | Anchor::Left | Anchor::Right,
                    LayerSize::fill_width(thickness),
                ),
            };
            Message::layershell_open(NewLayerShellSettings {
                anchor,
                size,
                layer: Layer::Top,
                // 0 still keeps clear of KDE's own panels; -1 would ignore them.
                exclusive_zone: Some(if config.reserve { thickness as i32 } else { 0 }),
                keyboard_interactivity: KeyboardInteractivity::None,
                output_option: config
                    .monitor
                    .clone()
                    .map_or(OutputOption::Active, OutputOption::OutputName),
                namespace: Some("edgemon".into()),
                ..Default::default()
            })
        } else {
            let (width, height) = float_size(config, &self.reading, self.playing.as_ref());
            Message::base_window_open(IcedXdgWindowSettings {
                size: Some(PixelSize::px(width, height)),
                app_id: Some(APP_ID.into()),
                ..Default::default()
            })
        };
        self.window = Some(id);
        task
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

    fn send_fan_rule(&self) {
        let config = &self.controller.config;
        if let Some(fans) = &self.fans {
            fans.rule(config.fan_auto.then_some((config.fan_on, config.fan_off)));
        }
    }

    /// The hottest (or busiest) of CPU and GPU, for the automatic boost.
    fn report_to_fans(&self) {
        let Some(fans) = self.fans.as_ref().filter(|_| self.controller.config.fan_auto) else {
            return;
        };
        let watch = self.controller.config.fan_watch;
        let value = [Some(&self.reading.cpu), self.reading.gpu.as_ref()]
            .into_iter()
            .flatten()
            .filter_map(|p| match watch {
                Dial::Load => Some(p.load),
                _ => p.temp_c,
            })
            .reduce(f32::max);
        fans.reading(value);
    }

    /// The Boost button's label, with the time left on a timed boost.
    fn boost_label(&self) -> String {
        match (self.fan_state.boosting, self.fan_state.until) {
            (false, _) => "Boost".into(),
            (true, Some(until)) => {
                let left = until.saturating_duration_since(Instant::now()).as_secs();
                format!("{}:{:02}", left / 60, left % 60)
            }
            (true, None) => "Boosting".into(),
        }
    }

    /// Make the picture ready once, not on every redraw.
    fn show_playing(&mut self, playing: Option<Playing>) {
        let art = playing.as_ref().and_then(|p| p.art.as_ref());
        if art.map(|a| a.id) != self.art.as_ref().map(|(id, _)| *id) {
            self.art = art.map(|a| {
                let pixels = a.pixels.to_vec();
                (a.id, image::Handle::from_rgba(a.width, a.height, pixels))
            });
        }
        self.playing = playing;
    }

    fn close(&mut self) -> Task<Message> {
        match self.window.take() {
            Some(id) => window::close(id),
            None => Task::none(),
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        self.repaint = !self.repaint;
        match message {
            Message::Tick => {
                self.reading = self.read();
                self.report_to_fans();
            }
            Message::Fans(state) => self.fan_state = state,
            Message::Menu(page) => {
                self.menu = page;
                self.menu_opened = Instant::now();
            }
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
            Message::Command(Command::Dial(card)) => {
                let options = cards::dial_options(card, &self.reading);
                if let (Some(now), false) = (self.controller.config.dial(card), options.is_empty())
                {
                    let next = options.iter().position(|d| *d == now).map_or(0, |at| at + 1);
                    self.controller.set_dial(card, options[next % options.len()]);
                }
            }
            Message::Command(Command::Boost) => {
                if let Some(fans) = &self.fans {
                    let minutes = self.controller.config.boost_minutes.clamp(1, 120);
                    fans.toggle(Duration::from_secs(minutes * 60));
                }
            }
            Message::Command(command) => {
                if command == Command::Quit {
                    // Leave the fans as they were found.
                    if let Some(fans) = &self.fans {
                        fans.stop();
                    }
                }
                let effect = self.controller.apply(command, &self.screens);
                if command == Command::FanAuto {
                    self.send_fan_rule();
                }
                return match effect {
                    Effect::Nothing => Task::none(),
                    Effect::Show => {
                        // Read now, so the cards do not show old numbers.
                        self.reading = self.read();
                        let task = self.open();
                        if let Some(player) = &self.player {
                            player.refresh();
                        }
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
            Message::ScreenAdded(name) => {
                if !self.screens.contains(&name) {
                    println!("edgemon: monitor {name}");
                    self.screens.push(name);
                }
            }
            Message::ScreenRemoved(name) => self.screens.retain(|screen| *screen != name),
            // Closed by the user or the desktop, not by us: treat it as hidden.
            Message::Closed(id) if self.window == Some(id) => {
                self.window = None;
                self.controller.visible = false;
            }
            _ => {}
        }
        Task::none()
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut all = vec![
            Subscription::run(commands),
            Subscription::run(playing),
            Subscription::run(fans),
            window::close_events().map(Message::Closed),
            self.shell.listen().filter_map(|event| match event {
                ShellEvent::OutputAdded(output) => output.info.name.map(Message::ScreenAdded),
                ShellEvent::OutputRemoved(output) => output.info.name.map(Message::ScreenRemoved),
                _ => None,
            }),
        ];
        // Only while the menu is arriving, so an idle strip costs nothing.
        if self.window.is_some() && self.menu_moving() {
            all.push(iced::time::every(Duration::from_millis(16)).map(|_| Message::Frame));
        }
        // Hidden means no timer, so no readings and no redraws.
        if self.window.is_some() {
            all.push(iced::time::every(Duration::from_secs(1)).map(|_| Message::Tick));
        } else if self.fans.is_some() && self.controller.config.fan_auto {
            // The automatic boost still needs temperatures, only less often.
            all.push(iced::time::every(Duration::from_secs(5)).map(|_| Message::Tick));
        }
        Subscription::batch(all)
    }

    fn view(&self, _window: window::Id) -> Element<'_, Message> {
        // `responsive` tells us how long the strip really is.
        container(responsive(move |size| self.strip(size)))
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(4)
            .into()
    }

    /// The cards (or the menu), with the fan and menu buttons pinned at the end.
    fn strip(&self, size: Size) -> Element<'_, Message> {
        let config = &self.controller.config;
        let vertical = config.edge.is_vertical();
        let cross = config.thickness.saturating_sub(8) as f32;
        let look = self.look();

        let fans = self.fan_state.ready.then(|| FanButtons {
            label: self.boost_label(),
            auto: config.fan_auto,
            boost: Message::Command(Command::Boost),
            toggle_auto: Message::Command(Command::FanAuto),
        });
        let along = if vertical { size.height } else { size.width };
        let room = along - controls::bar_length(fans.is_some(), vertical) - GAP;
        let open = self.menu != Menu::Closed;
        let toggle = Message::Menu(if open { Menu::Closed } else { Menu::Main });
        let bar = controls::bar(look, fans, open, toggle, cross, vertical);

        let body: Element<'_, Message> = if open {
            let items = self.menu_items(vertical);
            let elapsed = self.menu_opened.elapsed().as_secs_f32() * 1000.0;
            // Buttons come in from the screen edge the strip is on.
            let from = if matches!(config.edge, Edge::Left | Edge::Top) { -1.0 } else { 1.0 };
            controls::menu(look, items, elapsed, (cross, room), vertical, from)
        } else {
            let panels = cards::panels(&self.reading, config, self.playing.as_ref());
            let grid = cards::grid(panels, cross, room, vertical);
            let art = self.art.as_ref().map(|(_, handle)| handle);
            let dial = |card| Message::Command(Command::Dial(card));
            cards::view(grid, look, art, vertical, Message::Media, dial)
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

    /// The buttons on the page that is open. Each sub-page starts with Back.
    fn menu_items(&self, vertical: bool) -> Vec<Item<Message>> {
        let config = &self.controller.config;
        let command = Message::Command;
        let page = |label: &str, menu| (label.to_string(), Message::Menu(menu));
        let button = |label: &str, c: Command| (label.to_string(), command(c));
        let back = page("Back", Menu::Main);
        let buttons = match self.menu {
            Menu::Closed => Vec::new(),
            Menu::Cards => return self.card_menu(vertical),
            Menu::Main => vec![
                page("Cards", Menu::Cards),
                page("Dials", Menu::Dials),
                page("Look", Menu::Look),
                page("Window", Menu::Window),
                button("Quit", Command::Quit),
            ],
            Menu::Dials => {
                let details = if config.details { "Details: on" } else { "Details: off" };
                let mut buttons = vec![back, button(details, Command::Details)];
                // One button for each dial card on show that has a choice.
                for card in &config.cards {
                    let options = cards::dial_options(*card, &self.reading);
                    if let Some(dial) = config.dial(*card).filter(|_| options.len() > 1) {
                        let shown = if options.contains(&dial) { dial } else { options[0] };
                        buttons.push((dial_label(*card, shown), command(Command::Dial(*card))));
                    }
                }
                buttons
            }
            Menu::Look => vec![
                back,
                button(&self.look().name, Command::NextTheme),
                button("Next size", Command::NextSize),
            ],
            Menu::Window => vec![
                back,
                button("Move edge", Command::NextEdge),
                button(if config.pinned { "Docked" } else { "Floating" }, Command::TogglePin),
                button(
                    if config.reserve { "Windows: beside" } else { "Windows: under" },
                    Command::ToggleReserve,
                ),
                button("Next screen", Command::NextScreen),
                button("Hide", Command::Hide),
            ],
        };
        buttons
            .into_iter()
            .map(|(label, message)| Item { label, on: true, message, extra: None })
            .collect()
    }

    /// Shown cards first, in their order, then the hidden ones. Each has a
    /// button to show or hide it, and an arrow to move it earlier.
    fn card_menu(&self, vertical: bool) -> Vec<Item<Message>> {
        let shown = &self.controller.config.cards;
        let hidden = Card::ALL.iter().filter(|card| !shown.contains(card));
        let mut items = vec![Item {
            label: "Back".into(),
            on: true,
            message: Message::Menu(Menu::Main),
            extra: None,
        }];
        for card in shown.iter().chain(hidden).copied() {
            if !cards::available(card, &self.reading) {
                continue;
            }
            let arrow = if vertical { "↑" } else { "←" };
            items.push(Item {
                label: card_label(card).into(),
                on: shown.contains(&card),
                message: Message::Command(Command::ToggleCard(card)),
                extra: Some((arrow, Message::Command(Command::CardUp(card)))),
            });
        }
        items
    }

    /// True while menu buttons are still flying in.
    fn menu_moving(&self) -> bool {
        if self.menu == Menu::Closed {
            return false;
        }
        let items = self.menu_items(self.controller.config.edge.is_vertical()).len();
        self.menu_opened.elapsed().as_secs_f32() * 1000.0 < controls::arrival(items) + 50.0
    }
}

/// The size of the floating window: long enough for the cards and the buttons.
fn float_size(config: &Config, reading: &Reading, playing: Option<&Playing>) -> (u32, u32) {
    let vertical = config.edge.is_vertical();
    let cross = config.thickness.saturating_sub(8) as f32;
    let panels = cards::panels(reading, config, playing);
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
