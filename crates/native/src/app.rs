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
use edgemon_core::screen;
use edgemon_core::sensors::{self, Reading, Sensors};
use edgemon_core::theme::Rgb;
use edgemon_core::{Command, Controller, Edge, Effect, Page};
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

use crate::art;
use crate::cards::{self, Style};
use crate::panel::{self, Change};
use crate::strip::{self, Action, Key, Open, Scene, Slide};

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
    /// Another frame of the menu flying in.
    Fly,
    ToggleMenu,
    Page(Page),
    Measured(f32),
    Dial(Card, Dial),
    Startup(bool),
    Shortcut(Key),
    FanMode(String),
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
    /// A monitor, and where it is on the desktop, when that is known.
    Screen(screen::Screen, Option<Area>),
    /// The monitor a window is on.
    OnScreen(window::Id, String),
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
            Action::FanMode(uid) => Self::FanMode(uid),
            // Only offered on Windows.
            Action::Report | Action::Redraw => Self::Redraw,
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
    /// The open page's surface, the page, when its blocks set off and how tall
    /// it has said it is.
    panel: Option<window::Id>,
    page: Page,
    page_opened: Instant,
    height: u32,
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
    /// What is known about each, and what the open window was made for.
    monitors: Vec<screen::Screen>,
    on: screen::Placement,
    /// The monitor the open window was last reported on.
    under: Option<String>,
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
            menu: None,
            panel: None,
            page: Page::default(),
            page_opened: Instant::now(),
            height: panel::HEIGHT,
            startup: autostart::enabled(APP_ID),
            window: None,
            slide: None,
            tucked: 0.0,
            areas: Vec::new(),
            output: None,
            screens: Vec::new(),
            monitors: Vec::new(),
            on: screen::Placement::default(),
            under: None,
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

    /// Which monitor the strip should be on, and whether it has all of it.
    fn placement(&self) -> screen::Placement {
        let config = &self.controller.config;
        let (wanted, here) = (config.monitor.as_deref(), self.output.as_deref());
        screen::place(&self.monitors, wanted, here, &config.fill)
    }

    /// The monitor the strip is on, as far as anyone has said.
    fn screen_name(&self) -> Option<String> {
        self.on.screen.clone().or_else(|| self.output.clone())
    }

    /// Monitors have come or gone: move the strip if it belongs elsewhere now.
    fn settle(&mut self) -> Task<Message> {
        let next = self.placement();
        // Where it is left to the desktop, a name alone changes nothing.
        let picked = self.controller.config.monitor.is_some();
        let same = next == self.on || (!next.fill && !self.on.fill && !picked);
        if self.window.is_none() || same || !self.controller.visible {
            return Task::none();
        }
        // A screen it fills is one to come back to.
        if let Some(screen) = next.screen.as_ref().filter(|_| next.fill && !picked) {
            self.controller.remember_screen(screen);
        }
        self.rebuild()
    }

    /// Close the strip and open it again, with the menu if it was open.
    fn rebuild(&mut self) -> Task<Message> {
        let reopen = self.panel.is_some();
        let panel = self.close_panel();
        let close = self.close();
        let open = self.open(false);
        let menu = if reopen { self.open_panel() } else { Task::none() };
        Task::batch([panel, close, open, menu])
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
        if self.on.fill || !self.controller.config.pinned || self.onto_another() {
            return self.close();
        }
        self.start_slide(1.0, Duration::ZERO);
        Task::done(Message::ExclusiveZoneChange { id, zone_size: 0 })
    }

    /// Docked: a layer-shell surface. Floating: an ordinary window. A docked
    /// one comes `sliding` on from its edge when it can.
    fn open(&mut self, sliding: bool) -> Task<Message> {
        self.on = self.placement();
        self.under = None;
        let fill = self.on.fill;
        let sliding =
            sliding && !fill && self.controller.config.pinned && !self.onto_another();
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
        // With nothing picked or found, or with what was picked unplugged,
        // the monitor in use.
        let there = |name: &String| {
            self.monitors.is_empty() || self.monitors.iter().any(|screen| screen.name == *name)
        };
        let on = self.on.screen.clone().or_else(|| config.monitor.clone()).filter(there);
        let output = on.map_or(OutputOption::Active, OutputOption::OutputName);
        let (id, task) = if fill {
            Message::layershell_open(NewLayerShellSettings {
                anchor: Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right,
                size: LayerSize::FILL,
                layer: Layer::Top,
                // -1 covers the desktop's own panels too.
                exclusive_zone: Some(-1),
                keyboard_interactivity: KeyboardInteractivity::None,
                output_option: output,
                namespace: Some("edgemon".into()),
                ..Default::default()
            })
        } else if config.pinned {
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
                output_option: output,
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

    /// The page's height, kept to what the monitor leaves room for, and where a
    /// docked one goes: level with its button on the strip.
    fn panel_place(&self) -> (u32, Anchor, Margin) {
        let config = &self.controller.config;
        let thickness = config.thickness;
        let vertical = config.edge.is_vertical();
        let own = config.monitor.as_ref().or(self.output.as_ref());
        let area = self.areas.iter().find(|(name, _)| own.is_none_or(|own| own == name));
        // Room is left for the desktop's own panel, which is not known here.
        let taken = if vertical { 60 } else { thickness + 60 };
        let height = area
            .map_or(self.height, |(_, area)| (area[3] as u32).saturating_sub(taken))
            .min(self.height)
            .max(80);

        // With room reserved the desktop already puts it beyond the strip.
        let aside = 8 + if config.reserve { 0 } else { thickness as i32 };
        let fans = strip::FanLabels::bar(self.fan_labels().as_ref());
        let mut end = strip::button_end(self.page, fans, vertical) as i32;
        if let Some((_, area)) = area {
            // A tall page near the end would run off the screen.
            let most = if vertical {
                area[3] as i32 - height as i32 - 60
            } else {
                area[2] as i32 - panel::WIDTH as i32
            };
            end = end.min(most.max(0));
        }
        let mut margin = Margin::default();
        let anchor = match config.edge {
            Edge::Left => {
                margin.left = aside;
                margin.bottom = end;
                Anchor::Left | Anchor::Bottom
            }
            Edge::Right => {
                margin.right = aside;
                margin.bottom = end;
                Anchor::Right | Anchor::Bottom
            }
            Edge::Top => {
                margin.top = aside;
                margin.right = end;
                Anchor::Top | Anchor::Right
            }
            Edge::Bottom => {
                margin.bottom = aside;
                margin.right = end;
                Anchor::Bottom | Anchor::Right
            }
        };
        (height, anchor, margin)
    }

    /// Open the menu's current page in its own surface beside the strip.
    fn open_panel(&mut self) -> Task<Message> {
        if self.window.is_none() || self.panel.is_some() {
            return Task::none();
        }
        self.page_opened = Instant::now();
        // A filled screen has no room beside it: the page goes over the cards.
        if self.on.fill {
            self.panel = self.window;
            return Task::none();
        }
        let (height, anchor, margin) = self.panel_place();
        let config = &self.controller.config;
        let (id, task) = if config.pinned {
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
            // puts this one where it likes, and it keeps its full height.
            Message::base_window_open(IcedXdgWindowSettings {
                size: Some(PixelSize::px(panel::WIDTH, panel::HEIGHT)),
                app_id: Some(APP_ID.into()),
                ..Default::default()
            })
        };
        self.panel = Some(id);
        task
    }

    /// Fit a docked page to its contents and line it up with its button.
    fn fit_panel(&self) -> Task<Message> {
        let beside = self.panel.filter(|id| Some(*id) != self.window);
        let Some(id) = beside.filter(|_| self.controller.config.pinned) else {
            return Task::none();
        };
        let (height, anchor, margin) = self.panel_place();
        let size = LayerSize::px(panel::WIDTH, height);
        Task::batch([
            Task::done(Message::LayoutChange { id, anchor, size }),
            Task::done(Message::MarginChange { id, margin }),
        ])
    }

    fn close_panel(&mut self) -> Task<Message> {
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
        self.page = page;
        if self.panel.is_none() {
            self.height = panel::HEIGHT;
            return self.open_panel();
        }
        // The surface is there: the new page flies in and says its own height.
        self.page_opened = Instant::now();
        self.fit_panel()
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

    /// What the fan buttons say, once CoolerControl has answered.
    fn fan_labels(&self) -> Option<strip::FanLabels> {
        let fans = &self.fan_state;
        fans.ready.then(|| strip::FanLabels {
            mode: fans.mode_name().to_string(),
            boost: fans.can_boost.then(|| self.boost_label()),
        })
    }

    /// Keep the fan Modes up to date only while they can be seen.
    fn watch_fans(&self, showing: bool) {
        if let Some(fans) = &self.fans {
            fans.watch(showing);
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
            Message::ToggleMenu => {
                // Modes may have been added since they were last read.
                if self.menu.is_none() {
                    self.watch_fans(true);
                }
                return self.toggle_menu();
            }
            Message::Page(page) => return self.show_page(page),
            Message::Measured(height) => {
                let height = panel::fitted(height);
                if height != self.height {
                    self.height = height;
                    return self.fit_panel();
                }
            }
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
            Message::FanMode(uid) => {
                if let Some(fans) = &self.fans {
                    fans.pick(uid);
                }
            }
            Message::Command(Command::NextFanMode) => {
                if let Some(fans) = &self.fans {
                    fans.pick_next();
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
                let effect = match command {
                    Command::Fill(choice) => match self.screen_name() {
                        Some(screen) => self.controller.set_fill(&screen, choice),
                        None => Effect::Nothing,
                    },
                    _ => {
                        // "The next screen" counts from the one it is on.
                        let unpicked = self.controller.config.monitor.is_none();
                        if let Some(on) = self.screen_name() {
                            if command == Command::NextScreen && unpicked {
                                self.controller.remember_screen(&on);
                            }
                        }
                        self.controller.apply(command, &self.screens)
                    }
                };
                if command == Command::FanAuto {
                    self.send_fan_rule();
                }
                return match effect {
                    Effect::Nothing => Task::none(),
                    Effect::Show => {
                        self.watch_fans(true);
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
                        self.watch_fans(false);
                        let panel = self.close_menu();
                        Task::batch([panel, self.leave()])
                    }
                    Effect::Pick(second) => self.pick(second),
                    // The menu moves to the strip's new side with it.
                    Effect::Rebuild => self.rebuild(),
                    Effect::Quit => std::process::exit(0),
                };
            }
            Message::Screen(monitor, area) => {
                let name = monitor.name.clone();
                self.monitors.retain(|other| other.name != name);
                self.monitors.push(monitor);
                self.areas.retain(|(other, _)| *other != name);
                if let Some(area) = area {
                    self.areas.push((name.clone(), area));
                }
                if !self.screens.contains(&name) {
                    println!("edgemon: monitor {name}");
                    self.screens.push(name);
                }
                return self.settle();
            }
            Message::ScreenRemoved(name) => {
                self.screens.retain(|screen| *screen != name);
                self.monitors.retain(|screen| screen.name != name);
                self.areas.retain(|(other, _)| *other != name);
                return self.settle();
            }
            Message::OnScreen(id, name) if self.window == Some(id) => {
                self.output = Some(name.clone());
                let before = self.under.replace(name.clone());
                let floating = !self.controller.config.pinned && !self.on.fill;
                match before {
                    // A window with a title bar, dragged to another monitor.
                    // The first report only says where it was opened.
                    Some(before) if floating && before != name => {
                        let fills = self.monitors.iter().any(|screen| {
                            screen.name == name && screen.fills(&self.controller.config.fill)
                        });
                        let effect = self.controller.moved_to(&name, fills);
                        self.on.screen = Some(name);
                        if effect == Effect::Rebuild {
                            return self.rebuild();
                        }
                    }
                    _ => return self.settle(),
                }
            }
            // Closed by the user or the desktop, not by us: treat it as hidden.
            Message::Closed(id) if self.window == Some(id) => {
                self.window = None;
                self.controller.visible = false;
                self.watch_fans(false);
                return self.close_menu();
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
                    let info = &output.info;
                    let mode = info.modes.iter().find(|mode| mode.current);
                    let size = |(w, h): (i32, i32)| (w.max(0) as u32, h.max(0) as u32);
                    let millimetres = Some(size(info.physical_size)).filter(|s| s.0 > 0 && s.1 > 0);
                    let pixels = mode.map(|mode| mode.dimensions).or(info.logical_size);
                    info.name.clone().map(|name| {
                        let monitor = screen::Screen {
                            name,
                            pixels: pixels.map_or((0, 0), size),
                            millimetres,
                            primary: false,
                        };
                        Message::Screen(monitor, area)
                    })
                }
                ShellEvent::WindowOutputChanged { window, output } => output
                    .and_then(|output| output.info.name.clone())
                    .map(|name| Message::OnScreen(window, name)),
                ShellEvent::OutputRemoved(output) => output.info.name.map(Message::ScreenRemoved),
                _ => None,
            }),
        ];
        // Frames for the menu only while something in it is still arriving.
        let page_moving = self.panel.is_some() && panel::moving(self.page_opened);
        if self.window.is_some() && (strip::menu_moving(&self.scene()) || page_moving) {
            all.push(iced::time::every(Duration::from_millis(16)).map(|_| Message::Fly));
        }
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
        if self.on.fill && self.panel == Some(window) {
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
            fans: self.fan_labels(),
            offered: &Card::ALL,
            filled: self.on.fill,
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
            opened: self.page_opened,
            offered: &Card::ALL,
            screens: &self.screens,
            on: self.screen_name().map(|name| {
                let slim =
                    self.monitors.iter().any(|screen| screen.name == name && screen.is_slim());
                let choice = self.controller.config.fill.get(&name).copied();
                panel::OnScreen { name, filled: self.on.fill, choice, slim }
            }),
            can_reserve: true,
            needs_access: false,
            startup: self.startup,
            shortcut: panel::Shortcut {
                keys: key.keys,
                listening: false,
                problem: None,
                change: if key.changeable { Change::Desktop } else { Change::Elsewhere },
            },
            fans: self.fan_state.ready.then_some(&self.fan_state),
        }
    }
}
