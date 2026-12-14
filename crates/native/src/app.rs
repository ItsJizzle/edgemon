use std::sync::Mutex;
use std::time::{Duration, Instant};

use edgemon_core::autostart;
use edgemon_core::history::History;
use edgemon_core::config::Area;
use edgemon_core::config::{Card, Dial};
use edgemon_core::coolercontrol::{self, FanState};
use edgemon_core::hotkey;
use edgemon_core::media::{self, Control, Playing};
use edgemon_core::mpris;
use edgemon_core::picker;
use edgemon_core::sensors::{self, Reading, Sensors};
use edgemon_core::theme::Rgb;
use edgemon_core::{Command, Controller, Edge, Effect};
use futures::channel::mpsc::{unbounded, UnboundedReceiver};
use futures::channel::oneshot;
use futures::{Stream, StreamExt};
use iced::widget::{container, image, responsive};
use iced::{window, Color, Element, Length, Subscription, Task};
use iced_exwlshell::actions::IcedXdgWindowSettings;
use iced_exwlshell::daemon;
use iced_exwlshell::reexport::{
    Anchor, KeyboardInteractivity, Layer, LayerSize, Margin, NewLayerShellSettings, OutputOption,
    PixelSize,
};
use iced_exwlshell::settings::{ExWlSettings, LayerShellSettings, StartMode};
use iced_exwlshell::to_layer_message;
use iced_wayland_subscriber::shell::{self, ShellEvent, ShellReceiver};

use crate::cards::{self, Style};
use crate::panel::{self, Change, Page};
use crate::strip::{self, Action, Key, Scene, Slide};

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
    /// Another frame of a moving graph.
    Frame,
    /// Only to have everything painted again.
    Redraw,
    TogglePanel,
    Page(Page),
    Dial(Card, Dial),
    Startup(bool),
    Shortcut(Key),
    Command(Command),
    Playing(Option<Playing>),
    Media(Control),
    MoveCard(Card, Card),
    Theme(String),
    /// The colour picker answered; `true` is the second colour.
    Picked(bool, Option<Rgb>),
    Fans(FanState),
    ScreenRemoved(String),
    Closed(window::Id),
    /// Another step of the strip sliding on or off.
    Slide,
    /// A monitor's name and where it is on the desktop, when that is known.
    Screen(String, Option<Area>),
    /// The monitor a window is on.
    OnScreen(window::Id, String),
}

impl From<Action> for Message {
    fn from(action: Action) -> Self {
        match action {
            Action::TogglePanel => Self::TogglePanel,
            Action::Page(page) => Self::Page(page),
            Action::Dial(card, dial) => Self::Dial(card, dial),
            Action::Startup(on) => Self::Startup(on),
            Action::Shortcut(key) => Self::Shortcut(key),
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
    /// The menu's surface, while it is open, and the page it is on.
    panel: Option<window::Id>,
    page: Page,
    /// EdgeMon starts when you log in.
    startup: bool,
    window: Option<window::Id>,
    slide: Option<Slide>,
    /// The share of the strip that is off the screen just now.
    tucked: f32,
    /// Where each monitor is, and which one the strip was last on.
    areas: Vec<(String, Area)>,
    output: Option<String>,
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
            history: History::default(),
            graph_frame: crate::graph::CALM,
            panel: None,
            page: Page::default(),
            startup: autostart::enabled(APP_ID),
            window: None,
            slide: None,
            tucked: 0.0,
            areas: Vec::new(),
            output: None,
            screens: Vec::new(),
            shell,
            styles: Vec::new(),
            player,
            playing: None,
            art: None,
            fans,
            fan_state: FanState::default(),
            repaint: false,
        };
        app.send_fan_rule();
        if !mock {
            autostart::refresh(APP_ID);
        }
        app.styles = strip::styles(&app.controller.config);
        if mock {
            app.show_playing(Some(media::mock()));
        }
        app.refresh();
        let task = app.open(true);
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

    /// Sliding off the strip's side would put it on another monitor. With no
    /// word yet of where the monitors are, assume it would.
    fn onto_another(&self) -> bool {
        let edge = self.controller.config.edge;
        let own = self.controller.config.monitor.as_ref().or(self.output.as_ref());
        self.areas.is_empty()
            || self
                .areas
                .iter()
                .filter(|(name, _)| own.is_none_or(|own| own == name))
                .any(|(name, area)| {
                    self.areas
                        .iter()
                        .any(|(other, there)| other != name && edge.leads_to(*area, *there))
                })
    }

    /// The margin that leaves `share` of a docked strip off its edge.
    fn margin(&self, share: f32) -> Margin {
        let away = -(share * self.controller.config.thickness as f32).round() as i32;
        let mut margin = Margin::default();
        match self.controller.config.edge {
            Edge::Left => margin.left = away,
            Edge::Right => margin.right = away,
            Edge::Top => margin.top = away,
            Edge::Bottom => margin.bottom = away,
        }
        margin
    }

    /// The room a docked strip asks other windows to leave it.
    fn zone(&self) -> i32 {
        let config = &self.controller.config;
        if config.reserve {
            config.thickness as i32
        } else {
            0
        }
    }

    /// Start moving from wherever the strip is now.
    fn start_slide(&mut self, to: f32, delay: Duration) {
        self.slide = Some(Slide { from: self.tucked, to, began: Instant::now() + delay });
    }

    /// Move the strip along. At the end of leaving, the window goes.
    fn step_slide(&mut self) -> Task<Message> {
        let (Some(slide), Some(id)) = (self.slide, self.window) else {
            self.slide = None;
            return Task::none();
        };
        let (share, arrived) = slide.at(Instant::now());
        self.tucked = share;
        let moved = Task::done(Message::MarginChange { id, margin: self.margin(share) });
        if !arrived {
            return moved;
        }
        self.slide = None;
        if slide.leaving() {
            return self.close();
        }
        // Room was not asked for on the way in: windows move once, at the end.
        let zone_size = self.zone();
        Task::batch([moved, Task::done(Message::ExclusiveZoneChange { id, zone_size })])
    }

    /// Slide a docked strip off and then close it; anything else just closes.
    fn leave(&mut self) -> Task<Message> {
        let Some(id) = self.window else {
            return Task::none();
        };
        if !self.controller.config.pinned || self.onto_another() {
            return self.close();
        }
        self.start_slide(1.0, Duration::ZERO);
        Task::done(Message::ExclusiveZoneChange { id, zone_size: 0 })
    }

    /// Docked: a layer-shell surface. Floating: an ordinary window. A docked
    /// one comes `sliding` on from its edge when it can.
    fn open(&mut self, sliding: bool) -> Task<Message> {
        let sliding = sliding && self.controller.config.pinned && !self.onto_another();
        self.tucked = if sliding { 1.0 } else { 0.0 };
        self.slide = None;
        if sliding {
            // A moment for the surface to be made and drawn first.
            self.start_slide(0.0, Duration::from_millis(40));
        }
        let margin = sliding.then(|| self.margin(1.0));
        let zone = if sliding { 0 } else { self.zone() };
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
                exclusive_zone: Some(zone),
                margin,
                keyboard_interactivity: KeyboardInteractivity::None,
                output_option: config
                    .monitor
                    .clone()
                    .map_or(OutputOption::Active, OutputOption::OutputName),
                namespace: Some("edgemon".into()),
                ..Default::default()
            })
        } else {
            let (width, height) =
                strip::float_size(config, &Card::ALL, &self.reading, self.playing.as_ref());
            Message::base_window_open(IcedXdgWindowSettings {
                size: Some(PixelSize::px(width, height)),
                app_id: Some(APP_ID.into()),
                ..Default::default()
            })
        };
        self.window = Some(id);
        task
    }

    /// Open the menu in its own surface beside the strip.
    fn open_panel(&mut self) -> Task<Message> {
        if self.window.is_none() || self.panel.is_some() {
            return Task::none();
        }
        let config = &self.controller.config;
        let thickness = config.thickness;
        // As tall as the monitor leaves room for.
        let own = config.monitor.as_ref().or(self.output.as_ref());
        let screen = self.areas.iter().find(|(name, _)| own.is_none_or(|own| own == name));
        let taken = if config.edge.is_vertical() { 60 } else { thickness + 60 };
        let height = screen
            .map_or(panel::HEIGHT, |(_, area)| (area[3] as u32).saturating_sub(taken))
            .clamp(240, panel::HEIGHT);

        let (id, task) = if config.pinned {
            // With room reserved the desktop already puts it beyond the strip.
            let gap = 8;
            let aside = gap + if config.reserve { 0 } else { thickness as i32 };
            let mut margin = Margin::default();
            // Level with the end of the strip that has the menu button.
            let anchor = match config.edge {
                Edge::Left => {
                    margin.left = aside;
                    Anchor::Left | Anchor::Bottom
                }
                Edge::Right => {
                    margin.right = aside;
                    Anchor::Right | Anchor::Bottom
                }
                Edge::Top => {
                    margin.top = aside;
                    Anchor::Top | Anchor::Right
                }
                Edge::Bottom => {
                    margin.bottom = aside;
                    Anchor::Bottom | Anchor::Right
                }
            };
            Message::layershell_open(NewLayerShellSettings {
                anchor,
                size: LayerSize::px(panel::WIDTH, height),
                layer: Layer::Top,
                exclusive_zone: Some(0),
                margin: Some(margin),
                keyboard_interactivity: KeyboardInteractivity::None,
                output_option: config
                    .monitor
                    .clone()
                    .or_else(|| self.output.clone())
                    .map_or(OutputOption::Active, OutputOption::OutputName),
                namespace: Some("edgemon-menu".into()),
                ..Default::default()
            })
        } else {
            // Wayland does not say where a floating window is, so the desktop
            // puts this one where it likes.
            Message::base_window_open(IcedXdgWindowSettings {
                size: Some(PixelSize::px(panel::WIDTH, height)),
                app_id: Some(APP_ID.into()),
                ..Default::default()
            })
        };
        self.panel = Some(id);
        task
    }

    fn close_panel(&mut self) -> Task<Message> {
        match self.panel.take() {
            Some(id) => window::close(id),
            None => Task::none(),
        }
    }

    fn toggle_panel(&mut self) -> Task<Message> {
        if self.panel.is_some() {
            self.close_panel()
        } else {
            self.open_panel()
        }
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

    fn show_playing(&mut self, playing: Option<Playing>) {
        strip::ready_art(&mut self.art, playing.as_ref());
        self.playing = playing;
    }

    /// Ask the desktop for a colour; the answer comes back as `Message::Picked`.
    fn pick(&self, second: bool) -> Task<Message> {
        let (sender, receiver) = oneshot::channel();
        picker::pick(move |colour| {
            let _ = sender.send(colour);
        });
        Task::perform(receiver, move |colour| Message::Picked(second, colour.ok().flatten()))
    }

    fn close(&mut self) -> Task<Message> {
        self.slide = None;
        match self.window.take() {
            Some(id) => window::close(id),
            None => Task::none(),
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        // Moving the surface draws nothing new.
        if !matches!(message, Message::Slide) {
            self.repaint = !self.repaint;
        }
        self.act(message)
    }

    fn act(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Slide => return self.step_slide(),
            Message::Tick => {
                self.refresh();
                self.report_to_fans();
            }
            Message::Fans(state) => self.fan_state = state,
            Message::TogglePanel => return self.toggle_panel(),
            Message::Page(page) => self.page = page,
            Message::Dial(card, dial) => self.controller.set_dial(card, dial),
            Message::Startup(on) => {
                if let Err(error) = autostart::set(APP_ID, on) {
                    eprintln!("edgemon: start at login not changed: {error}");
                }
                self.startup = autostart::enabled(APP_ID);
            }
            // The desktop owns the key, so it has the window for changing it.
            Message::Shortcut(Key::Change) => hotkey::configure(),
            Message::Shortcut(Key::Cancel | Key::Reset) => {}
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
            Message::Command(Command::Menu) if !self.controller.visible => {
                let shown = self.act(Message::Command(Command::Show));
                return shown.chain(self.open_panel());
            }
            Message::Command(Command::Menu) => return self.toggle_panel(),
            Message::Command(Command::Dial(card)) => {
                strip::step_dial(&mut self.controller, card, &self.reading);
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
                        self.refresh();
                        // A strip still sliding off turns round.
                        let task = if self.window.is_some() {
                            self.start_slide(0.0, Duration::ZERO);
                            Task::none()
                        } else {
                            self.open(true)
                        };
                        if let Some(player) = &self.player {
                            player.refresh();
                        }
                        task
                    }
                    Effect::Hide => {
                        let panel = self.close_panel();
                        Task::batch([panel, self.leave()])
                    }
                    Effect::Pick(second) => self.pick(second),
                    Effect::Rebuild => {
                        let close = self.close();
                        let open = self.open(false);
                        // The menu moves to the strip's new side.
                        let panel = if self.panel.is_some() {
                            let gone = self.close_panel();
                            Task::batch([gone, self.open_panel()])
                        } else {
                            Task::none()
                        };
                        Task::batch([close, open, panel])
                    }
                    Effect::Quit => std::process::exit(0),
                };
            }
            Message::Screen(name, area) => {
                self.areas.retain(|(other, _)| *other != name);
                if let Some(area) = area {
                    self.areas.push((name.clone(), area));
                }
                if !self.screens.contains(&name) {
                    println!("edgemon: monitor {name}");
                    self.screens.push(name);
                }
            }
            Message::ScreenRemoved(name) => {
                self.screens.retain(|screen| *screen != name);
                self.areas.retain(|(other, _)| *other != name);
            }
            Message::OnScreen(id, name) if self.window == Some(id) => self.output = Some(name),
            // Closed by the user or the desktop, not by us: treat it as hidden.
            Message::Closed(id) if self.window == Some(id) => {
                self.window = None;
                self.controller.visible = false;
                return self.close_panel();
            }
            Message::Closed(id) if self.panel == Some(id) => self.panel = None,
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
                ShellEvent::OutputAdded(output) | ShellEvent::OutputUpdated(output) => {
                    let area = output.info.logical_position.zip(output.info.logical_size);
                    let area = area.map(|((x, y), (w, h))| [x, y, w, h].map(|n| n as f32));
                    output.info.name.map(|name| Message::Screen(name, area))
                }
                ShellEvent::WindowOutputChanged { window, output } => output
                    .and_then(|output| output.info.name.clone())
                    .map(|name| Message::OnScreen(window, name)),
                ShellEvent::OutputRemoved(output) => output.info.name.map(Message::ScreenRemoved),
                _ => None,
            }),
        ];
        // Only while the strip is on the move.
        if self.slide.is_some() {
            all.push(iced::time::every(Duration::from_millis(8)).map(|_| Message::Slide));
        }
        if self.window.is_some() && strip::graph_moving(&self.scene()) {
            all.push(iced::time::every(self.graph_frame).map(|_| Message::Frame));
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

    fn view(&self, window: window::Id) -> Element<'_, Message> {
        if self.panel == Some(window) {
            return panel::view(self.panel_scene()).map(Message::from);
        }
        // `responsive` tells us how long the strip really is.
        container(responsive(move |size| strip::view(self.scene(), size).map(Message::from)))
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(cards::MARGIN)
            .into()
    }

    fn scene(&self) -> Scene<'_> {
        Scene {
            config: &self.controller.config,
            look: self.look(),
            reading: &self.reading,
            history: &self.history,
            playing: self.playing.as_ref(),
            art: self.art.as_ref().map(|(_, handle)| handle),
            menu_open: self.panel.is_some(),
            fans: self.fan_state.ready.then(|| self.boost_label()),
            offered: &Card::ALL,
        }
    }

    fn panel_scene(&self) -> panel::Scene<'_> {
        let key = hotkey::status();
        panel::Scene {
            config: &self.controller.config,
            look: self.look(),
            themes: &self.styles,
            reading: &self.reading,
            page: self.page,
            offered: &Card::ALL,
            screens: &self.screens,
            can_reserve: true,
            needs_access: false,
            startup: self.startup,
            shortcut: panel::Shortcut {
                keys: key.keys,
                listening: false,
                problem: None,
                change: if key.changeable { Change::Desktop } else { Change::Elsewhere },
            },
            fans: self.fan_state.ready,
        }
    }
}
