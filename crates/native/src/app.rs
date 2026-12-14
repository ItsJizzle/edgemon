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
use iced::widget::{button, container, image, responsive, text, Column, Row};
use iced::{window, Alignment, Border, Color, Element, Length, Size, Subscription, Task, Theme};
use iced_exwlshell::actions::IcedXdgWindowSettings;
use iced_exwlshell::daemon;
use iced_exwlshell::reexport::{
    Anchor, KeyboardInteractivity, Layer, LayerSize, NewLayerShellSettings, OutputOption, PixelSize,
};
use iced_exwlshell::settings::{ExWlSettings, LayerShellSettings, StartMode};
use iced_exwlshell::to_layer_message;
use iced_wayland_subscriber::shell::{self, ShellEvent, ShellReceiver};

use crate::cards::{self, Style, GAP};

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
        background_color: app.look().background,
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
                Dial::Temp => p.temp_c,
                Dial::Load => Some(p.load),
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
        match message {
            Message::Tick => {
                self.reading = self.read();
                self.report_to_fans();
            }
            Message::Fans(state) => self.fan_state = state,
            Message::Menu(page) => self.menu = page,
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

    fn strip(&self, size: Size) -> Element<'_, Message> {
        let config = &self.controller.config;
        let vertical = config.edge.is_vertical();
        let inside = config.thickness.saturating_sub(8) as f32;

        let items = match self.menu {
            Menu::Closed => self.card_items(size, inside, vertical),
            Menu::Main => self.main_menu(),
            Menu::Cards => self.card_menu(inside, vertical),
        };
        let content: Element<'_, Message> = if vertical {
            Column::with_children(items).spacing(GAP).align_x(Alignment::Center).into()
        } else {
            Row::with_children(items).spacing(GAP).align_y(Alignment::Center).into()
        };
        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .into()
    }

    /// The cards, shrunk if need be so that none is cut off.
    fn card_items(&self, size: Size, inside: f32, vertical: bool) -> Vec<Element<'_, Message>> {
        let panels =
            cards::panels(&self.reading, &self.controller.config, self.playing.as_ref());
        let lengths: Vec<f32> = panels
            .iter()
            .map(|panel| panel.size(inside, vertical))
            .map(|(width, height)| if vertical { height } else { width })
            .collect();
        let (available, button) =
            if vertical { (size.height, BUTTON_HEIGHT) } else { (size.width, BUTTON_WIDTH) };
        let ready = self.fan_state.ready;
        let buttons = if ready { 2.0 * button + GAP } else { button };
        let scale = cards::fit(&lengths, available, buttons);

        let mut items: Vec<Element<'_, Message>> = Vec::new();
        let art = self.art.as_ref().map(|(_, handle)| handle);
        for panel in panels {
            let card =
                cards::view(panel, scale, self.look(), art, inside, vertical, Message::Media);
            items.push(card);
        }
        if ready {
            let press = Message::Command(Command::Boost);
            items.push(menu_button(self.look(), self.boost_label(), press));
        }
        items.push(menu_button(self.look(), "Menu", Message::Menu(Menu::Main)));
        items
    }

    fn main_menu(&self) -> Vec<Element<'_, Message>> {
        let look = self.look();
        let config = &self.controller.config;
        let command = Message::Command;
        let mut labels = vec![
            ("Back", Message::Menu(Menu::Closed)),
            ("Cards", Message::Menu(Menu::Cards)),
            (look.name.as_str(), command(Command::NextTheme)),
            ("Edge", command(Command::NextEdge)),
            (if config.pinned { "Pinned" } else { "Float" }, command(Command::TogglePin)),
            (
                if config.reserve { "Space on" } else { "Space off" },
                command(Command::ToggleReserve),
            ),
            ("Size", command(Command::NextSize)),
            ("Screen", command(Command::NextScreen)),
            (dial_label("CPU", config.cpu_dial), command(Command::CpuDial)),
            (dial_label("GPU", config.gpu_dial), command(Command::GpuDial)),
            ("Hide", command(Command::Hide)),
            ("Quit", command(Command::Quit)),
        ];
        if self.fans.is_some() {
            let auto = if config.fan_auto { "Auto fans" } else { "Auto off" };
            labels.insert(labels.len() - 2, (auto, command(Command::FanAuto)));
        }
        labels.into_iter().map(|(label, message)| menu_button(look, label, message)).collect()
    }

    /// Shown cards first, in their order, then the hidden ones. Each has a
    /// button to show or hide it, and shown ones an arrow to move it earlier.
    fn card_menu(&self, inside: f32, vertical: bool) -> Vec<Element<'_, Message>> {
        let look = self.look();
        let shown = &self.controller.config.cards;
        let hidden = Card::ALL.iter().filter(|card| !shown.contains(card));
        let mut items = vec![menu_button(look, "Back", Message::Menu(Menu::Main))];
        for card in shown.iter().chain(hidden).copied() {
            if !cards::available(card, &self.reading) {
                continue;
            }
            let on = shown.contains(&card);
            let toggle = card_button(look, card_label(card), on, Command::ToggleCard(card));
            let earlier = card_button(look, if vertical { "↑" } else { "←" }, on, Command::CardUp(card));
            items.push(if vertical {
                Row::new()
                    .push(container(toggle).width(Length::Fixed(inside - 18.0)))
                    .push(container(earlier).width(Length::Fixed(16.0)))
                    .spacing(2)
                    .into()
            } else {
                Column::new()
                    .push(toggle)
                    .push(earlier)
                    .width(Length::Fixed(50.0))
                    .spacing(2)
                    .into()
            });
        }
        items
    }
}

/// Room to allow for the Menu button under or beside the cards.
const BUTTON_HEIGHT: f32 = 24.0;
const BUTTON_WIDTH: f32 = 62.0;

/// The size of the floating window: long enough for the cards and the menu.
fn float_size(config: &Config, reading: &Reading, playing: Option<&Playing>) -> (u32, u32) {
    let vertical = config.edge.is_vertical();
    let inside = config.thickness.saturating_sub(8) as f32;
    let cards: f32 = cards::panels(reading, config, playing)
        .iter()
        .map(|panel| panel.size(inside, vertical))
        .map(|(width, height)| GAP + if vertical { height } else { width })
        .sum();
    if vertical {
        let length = (cards + BUTTON_HEIGHT + 8.0).clamp(320.0, 1300.0);
        (config.thickness, length as u32)
    } else {
        // Thirteen menu buttons side by side need this much.
        let length = (cards + BUTTON_WIDTH + 8.0).clamp(870.0, 3000.0);
        (length as u32, config.thickness)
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

/// Dimmed when the card is hidden. Its arrow does nothing then.
fn card_button<'a>(
    look: &Style,
    label: &'a str,
    on: bool,
    command: Command,
) -> Element<'a, Message> {
    let style = button_style(look, on);
    button(text(label).size(11).font(look.font).center().width(Length::Fill))
        .width(Length::Fill)
        .padding([4, 1])
        .style(style)
        .on_press(Message::Command(command))
        .into()
}

fn dial_label(name: &str, dial: Dial) -> &'static str {
    match (name, dial) {
        ("CPU", Dial::Temp) => "CPU: temp",
        ("CPU", Dial::Load) => "CPU: load",
        (_, Dial::Temp) => "GPU: temp",
        (_, Dial::Load) => "GPU: load",
    }
}

fn menu_button<'a>(
    look: &Style,
    label: impl text::IntoFragment<'a>,
    message: Message,
) -> Element<'a, Message> {
    button(text(label).size(11).font(look.font).center().width(Length::Fill))
        .width(Length::Fixed(62.0))
        .padding([4, 2])
        .style(button_style(look, true))
        .on_press(message)
        .into()
}

fn button_style(look: &Style, on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    let (rest, hover) = (look.button, look.button_hover);
    let text_color = if on { look.text } else { Color { a: 0.45, ..look.dim } };
    let border = if on { look.arc_from } else { look.border };
    let radius = look.corner.min(6.0);
    move |_theme, status| {
        let lit = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(if lit { hover.into() } else { rest.into() }),
            text_color,
            border: Border { color: border, width: 1.0, radius: radius.into() },
            ..Default::default()
        }
    }
}
