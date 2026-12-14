use std::sync::Mutex;
use std::time::{Duration, Instant};

use edgemon_core::history::History;
use edgemon_core::config::Area;
use edgemon_core::config::{Card, Dial};
use edgemon_core::coolercontrol::{self, FanState};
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
use iced::{window, Color, Element, Length, Point, Subscription, Task};
use iced_exwlshell::actions::IcedXdgWindowSettings;
use iced_exwlshell::daemon;
use iced_exwlshell::reexport::{
    Anchor, KeyboardInteractivity, Layer, LayerSize, Margin, NewLayerShellSettings, OutputOption,
    PixelSize,
};
use iced_exwlshell::settings::{ExWlSettings, LayerShellSettings, StartMode};
use iced_exwlshell::to_layer_message;
use iced_wayland_subscriber::shell::{self, ShellEvent, ShellReceiver};

use crate::cards::{Pointer, Style};
use crate::strip::{self, Action, Hold, Menu, Scene, Slide};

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
    Card(Pointer),
    /// A card has been held long enough to pick up.
    Lift,
    /// The pointer moved while a card was held.
    Moved(Point),
    Release,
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
    /// The card being pressed or dragged.
    hold: Option<Hold>,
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
            history: History::default(),
            graph_frame: crate::graph::CALM,
            menu: Menu::Closed,
            hold: None,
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
            menu_opened: Instant::now(),
            repaint: false,
        };
        app.send_fan_rule();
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
        self.hold = None;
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
        match message {
            Message::Slide => return self.step_slide(),
            Message::Tick => {
                self.refresh();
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
                    Effect::Hide => self.leave(),
                    Effect::Pick(second) => self.pick(second),
                    Effect::Rebuild => {
                        let close = self.close();
                        Task::batch([close, self.open(false)])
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
        // Only while the strip is on the move.
        if self.slide.is_some() {
            all.push(iced::time::every(Duration::from_millis(8)).map(|_| Message::Slide));
        }
        // Only while the menu is arriving, so an idle strip costs nothing.
        if self.window.is_some() && strip::menu_moving(&self.scene()) {
            all.push(iced::time::every(Duration::from_millis(16)).map(|_| Message::Frame));
        } else if self.window.is_some() && strip::graph_moving(&self.scene()) {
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
            fans: self.fan_state.ready.then(|| self.boost_label()),
            offered: &Card::ALL,
            can_reserve: true,
            needs_access: false,
            held: self.hold.map(|hold| hold.held()),
        }
    }
}
