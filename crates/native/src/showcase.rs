//! The pictures on the GitHub page, drawn by the app's own code with made-up
//! readings, so nothing from a real desktop ends up in them. Each window is
//! saved on its own; `scripts/showcase.py` puts them together.
//!
//! Run it with that script. It does nothing without `EDGEMON_SHOWCASE`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use edgemon_core::config::{Card, Config};
use edgemon_core::history::History;
use edgemon_core::media::Playing;
use edgemon_core::sensors::{Disk, LocalTime, Memory, Network, Process, Processor, Reading};
use edgemon_core::{Edge, Page};
use iced::widget::{container, image};
use iced::{Element, Size, Theme};

use crate::cards::{self, Style};
use crate::panel::{self, Change, Shortcut};
use crate::strip::{self, Action, Open};
use crate::{art, controls};

/// Long after everything has flown in.
const SETTLED: u64 = 5000;
/// The virtual second the pictures are taken at.
const NOW: f64 = 90.0;

/// A wandering value between 0 and 1, the same every run.
fn wander(t: f64, seed: f64) -> f64 {
    let wave = 0.55 * (t * 0.11 + seed).sin()
        + 0.30 * (t * 0.37 + seed * 2.0).sin()
        + 0.15 * (t * 0.93 + seed * 3.0).sin();
    0.5 + 0.5 * wave
}

fn reading(t: f64) -> Reading {
    let processor = |load: f64, cool: f64, warm: f64| Processor {
        load: load as f32,
        clock_mhz: Some((2400.0 + load * 24.0) as f32),
        temp_c: Some((cool + (warm - cool) * load / 100.0) as f32),
        power_w: Some((28.0 + load * 1.6) as f32),
    };
    let memory = |share: f64, gib: u64| Memory {
        used: (share * (gib << 30) as f64) as u64,
        total: gib << 30,
        clock_mhz: None,
        temp_c: None,
    };
    let second = t.floor();
    Reading {
        time: Some(LocalTime { hour: 20, minute: 24, weekday: 2, day: 15, month: 12 }),
        cpu: processor(8.0 + 70.0 * wander(second, 1.0), 42.0, 78.0),
        ram: Some(memory(0.42 + 0.08 * wander(second * 0.3, 4.0), 32)),
        gpu: Some(processor(20.0 + 75.0 * wander(second, 2.4), 45.0, 74.0)),
        vram: Some(memory(0.3 + 0.1 * wander(second * 0.5, 5.0), 16)),
        disks: vec![Disk {
            used: 640 << 30,
            free: 1260 << 30,
            total: 1900 << 30,
            temp_c: Some(39.0),
        }],
        network: Some(Network {
            down: 5.5e6 * wander(second * 1.7, 6.0).powi(2),
            up: 0.6e6 * wander(second * 1.3, 8.0),
        }),
        fans: Vec::new(),
        uptime_secs: Some(183_900),
        processes: [("game", 38.0), ("obs", 11.0), ("browser", 4.0)]
            .map(|(name, cpu)| Process { name: name.into(), cpu })
            .to_vec(),
    }
}

/// The minute of readings up to virtual second `t`, ending now.
fn history(t: f64) -> History {
    let mut history = History::default();
    let now = Instant::now();
    for i in (t - 63.0).ceil() as i64..=t.floor() as i64 {
        history.push(now - Duration::from_secs_f64(t - i as f64), &reading(i as f64));
    }
    history
}

/// A made-up song, and a made-up cover: a low sun over bands of colour.
fn song() -> (Playing, image::Handle) {
    const SIDE: u32 = 128;
    let mut pixels = Vec::new();
    for y in 0..SIDE {
        for x in 0..SIDE {
            let (dx, dy) = (x as f32 - 64.0, y as f32 - 58.0);
            let down = y as f32 / SIDE as f32;
            let colour = if (dx * dx + dy * dy).sqrt() < 30.0 {
                [255, 196, 120]
            } else if y > 88 && (y / 7) % 2 == 0 {
                [70, 44, 120]
            } else {
                [(40.0 + 190.0 * down) as u8, 40, (120.0 - 30.0 * down) as u8]
            };
            pixels.extend(colour);
            pixels.push(255);
        }
    }
    let playing = Playing {
        player: "demo".into(),
        title: "Test Signal".into(),
        artist: "Sample Tones".into(),
        playing: true,
        can_previous: true,
        can_play_pause: true,
        can_next: true,
        art: None,
    };
    (playing, image::Handle::from_rgba(SIDE, SIDE, pixels))
}

fn save(folder: &Path, name: &str, content: Element<'_, Action>, size: Size) {
    let mut screen = iced_test::Simulator::with_size(iced::Settings::default(), size, content);
    let shot = screen.snapshot(&Theme::Dark).expect("drawing");
    assert!(shot.matches_image(folder.join(format!("{name}.png"))).expect("saving"));
}

/// How the menu looks at one moment: how long ago ☰ was pressed, and the open
/// page with how long ago that was pressed.
type Menu = Option<(u64, Option<(Page, u64)>)>;

struct Studio {
    folder: PathBuf,
    styles: Vec<Style>,
    playing: Playing,
    cover: image::Handle,
}

impl Studio {
    fn look(&self, id: &str) -> &Style {
        self.styles.iter().find(|s| s.id == id).expect(id)
    }

    /// The strip's window, as the app lays it out.
    fn strip(&self, name: &str, config: &Config, size: Size, t: f64, menu: Menu) {
        let look = self.look(&config.theme);
        let (reading, history) = (reading(t), history(t));
        let ago = |ms| Instant::now() - Duration::from_millis(ms);
        let scene = strip::Scene {
            config,
            look,
            reading: &reading,
            history: &history,
            playing: Some(&self.playing),
            art: Some(&self.cover),
            menu: menu.map(|(since, page)| Open {
                opened: ago(since),
                page: page.map(|(page, _)| page),
            }),
            fans: None,
            offered: &Card::ALL,
        };
        let inner = Size::new(size.width - 2.0 * cards::MARGIN, size.height - 2.0 * cards::MARGIN);
        let strip = container(strip::view(scene, inner))
            .width(size.width)
            .height(size.height)
            .padding(cards::MARGIN);
        let background = look.background;
        let window = container(art::behind(look, strip.into()))
            .style(move |_| background.into());
        save(&self.folder, name, window.into(), size);
    }

    /// A menu page's window, at the height the app would give it.
    fn page(&self, name: &str, config: &Config, page: Page, since: u64) -> f32 {
        let screens = ["Built-in Display".to_string(), "Stream screen".to_string()];
        let reading = reading(NOW);
        let scene = |opened| panel::Scene {
            config,
            look: self.look(&config.theme),
            themes: &self.styles,
            reading: &reading,
            page,
            opened,
            offered: &Card::ALL,
            screens: &screens,
            can_reserve: true,
            needs_access: false,
            startup: true,
            shortcut: Shortcut {
                keys: Some("Control + Option + E".into()),
                listening: false,
                problem: None,
                change: Change::Here { reset: false },
            },
            fans: false,
        };
        let full = Size::new(panel::WIDTH as f32, panel::HEIGHT as f32);
        let arrived = Instant::now() - Duration::from_millis(SETTLED);
        let mut screen = iced_test::Simulator::with_size(
            iced::Settings::default(),
            full,
            panel::view(scene(arrived)),
        );
        screen.simulate([iced::Event::Window(iced::window::Event::RedrawRequested(
            Instant::now(),
        ))]);
        let tall = screen
            .into_messages()
            .find_map(|action| match action {
                Action::Measured(contents) => Some(panel::fitted(contents)),
                _ => None,
            })
            .unwrap_or(panel::HEIGHT) as f32;
        let size = Size::new(panel::WIDTH as f32, tall);
        let window = container(panel::view(scene(Instant::now() - Duration::from_millis(since))))
            .width(size.width)
            .height(size.height);
        save(&self.folder, name, window.into(), size);
        tall
    }
}

fn side(theme: &str) -> Config {
    Config {
        edge: Edge::Right,
        theme: theme.into(),
        cards: [
            Card::Clock,
            Card::Media,
            Card::Cpu,
            Card::Gpu,
            Card::Ram,
            Card::Disk,
            Card::Network,
        ]
        .into(),
        graphs: vec![Card::Cpu, Card::Network],
        ..Config::default()
    }
}

/// One moment of an animation, for the script to put together.
struct Frame {
    strip: String,
    /// The page's file, how far its bottom is above the strip's, and its height.
    page: Option<(String, f32)>,
    /// Where a click is shown, in points of the whole picture's right part:
    /// from the strip's right edge and bottom.
    click: Option<(f32, f32)>,
    ms: u64,
}

fn manifest(folder: &Path, name: &str, frames: &[Frame]) {
    let lines: Vec<String> = frames
        .iter()
        .map(|f| {
            let page = f.page.as_ref().map_or("-".into(), |(file, end)| format!("{file}:{end}"));
            let click = f.click.map_or("-".into(), |(x, y)| format!("{x}:{y}"));
            format!("{} {page} {click} {}", f.strip, f.ms)
        })
        .collect();
    std::fs::write(folder.join(format!("{name}.frames")), lines.join("\n")).expect("saving");
}

/// ☰ pressed, the buttons fly in, the Themes page opens and two themes are
/// tried.
fn menu_animation(studio: &Studio) {
    let size = Size::new(96.0, 873.0);
    let mut frames = Vec::new();
    let mut shots = 0;
    let mut shot = |theme: &str, menu: Menu, click: Option<(f32, f32)>, ms: u64| {
        let config = side(theme);
        let strip = format!("menu-strip-{shots}");
        studio.strip(&strip, &config, size, NOW, menu);
        let page = menu.and_then(|(_, page)| page).map(|(page, since)| {
            let file = format!("menu-page-{shots}");
            studio.page(&file, &config, page, since);
            (file, strip::button_end(page, false, true))
        });
        shots += 1;
        frames.push(Frame { strip, page, click, ms });
    };

    // From the strip's right edge and bottom.
    let bar = controls::bar_length(false, true);
    let menu_button = (48.0, cards::MARGIN + bar / 2.0);
    let themes_button = (48.0, strip::button_end(Page::Themes, false, true) + 13.0);
    // Two tiles of the page, as laid out in its top six hundred points.
    let end = strip::button_end(Page::Themes, false, true);
    let tile = |x: f32, y: f32| {
        (96.0 + 8.0 + panel::WIDTH as f32 - x, end + panel::HEIGHT as f32 - y)
    };
    let (sakura, arc) = (tile(232.0, 406.0), tile(82.0, 520.0));
    let step = 33;

    shot("neon", None, None, 900);
    shot("neon", None, Some(menu_button), 350);
    for ms in (0..300).step_by(step) {
        shot("neon", Some((ms as u64, None)), None, step as u64);
    }
    shot("neon", Some((SETTLED, None)), None, 700);
    shot("neon", Some((SETTLED, None)), Some(themes_button), 350);
    let open = |since| Some((SETTLED, Some((Page::Themes, since))));
    for ms in (0..450).step_by(step) {
        shot("neon", open(ms as u64), None, step as u64);
    }
    shot("neon", open(SETTLED), None, 900);
    shot("neon", open(SETTLED), Some(sakura), 350);
    shot("sakura", open(SETTLED), None, 1400);
    shot("sakura", open(SETTLED), Some(arc), 350);
    shot("arc", open(SETTLED), None, 1800);
    manifest(&studio.folder, "menu", &frames);
}

/// Three strips side by side with their graphs moving.
fn live_animation(studio: &Studio) {
    let size = Size::new(96.0, 560.0);
    let themes = ["arc", "lava", "sakura"];
    for n in 0..60 {
        for theme in themes {
            let config = Config {
                cards: [Card::Clock, Card::Cpu, Card::Gpu, Card::Network].into(),
                graphs: vec![Card::Cpu, Card::Gpu, Card::Network],
                ..side(theme)
            };
            studio.strip(&format!("live-{theme}-{n}"), &config, size, NOW + n as f64 / 10.0, None);
        }
    }
}

#[test]
fn showcase() {
    let Some(folder) = std::env::var_os("EDGEMON_SHOWCASE") else {
        return;
    };
    let (playing, cover) = song();
    let studio = Studio {
        folder: folder.into(),
        styles: strip::styles(&Config::default()),
        playing,
        cover,
    };

    // The strip with its menu open, for the top of the page.
    let config = side("arc");
    let size = Size::new(96.0, 873.0);
    let menu = Some((SETTLED, Some((Page::Cards, SETTLED))));
    studio.strip("hero-strip", &config, size, NOW, menu);
    studio.page("hero-page", &config, Page::Cards, SETTLED);
    let end = strip::button_end(Page::Cards, false, true);
    manifest(
        &studio.folder,
        "hero",
        &[Frame {
            strip: "hero-strip".into(),
            page: Some(("hero-page".into(), end)),
            click: None,
            ms: 0,
        }],
    );

    // Every theme.
    for style in studio.styles.iter().filter(|s| s.id != edgemon_core::theme::WALLPAPER) {
        let config = Config {
            cards: [Card::Clock, Card::Cpu, Card::Gpu, Card::Ram].into(),
            graphs: vec![Card::Cpu],
            ..side(&style.id)
        };
        studio.strip(&format!("theme-{}", style.id), &config, Size::new(96.0, 560.0), NOW, None);
    }
    let titles: Vec<String> = edgemon_core::theme::all()
        .iter()
        .map(|t| format!("theme-{} {}", t.id, t.name))
        .collect();
    std::fs::write(studio.folder.join("themes.list"), titles.join("\n")).expect("saving");

    // Along the top of a screen.
    let config = Config {
        edge: Edge::Top,
        theme: "synthwave".into(),
        graphs: Vec::new(),
        ..side("synthwave")
    };
    studio.strip("top", &config, Size::new(1200.0, 96.0), NOW, None);

    menu_animation(&studio);
    live_animation(&studio);
}
