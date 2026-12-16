//! The menu's pages: the cards, the themes, where the strip sits and everything
//! else. A button on the strip opens each one beside it, as tall as its
//! contents, and its blocks fly in to stack up.

use std::time::Instant;

use edgemon_core::config::{Card, Config, Dial, THICKNESS};
use edgemon_core::fans::FanState;
use edgemon_core::sensors::Reading;
use edgemon_core::theme::WALLPAPER;
use edgemon_core::{Command, Edge, Page};
use iced::widget::{column, container, row, scrollable, sensor, text, toggler, Column, Row, Space};
use iced::{Alignment, Border, Color, Element, Length};

use crate::art;
use crate::cards::{self, Style};
use crate::controls::{self, Flight, Tile};
use crate::strip::{Action, Key};

/// How wide a page is, and how tall at most.
pub const WIDTH: u32 = 320;
pub const HEIGHT: u32 = 600;

/// Space around the contents, and between the scroll bar and them.
const PAD: f32 = 12.0;
const LANE: f32 = 10.0;
/// How wide the contents of a page are.
const INSIDE: f32 = WIDTH as f32 - 2.0 * PAD - LANE;

/// How the show and hide key can be changed from here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Each system offers its own.
#[allow(dead_code)]
pub enum Change {
    /// By pressing the new keys. `reset` offers the usual key again.
    Here { reset: bool },
    /// In a window the desktop opens.
    Desktop,
    /// Only in the desktop's own settings.
    Elsewhere,
}

/// The show and hide key, as the panel shows it.
#[derive(Debug, Clone)]
pub struct Shortcut {
    /// `None` when there is no key.
    pub keys: Option<String>,
    /// Waiting for the new keys to be pressed.
    pub listening: bool,
    /// Why the last try did not work.
    pub problem: Option<String>,
    pub change: Change,
}

/// How the strip sits on its screen.
#[derive(Debug, Clone)]
pub struct OnScreen {
    pub name: String,
    /// It has the whole screen.
    pub filled: bool,
    /// What was chosen for this screen; `None` goes by its shape.
    pub choice: Option<bool>,
    /// Its shape says it is a case screen or the like.
    pub slim: bool,
}

/// Everything needed to draw the panel.
pub struct Scene<'a> {
    pub config: &'a Config,
    pub look: &'a Style,
    /// Every theme there is, for the tiles.
    pub themes: &'a [Style],
    pub reading: &'a Reading,
    pub page: Page,
    /// When the page's blocks set off.
    pub opened: Instant,
    /// The cards this build can fill.
    pub offered: &'a [Card],
    /// Monitor names, as the desktop reports them.
    pub screens: &'a [String],
    /// The screen the strip is on, when that is known, and how it sits there.
    pub on: Option<OnScreen>,
    /// Whether other windows can be kept out from under the strip.
    pub can_reserve: bool,
    /// That is switched on, but the system has not allowed it yet (macOS).
    pub needs_access: bool,
    /// EdgeMon starts when you log in.
    pub startup: bool,
    pub shortcut: Shortcut,
    /// The fans, when fan control is set up.
    pub fans: Option<&'a FanState>,
}

/// How many blocks can be seen at once; those further down do not need to take
/// their turn.
const SEEN: usize = 8;

/// True while a page that set off then is still arriving.
pub fn moving(opened: Instant) -> bool {
    opened.elapsed().as_secs_f32() * 1000.0 < controls::arrival(SEEN) + 50.0
}

/// How tall the page's window has to be for contents of this height.
pub fn fitted(contents: f32) -> u32 {
    ((contents + 2.0 * PAD).ceil() as u32).clamp(80, HEIGHT)
}

pub fn view<'a>(scene: Scene<'a>) -> Element<'a, Action> {
    let look = scene.look;
    let blocks = match scene.page {
        Page::Cards => cards_page(&scene),
        Page::Themes => themes_page(&scene),
        Page::Position => position_page(&scene),
        Page::Settings => settings_page(&scene),
    };
    let flight = Flight {
        elapsed: scene.opened.elapsed().as_secs_f32() * 1000.0,
        distance: WIDTH as f32,
        sideways: true,
        // From the side the strip is on; a top or bottom one's button is at the right.
        from: if scene.config.edge == Edge::Left { -1.0 } else { 1.0 },
    };
    // The lowest block goes first, so they stack upwards.
    let seen = blocks.len().min(SEEN);
    let blocks = blocks
        .into_iter()
        .enumerate()
        .map(|(at, block)| flight.fly(seen.saturating_sub(at + 1), block));
    let page = Column::with_children(blocks.collect::<Vec<_>>()).spacing(10).width(INSIDE);
    // The window is made to fit, so say how tall the contents are.
    let page = sensor(page)
        .on_show(|size| Action::Measured(size.height))
        .on_resize(|size| Action::Measured(size.height));
    // A scrolled area stretches what is in it to its own height; the container
    // lets the contents keep theirs, so that is what gets measured.
    let list = scrollable(container(page))
        .width(Length::Fill)
        .height(Length::Fill)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new().width(4).scroller_width(4).margin(0),
        ))
        // Scrolling moves what is drawn without changing anything else, so say so.
        .on_scroll(|_| Action::Redraw)
        .style(scroll_bar(look));

    // Each page gets its own place among the children, so each starts at the top
    // and is measured afresh.
    let place = Page::ALL.iter().position(|p| *p == scene.page).unwrap_or(0);
    let mut body = Column::new();
    for _ in 0..place {
        body = body.push(Space::new().height(0));
    }

    // The page's window has the corners its system gives windows.
    let radius = if cfg!(target_os = "macos") {
        cards::WINDOW_RADIUS
    } else if cfg!(windows) {
        8.0
    } else {
        0.0
    };
    let (background, edge) = (look.background, look.border);
    let contents = container(body.push(list))
        .padding(PAD)
        .width(Length::Fill)
        .height(Length::Fill);
    container(art::behind_menu(look, contents.into()))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(background.into()),
            border: Border { radius: radius.into(), width: 1.0, color: edge },
            ..Default::default()
        })
        .into()
}

const CHIP: f32 = 26.0;

/// A button that is one of a set: the chosen one is ringed.
fn chip<'a>(
    look: &Style,
    label: impl ToString,
    chosen: bool,
    width: Length,
    message: Action,
) -> Element<'a, Action> {
    controls::chip(look, label, chosen, false, (width, CHIP), message)
}

/// A row of chips of equal width. Pressing the chosen one does nothing.
fn choose<'a>(look: &Style, options: Vec<(String, bool, Action)>) -> Element<'a, Action> {
    let mut chips = Row::new().spacing(4);
    for (label, chosen, message) in options {
        let message = if chosen { Action::Redraw } else { message };
        chips = chips.push(chip(look, label, chosen, Length::Fill, message));
    }
    chips.into()
}

/// An on/off switch with what it switches in front of it.
fn switch<'a>(look: &Style, label: &str, on: bool, message: Action) -> Element<'a, Action> {
    let (track, accent, knob) = (look.button, look.arc_from, look.text);
    let background = look.background;
    let flip = toggler(on)
        .size(18)
        .on_toggle(move |_| message.clone())
        .style(move |_theme, _status| toggler::Style {
            background: if on { accent } else { track }.into(),
            background_border_width: 0.0,
            background_border_color: Color::TRANSPARENT,
            foreground: if on { background } else { knob }.into(),
            foreground_border_width: 0.0,
            foreground_border_color: Color::TRANSPARENT,
            text_color: None,
            border_radius: None,
            padding_ratio: 0.1,
        });
    row![
        text(label.to_string()).size(12).font(look.font).color(look.text).width(Length::Fill),
        flip
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

/// A thin bar in the theme's quiet colour.
fn scroll_bar(look: &Style) -> impl Fn(&iced::Theme, scrollable::Status) -> scrollable::Style {
    let (handle, track) = (look.dim, look.track);
    move |theme, status| {
        let rail = scrollable::Rail {
            background: None,
            border: Border::default(),
            scroller: scrollable::Scroller {
                background: match status {
                    scrollable::Status::Active { .. } => track,
                    _ => handle,
                }
                .into(),
                border: Border { radius: 2.0.into(), ..Default::default() },
            },
        };
        scrollable::Style {
            vertical_rail: rail,
            horizontal_rail: rail,
            ..scrollable::default(theme, status)
        }
    }
}

fn title<'a>(look: &Style, words: &str) -> Element<'a, Action> {
    text(words.to_uppercase()).size(10).font(look.font).color(look.dim).into()
}

fn hint<'a>(look: &Style, words: impl ToString) -> Element<'a, Action> {
    text(words.to_string()).size(10).font(look.font).color(look.dim).width(Length::Fill).into()
}

/// A section: a small heading and what belongs to it.
fn section<'a>(look: &Style, heading: &str, content: Element<'a, Action>) -> Element<'a, Action> {
    column![title(look, heading), content].spacing(5).into()
}

/// A plate behind things that belong together.
fn plate<'a>(look: &Style, content: Element<'a, Action>) -> Element<'a, Action> {
    let radius = if cfg!(target_os = "macos") { controls::radius(look) } else { controls::radius(look) + 2.0 };
    let (fill, edge) = (look.panel, look.border);
    container(content)
        .padding(9)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(fill.into()),
            // Some themes' plates are the colour of the background.
            border: Border { radius: radius.into(), width: 1.0, color: edge },
            ..Default::default()
        })
        .into()
}

pub fn card_label(card: Card) -> &'static str {
    match card {
        Card::Clock => "Clock",
        Card::Media => "Music",
        Card::Cpu => "CPU",
        Card::Gpu => "GPU",
        Card::Ram => "Memory (RAM)",
        Card::Vram => "Graphics memory",
        Card::Disk => "Disk",
        Card::Network => "Network",
        Card::Fans => "Fans",
        Card::Uptime => "Uptime",
        Card::Processes => "Top processes",
    }
}

fn dial_label(card: Card, dial: Dial) -> &'static str {
    match dial {
        Dial::Temp => "Temp",
        Dial::Load if matches!(card, Card::Cpu | Card::Gpu) => "Load",
        Dial::Load => "Used",
        Dial::Clock => "Clock",
        Dial::Power => "Power",
    }
}

/// The cards there are to show: those on the strip in their order, then the rest.
fn listed(scene: &Scene) -> (Vec<Card>, Vec<Card>) {
    let usable = |card: &Card| {
        scene.offered.contains(card) && cards::available(*card, scene.reading)
    };
    let shown: Vec<Card> = scene.config.cards.iter().copied().filter(usable).collect();
    let hidden = Card::ALL
        .into_iter()
        .filter(|card| !scene.config.cards.contains(card))
        .filter(usable)
        .collect();
    (shown, hidden)
}

fn cards_page<'a>(scene: &Scene) -> Vec<Element<'a, Action>> {
    let look = scene.look;
    let (shown, hidden) = listed(scene);
    let details = Action::Command(Command::Details);
    let mut page = vec![
        plate(look, switch(look, "Details under dials", scene.config.details, details)),
        title(look, "On the strip, in order"),
    ];
    for (at, &card) in shown.iter().enumerate() {
        let toggle = Action::Command(Command::ToggleCard(card));
        let arrow = |label: &str, to: Option<&Card>| -> Element<'a, Action> {
            let message = to.map_or(Action::Redraw, |&onto| Action::MoveCard(card, onto));
            chip(look, label, false, Length::Fixed(28.0), message)
        };
        let up = arrow("↑", at.checked_sub(1).and_then(|n| shown.get(n)));
        let down = arrow("↓", shown.get(at + 1));
        let mut block = column![row![switch(look, card_label(card), true, toggle), up, down]
            .spacing(6)
            .align_y(Alignment::Center)]
        .spacing(6);
        // What the dial shows, if there is a choice.
        let options = cards::dial_options(card, scene.reading);
        if let Some(dial) = scene.config.dial(card).filter(|_| options.len() > 1) {
            let now = if options.contains(&dial) { dial } else { options[0] };
            let chips = options.iter().map(|&one| {
                (dial_label(card, one).to_string(), one == now, Action::Dial(card, one))
            });
            block = block.push(choose(look, chips.collect()));
        }
        if Card::GRAPHABLE.contains(&card) {
            let graph = scene.config.graphs.contains(&card);
            let plain = match card {
                Card::Network | Card::Fans => "As a list",
                _ => "As a dial",
            };
            let flip = Action::Command(Command::Graph(card));
            block = block.push(choose(
                look,
                vec![
                    (plain.into(), !graph, flip.clone()),
                    ("As a graph".into(), graph, flip),
                ],
            ));
        }
        page.push(plate(look, block.into()));
    }
    if !hidden.is_empty() {
        page.push(title(look, "Switched off"));
        for card in hidden {
            let toggle = Action::Command(Command::ToggleCard(card));
            page.push(plate(look, switch(look, card_label(card), false, toggle)));
        }
    }
    page.push(hint(look, "You can also press and hold a card on the strip, then drag it."));
    page
}

/// A tile for every theme, and one to make the wallpaper theme if it is new.
fn tiles<'a>(scene: &Scene<'a>) -> Vec<Tile<'a, Action>> {
    let mut tiles: Vec<Tile<'a, Action>> = scene
        .themes
        .iter()
        .map(|style| Tile {
            style,
            name: style.name.clone(),
            chosen: style.id == scene.look.id,
            unset: false,
            message: Action::Theme(style.id.clone()),
        })
        .collect();
    if !scene.themes.iter().any(|style| style.id == WALLPAPER) {
        tiles.push(Tile {
            style: scene.look,
            name: "Wallpaper".into(),
            chosen: false,
            unset: true,
            message: Action::Command(Command::Pick(false)),
        });
    }
    tiles
}

const TILE_GAP: f32 = 8.0;
const TILE_HEIGHT: f32 = 104.0;

fn themes_page<'a>(scene: &Scene<'a>) -> Vec<Element<'a, Action>> {
    let look = scene.look;
    let mut page = Vec::new();
    if look.id == WALLPAPER {
        page.push(section(
            look,
            "Colours from your wallpaper",
            choose(
                look,
                vec![
                    ("Pick main colour".into(), false, Action::Command(Command::Pick(false))),
                    ("Pick end colour".into(), false, Action::Command(Command::Pick(true))),
                ],
            ),
        ));
    }
    let width = (INSIDE - TILE_GAP) / 2.0;
    let mut tiles = tiles(scene).into_iter().peekable();
    while tiles.peek().is_some() {
        let pair = tiles.by_ref().take(2).map(|one| controls::tile(one, (width, TILE_HEIGHT)));
        page.push(Row::with_children(pair.collect::<Vec<_>>()).spacing(TILE_GAP).into());
    }
    page
}

fn position_page<'a>(scene: &Scene) -> Vec<Element<'a, Action>> {
    let look = scene.look;
    let config = scene.config;

    // Laid out like the sides of a screen.
    let side = |label: &str, edge: Edge| -> Element<'a, Action> {
        let chosen = config.pinned && config.edge == edge;
        let message = if chosen {
            Action::Redraw
        } else {
            Action::Command(Command::Dock(edge))
        };
        chip(look, label, chosen, Length::Fixed(90.0), message)
    };
    let screen = column![
        side("Top", Edge::Top),
        row![
            side("Left", Edge::Left),
            Space::new().width(Length::Fixed(90.0)),
            side("Right", Edge::Right)
        ]
        .spacing(4),
        side("Bottom", Edge::Bottom),
    ]
    .spacing(4)
    .align_x(Alignment::Center);

    let pin = Action::Command(Command::TogglePin);
    let docked = choose(
        look,
        vec![
            ("Docked".into(), config.pinned, pin.clone()),
            ("Floating".into(), !config.pinned, pin),
        ],
    );
    let sizes = THICKNESS.iter().zip(["XS", "S", "M", "L", "XL"]).map(|(&width, name)| {
        let message = Action::Command(Command::Thickness(width));
        (name.to_string(), config.thickness == width, message)
    });

    // With the whole screen there is no edge, window or size to choose.
    let filled = scene.on.as_ref().is_some_and(|on| on.filled);
    let mut page = Vec::new();
    if !filled {
        page.push(section(look, "Edge of the screen", container(screen).center_x(Length::Fill).into()));
        page.push(section(look, "Window", docked));
        page.push(section(look, "Size", choose(look, sizes.collect())));
    }
    if let Some(on) = &scene.on {
        let options = [("Automatic", None), ("Yes", Some(true)), ("No", Some(false))].map(
            |(label, choice)| {
                let message = Action::Command(Command::Fill(choice));
                (label.to_string(), on.choice == choice, message)
            },
        );
        let why = match (on.choice, on.slim) {
            (Some(true), _) => "This screen is always filled.",
            (Some(false), _) => "This screen is never filled.",
            (None, true) => "This screen is slim, so it is filled.",
            (None, false) => "Not a slim screen, so the strip stays on an edge.",
        };
        let block = column![choose(look, options.to_vec()), hint(look, why)].spacing(6);
        page.push(section(look, "Fill this screen", block.into()));
    }

    if scene.screens.len() > 1 {
        let on = scene.on.as_ref().map(|on| &on.name);
        let current = on.or(config.monitor.as_ref()).unwrap_or(&scene.screens[0]);
        let mut list = Column::new().spacing(4);
        for (number, name) in scene.screens.iter().enumerate() {
            let chosen = name == current;
            let message = if chosen {
                Action::Redraw
            } else {
                Action::Command(Command::Screen(number))
            };
            list = list.push(chip(look, name, chosen, Length::Fill, message));
        }
        page.push(section(look, "Screen", list.into()));
    }

    if scene.can_reserve && !filled {
        let label = if cfg!(target_os = "macos") {
            "Move windows out of the way"
        } else {
            "Keep windows out from under"
        };
        let toggle = Action::Command(Command::ToggleReserve);
        let mut block = column![switch(look, label, config.reserve, toggle)].spacing(6);
        if scene.needs_access {
            block = block.push(hint(
                look,
                "Not allowed yet: switch EdgeMon on in System Settings > Privacy & Security > Accessibility.",
            ));
        }
        page.push(section(look, "Other windows", plate(look, block.into())));
    }

    let mut hide = column![chip(
        look,
        "Hide the strip now",
        false,
        Length::Fill,
        Action::Command(Command::Hide)
    )]
    .spacing(5);
    if let Some(keys) = &scene.shortcut.keys {
        hide = hide.push(hint(look, format!("{keys} brings it back.")));
    }
    page.push(hide.into());
    page
}

/// Every Mode saved in CoolerControl, the one that is on ringed.
fn fan_modes<'a>(look: &Style, fans: &FanState) -> Element<'a, Action> {
    let mut list = Column::new().spacing(4);
    for mode in &fans.modes {
        let chosen = fans.active.as_deref() == Some(mode.uid.as_str());
        let message = match chosen {
            true => Action::Redraw,
            false => Action::FanMode(mode.uid.clone()),
        };
        list = list.push(chip(look, &mode.name, chosen, Length::Fill, message));
    }
    if fans.refused {
        list = list.push(hint(
            look,
            "CoolerControl did not switch. Check EdgeMon's token has Write Access.",
        ));
    } else if fans.active.is_none() {
        list = list.push(hint(look, "Fans were changed by hand: no Mode is on."));
    }
    list.into()
}

fn settings_page<'a>(scene: &Scene) -> Vec<Element<'a, Action>> {
    let look = scene.look;
    let config = scene.config;
    let startup = plate(
        look,
        switch(look, "Start when you log in", scene.startup, Action::Startup(!scene.startup)),
    );

    let shortcut = &scene.shortcut;
    let now = if shortcut.listening {
        "Press the new keys…".to_string()
    } else {
        shortcut.keys.clone().unwrap_or_else(|| "No key set".into())
    };
    let mut key = column![text(now).size(13).font(look.font).color(look.text)].spacing(7);
    let wide = |label: &str, message| chip(look, label, false, Length::Fill, message);
    match shortcut.change {
        Change::Here { .. } if shortcut.listening => {
            let ask = if cfg!(windows) {
                "Hold Ctrl, Alt or the Windows key and press a key. Esc cancels."
            } else {
                "Hold Control, Option or Command and press a key. Esc cancels."
            };
            key = key.push(hint(look, ask));
            key = key.push(wide("Cancel", Action::Shortcut(Key::Cancel)));
        }
        Change::Here { reset } => {
            key = key.push(wide("Change", Action::Shortcut(Key::Change)));
            if reset {
                let usual = if cfg!(windows) {
                    "Use Ctrl + Alt + E"
                } else {
                    "Use Control + Option + E"
                };
                key = key.push(wide(usual, Action::Shortcut(Key::Reset)));
            }
        }
        Change::Desktop => {
            key = key.push(wide("Change in system settings", Action::Shortcut(Key::Change)));
        }
        Change::Elsewhere => {
            key = key.push(hint(look, "Change it in System Settings > Keyboard > Shortcuts."));
        }
    }
    if let Some(problem) = &shortcut.problem {
        key = key.push(hint(look, problem));
    }

    let clock = |label: &str, twelve: bool| {
        let message = Action::Command(Command::ClockFormat);
        (label.to_string(), config.clock_12h == twelve, message)
    };
    let mut page = vec![
        startup,
        section(look, "Show or hide key", plate(look, key.into())),
        section(look, "Clock", choose(look, vec![clock("24-hour", false), clock("12-hour", true)])),
    ];
    if let Some(fans) = scene.fans {
        page.push(section(look, "Fan Mode", fan_modes(look, fans)));
        if fans.can_boost {
            let toggle = Action::Command(Command::FanAuto);
            let boost = switch(look, "Boost by itself when hot", config.fan_auto, toggle);
            page.push(plate(look, boost));
        }
    }
    if cfg!(windows) {
        // Windows has no readings of its own for this on most computers.
        if cfg!(target_arch = "x86_64") && scene.reading.cpu.temp_c.is_none() {
            let why = "For CPU temperature, run LibreHardwareMonitor with its web server on.";
            page.push(hint(look, why));
        }
        let report = "Save a problem report";
        page.push(chip(look, report, false, Length::Fill, Action::Report));
    }
    page.push(chip(look, "Quit EdgeMon", false, Length::Fill, Action::Command(Command::Quit)));
    page.push(hint(look, concat!("EdgeMon ", env!("CARGO_PKG_VERSION"))));
    page
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strip;
    use edgemon_core::fans::FanMode;
    use iced::{Point, Size, Theme};

    fn mock() -> Reading {
        use edgemon_core::sensors::Sensors;
        edgemon_core::sensors::Mock::default().read(true)
    }

    fn scene<'a>(
        config: &'a Config,
        themes: &'a [Style],
        reading: &'a Reading,
        screens: &'a [String],
        page: Page,
    ) -> Scene<'a> {
        let look = themes.iter().find(|s| s.id == config.theme).unwrap_or(&themes[0]);
        Scene {
            config,
            look,
            themes,
            reading,
            page,
            // Long arrived.
            opened: Instant::now() - std::time::Duration::from_secs(5),
            offered: &Card::ALL,
            screens,
            on: Some(OnScreen {
                name: screens.first().cloned().unwrap_or_else(|| "Built-in Display".into()),
                filled: false,
                choice: None,
                slim: false,
            }),
            can_reserve: true,
            needs_access: config.reserve,
            startup: true,
            shortcut: Shortcut {
                keys: Some("Control + Option + E".into()),
                listening: false,
                problem: None,
                change: Change::Here { reset: true },
            },
            // As with three Modes saved, the first one on.
            fans: Some(Box::leak(Box::new(fans()))),
        }
    }

    fn fans() -> FanState {
        let mode = |name: &str| FanMode { uid: name.into(), name: name.into() };
        FanState {
            ready: true,
            modes: ["Standard", "Boost", "Quiet night"].map(mode).to_vec(),
            active: Some("Standard".into()),
            can_boost: true,
            ..FanState::default()
        }
    }

    /// What clicking at this place in the panel says.
    fn click(page: Page, config: &Config, at: Point) -> Vec<Action> {
        let themes = strip::styles(config);
        let reading = mock();
        let size = Size::new(WIDTH as f32, HEIGHT as f32);
        let panel = view(scene(config, &themes, &reading, &[], page));
        let mut screen = iced_test::Simulator::with_size(iced::Settings::default(), size, panel);
        screen.point_at(at);
        screen.simulate(iced_test::simulator::click());
        screen.into_messages().collect()
    }

    #[test]
    fn a_page_says_how_tall_it_is() {
        let themes = strip::styles(&Config::default());
        let reading = mock();
        let config = Config::default();
        let size = Size::new(WIDTH as f32, HEIGHT as f32);
        let heights = Page::ALL.map(|page| {
            let panel = view(scene(&config, &themes, &reading, &[], page));
            let mut screen =
                iced_test::Simulator::with_size(iced::Settings::default(), size, panel);
            screen.simulate([iced::Event::Window(iced::window::Event::RedrawRequested(
                Instant::now(),
            ))]);
            let said: Vec<Action> = screen.into_messages().collect();
            // A page that overflows also reports its scroll position.
            let height = said.iter().find_map(|action| match action {
                Action::Measured(height) => Some(*height),
                _ => None,
            });
            height.unwrap_or_else(|| panic!("{page:?} said {said:?}"))
        });
        // The cards fill the most and scroll; the settings are a short page.
        assert!(heights[0] > HEIGHT as f32, "{heights:?}");
        assert!(fitted(heights[0]) == HEIGHT && fitted(heights[3]) < HEIGHT, "{heights:?}");
    }

    #[test]
    fn an_edge_is_picked_directly() {
        let config = Config::default();
        // "Left", in the row of the edge picker.
        let said = click(Page::Position, &config, Point::new(70.0, 71.0));
        assert!(
            matches!(said[..], [Action::Command(Command::Dock(Edge::Left))]),
            "{said:?}"
        );
    }

    /// Draws each page. Run like `cards`' snapshots.
    #[test]
    fn panel_snapshots() {
        let Some(folder) = std::env::var_os("EDGEMON_SNAPSHOTS") else {
            return;
        };
        let reading = mock();
        let screens = ["Built-in Display".to_string(), "Stream screen".to_string()];
        let shot = |name: &str, config: &Config| {
            let themes = strip::styles(config);
            let pages = Page::ALL.map(|page| {
                let size = Size::new(WIDTH as f32, HEIGHT as f32);
                let panel = view(scene(config, &themes, &reading, &screens, page));
                let mut screen =
                    iced_test::Simulator::with_size(iced::Settings::default(), size, panel);
                screen.simulate([iced::Event::Window(iced::window::Event::RedrawRequested(
                    Instant::now(),
                ))]);
                let tall = screen
                    .into_messages()
                    .find_map(|action| match action {
                        Action::Measured(contents) => Some(fitted(contents)),
                        _ => None,
                    })
                    .unwrap_or(HEIGHT);
                container(view(scene(config, &themes, &reading, &screens, page)))
                    .width(WIDTH as f32)
                    .height(tall as f32)
                    .into()
            });
            let row: Element<'_, Action> =
                Row::with_children(pages.into_iter().collect::<Vec<_>>()).spacing(10).into();
            let size = Size::new((WIDTH as f32 + 10.0) * 4.0, HEIGHT as f32);
            let mut screen = iced_test::Simulator::with_size(iced::Settings::default(), size, row);
            let drawn = screen.snapshot(&Theme::Dark).expect("drawing");
            let file = std::path::Path::new(&folder).join(name);
            assert!(drawn.matches_image(file).expect("saving"));
        };
        shot("panel-neon.png", &Config::default());
        let picked = Config {
            theme: WALLPAPER.into(),
            wallpaper_main: Some("#2f6f8f".into()),
            wallpaper_second: Some("#e8a23c".into()),
            graphs: vec![Card::Cpu],
            reserve: true,
            ..Config::default()
        };
        shot("panel-wallpaper.png", &picked);
        shot("panel-cyber.png", &Config { theme: "cyberpunk".into(), ..Config::default() });
        shot("panel-mono.png", &Config { theme: "mono".into(), ..Config::default() });
        for art in ["crimson", "lava"] {
            shot(&format!("panel-{art}.png"), &Config { theme: art.into(), ..Config::default() });
        }
        // Settings at its full height, with the fan Modes at the end.
        let config = Config::default();
        let themes = strip::styles(&config);
        let size = Size::new(WIDTH as f32, 640.0);
        let page = view(scene(&config, &themes, &reading, &screens, Page::Settings));
        let mut screen = iced_test::Simulator::with_size(iced::Settings::default(), size, page);
        let drawn = screen.snapshot(&Theme::Dark).expect("drawing");
        let file = std::path::Path::new(&folder).join("panel-settings.png");
        assert!(drawn.matches_image(file).expect("saving"));
        // Every preview, without the scrolling that hides most of them.
        let config = Config { theme: "sakura".into(), ..Config::default() };
        let themes = strip::styles(&config);
        let size = Size::new(WIDTH as f32, 1180.0);
        let page = view(scene(&config, &themes, &reading, &screens, Page::Themes));
        let mut screen = iced_test::Simulator::with_size(iced::Settings::default(), size, page);
        let drawn = screen.snapshot(&Theme::Dark).expect("drawing");
        let file = std::path::Path::new(&folder).join("every-theme.png");
        assert!(drawn.matches_image(file).expect("saving"));
    }
}
