use std::sync::Mutex;
use std::time::Duration;

use edgemon_core::cpu::{self, CpuSource};
use edgemon_core::{Command, Controller, Edge, Effect};
use futures::channel::mpsc::{unbounded, UnboundedReceiver};
use futures::{Stream, StreamExt};
use iced::widget::{button, canvas, column, container, row, text};
use iced::{window, Alignment, Border, Color, Element, Length, Subscription, Task, Theme};
use iced_exwlshell::actions::IcedXdgWindowSettings;
use iced_exwlshell::daemon;
use iced_exwlshell::reexport::{
    Anchor, KeyboardInteractivity, Layer, LayerSize, NewLayerShellSettings, OutputOption, PixelSize,
};
use iced_exwlshell::settings::{ExWlSettings, LayerShellSettings, StartMode};
use iced_exwlshell::to_layer_message;
use iced_wayland_subscriber::shell::{self, ShellEvent, ShellReceiver};

use crate::gauge::{Gauge, TEXT};

const VARIANT: &str = "native";
const APP_ID: &str = "app.edgemon.Native";
const TRIGGER: &str = "CTRL+ALT+e";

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
    Command(Command),
    ScreenAdded(String),
    ScreenRemoved(String),
    Closed(window::Id),
}

struct App {
    controller: Controller,
    cpu: Box<dyn CpuSource>,
    load: f32,
    window: Option<window::Id>,
    screens: Vec<String>,
    shell: ShellReceiver,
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
    let controller = launch.controller;
    daemon(
        move || App::new(controller.clone(), mock, shell_events.clone()),
        || "edgemon".to_string(),
        App::update,
        App::view,
    )
    .subscription(App::subscription)
    .style(|_app, _theme| iced::theme::Style {
        background_color: Color::BLACK,
        text_color: TEXT,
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
    fn new(controller: Controller, mock: bool, shell: ShellReceiver) -> (Self, Task<Message>) {
        let mut app = Self {
            controller,
            cpu: cpu::source(mock),
            load: 0.0,
            window: None,
            screens: Vec::new(),
            shell,
        };
        let task = app.open();
        (app, task)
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
            let (width, height) = config.float_size();
            Message::base_window_open(IcedXdgWindowSettings {
                size: Some(PixelSize::px(width, height)),
                app_id: Some(APP_ID.into()),
                ..Default::default()
            })
        };
        self.window = Some(id);
        task
    }

    fn close(&mut self) -> Task<Message> {
        match self.window.take() {
            Some(id) => window::close(id),
            None => Task::none(),
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tick => self.load = self.cpu.percent(),
            Message::Command(command) => {
                return match self.controller.apply(command, &self.screens) {
                    Effect::Nothing => Task::none(),
                    Effect::Show => self.open(),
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
        }
        Subscription::batch(all)
    }

    fn view(&self, _window: window::Id) -> Element<'_, Message> {
        let config = &self.controller.config;
        let side = config.thickness.saturating_sub(8) as f32;
        let gauge = canvas(Gauge { load: self.load })
            .width(Length::Fixed(side))
            .height(Length::Fixed(side));

        let labels = [
            ("Edge", Command::NextEdge),
            (if config.pinned { "Pinned" } else { "Float" }, Command::TogglePin),
            (if config.reserve { "Space on" } else { "Space off" }, Command::ToggleReserve),
            ("Size", Command::NextSize),
            ("Screen", Command::NextScreen),
            ("Hide", Command::Hide),
            ("Quit", Command::Quit),
        ];
        let buttons = labels.into_iter().map(|(label, command)| {
            button(text(label).size(11).center().width(Length::Fill))
                .width(Length::Fixed(62.0))
                .padding([4, 2])
                .style(button_style)
                .on_press(Message::Command(command))
                .into()
        });

        let content: Element<'_, Message> = if config.edge.is_vertical() {
            column![gauge]
                .extend(buttons)
                .spacing(4)
                .align_x(Alignment::Center)
                .into()
        } else {
            row![gauge]
                .extend(buttons)
                .spacing(4)
                .align_y(Alignment::Center)
                .into()
        };
        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(4)
            .center_x(Length::Fill)
            .into()
    }
}

fn button_style(_theme: &Theme, status: button::Status) -> button::Style {
    let lit = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: Some(if lit {
            Color::from_rgb8(0x3b, 0x1f, 0x5c).into()
        } else {
            Color::from_rgb8(0x17, 0x0d, 0x24).into()
        }),
        text_color: TEXT,
        border: Border {
            color: Color::from_rgb8(0x6b, 0x2f, 0x9e),
            width: 1.0,
            radius: 6.0.into(),
        },
        ..Default::default()
    }
}
