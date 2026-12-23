use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Thickness presets, in screen points.
/// The wider ones have room for two or three columns of cards.
pub const THICKNESS: [u32; 5] = [72, 96, 140, 210, 280];

/// The smallest size on a top or bottom strip.
const FLAT_SMALLEST: u32 = 56;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    Left,
    #[default]
    Right,
    Top,
    Bottom,
}

impl Edge {
    pub fn next(self) -> Self {
        match self {
            Self::Left => Self::Top,
            Self::Top => Self::Right,
            Self::Right => Self::Bottom,
            Self::Bottom => Self::Left,
        }
    }

    /// A left or right strip stacks its contents top to bottom.
    pub fn is_vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "left" => Self::Left,
            "right" => Self::Right,
            "top" => Self::Top,
            "bottom" => Self::Bottom,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }
}

/// A screen's place on the desktop: left, top, width, height, y downwards.
pub type Area = [f32; 4];

impl Edge {
    /// Whether `other` sits right beyond this side of `own`, so that a strip
    /// sliding off that side would turn up on it.
    pub fn leads_to(self, own: Area, other: Area) -> bool {
        let [x, y, width, height] = own;
        let [left, top, wide, tall] = other;
        let near = |a: f32, b: f32| (a - b).abs() < 2.0;
        let beside = top < y + height && top + tall > y;
        let above_or_below = left < x + width && left + wide > x;
        match self {
            Edge::Left => beside && near(left + wide, x),
            Edge::Right => beside && near(left, x + width),
            Edge::Top => above_or_below && near(top + tall, y),
            Edge::Bottom => above_or_below && near(top, y + height),
        }
    }
}

/// A card that can be put on the strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Card {
    Clock,
    /// What is playing, with buttons to control it.
    Media,
    Cpu,
    Gpu,
    Ram,
    Vram,
    Disk,
    Network,
    Fans,
    Uptime,
    Processes,
    /// Buttons to switch between running apps.
    Apps,
}

impl Card {
    /// The cards that can be drawn as a line graph.
    pub const GRAPHABLE: [Card; 7] =
        [Self::Cpu, Self::Gpu, Self::Ram, Self::Vram, Self::Disk, Self::Network, Self::Fans];

    pub const ALL: [Card; 12] = [
        Self::Clock,
        Self::Media,
        Self::Cpu,
        Self::Gpu,
        Self::Ram,
        Self::Vram,
        Self::Disk,
        Self::Network,
        Self::Fans,
        Self::Uptime,
        Self::Processes,
        Self::Apps,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Clock => "clock",
            Self::Media => "media",
            Self::Cpu => "cpu",
            Self::Gpu => "gpu",
            Self::Ram => "ram",
            Self::Vram => "vram",
            Self::Disk => "disk",
            Self::Network => "network",
            Self::Fans => "fans",
            Self::Uptime => "uptime",
            Self::Processes => "processes",
            Self::Apps => "apps",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|card| card.name() == text)
    }
}

/// What a dial shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dial {
    #[default]
    Temp,
    /// How busy a processor is, or how full a memory or drive is.
    Load,
    Clock,
    Power,
}

impl Dial {
    pub fn name(self) -> &'static str {
        match self {
            Self::Temp => "temp",
            Self::Load => "load",
            Self::Clock => "clock",
            Self::Power => "power",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub edge: Edge,
    pub thickness: u32,
    /// Docked to an edge and on top. Off means a normal floating window.
    pub pinned: bool,
    /// A docked strip hides while a window covers it (Mac only).
    pub auto_hide: bool,
    /// Cards sit in the middle of the strip's length, not at its start.
    pub centre: bool,
    /// Keep maximised windows out from under a docked strip.
    pub reserve: bool,
    /// Monitor name. `None` lets the desktop choose.
    pub monitor: Option<String>,
    pub cpu_dial: Dial,
    pub gpu_dial: Dial,
    pub ram_dial: Dial,
    pub vram_dial: Dial,
    pub disk_dial: Dial,
    /// Lines of extra readings on the dial cards. Off shows the dials alone.
    pub details: bool,
    /// The clock says `2:05 pm` rather than `14:05`.
    pub clock_12h: bool,
    /// How long the Boost button lasts.
    pub boost_minutes: u64,
    /// Boost by itself while the CPU or GPU is hot.
    pub fan_auto: bool,
    /// Whether the automatic boost watches temperature (°C) or load (%).
    pub fan_watch: Dial,
    pub fan_on: f32,
    pub fan_off: f32,
    /// The cards on the strip, in order.
    pub cards: Vec<Card>,
    /// Cards drawn as a line graph instead of a dial or a list.
    pub graphs: Vec<Card>,
    /// Theme file name, without `.json`.
    pub theme: String,
    /// Colours picked off the wallpaper, `#rrggbb`: the main one, and where the
    /// dials' gradient ends.
    pub wallpaper_main: Option<String>,
    pub wallpaper_second: Option<String>,
    /// The key that shows and hides the strip on a Mac, such as
    /// `control+alt+KeyE`. Linux keeps its key in the desktop's own settings.
    pub hotkey: Option<String>,
}

impl Config {
    /// The wallpaper theme, once a colour has been picked.
    pub fn wallpaper_theme(&self) -> Option<crate::theme::Theme> {
        let parse = |text: &Option<String>| text.as_deref().and_then(crate::theme::Rgb::parse);
        let main = parse(&self.wallpaper_main)?;
        Some(crate::theme::wallpaper(main, parse(&self.wallpaper_second)))
    }

    /// How thick the strip is drawn. The smallest size is slimmer along the top
    /// or bottom, where the same thickness makes much bigger cards.
    pub fn breadth(&self) -> u32 {
        if !self.edge.is_vertical() && self.thickness == THICKNESS[0] {
            FLAT_SMALLEST
        } else {
            self.thickness
        }
    }

    /// What the dial on this card shows. `None` for cards without a dial.
    pub fn dial(&self, card: Card) -> Option<Dial> {
        Some(match card {
            Card::Cpu => self.cpu_dial,
            Card::Gpu => self.gpu_dial,
            Card::Ram => self.ram_dial,
            Card::Vram => self.vram_dial,
            Card::Disk => self.disk_dial,
            _ => return None,
        })
    }

    pub fn set_dial(&mut self, card: Card, dial: Dial) {
        match card {
            Card::Cpu => self.cpu_dial = dial,
            Card::Gpu => self.gpu_dial = dial,
            Card::Ram => self.ram_dial = dial,
            Card::Vram => self.vram_dial = dial,
            Card::Disk => self.disk_dial = dial,
            _ => {}
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            edge: Edge::default(),
            thickness: THICKNESS[1],
            pinned: true,
            auto_hide: false,
            centre: false,
            reserve: false,
            monitor: None,
            cpu_dial: Dial::default(),
            gpu_dial: Dial::default(),
            details: true,
            clock_12h: false,
            ram_dial: Dial::Load,
            vram_dial: Dial::Load,
            disk_dial: Dial::Load,
            boost_minutes: 10,
            fan_auto: false,
            fan_watch: Dial::Temp,
            fan_on: 80.0,
            fan_off: 70.0,
            // The app switcher is for those who ask for it.
            cards: Card::ALL.into_iter().filter(|card| *card != Card::Apps).collect(),
            graphs: Vec::new(),
            theme: "neon".into(),
            wallpaper_main: None,
            wallpaper_second: None,
            hotkey: None,
        }
    }
}

impl Config {
    /// `~/.config/edgemon/<variant>.json`, or `%APPDATA%\edgemon` on Windows.
    pub fn path(variant: &str) -> Option<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                // `HOME` may be set on Windows too, by tools such as Git.
                if cfg!(windows) {
                    std::env::var_os("APPDATA").map(PathBuf::from)
                } else {
                    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config"))
                }
            })?;
        Some(base.join("edgemon").join(format!("{variant}.json")))
    }

    /// A missing or damaged file gives the defaults rather than an error.
    pub fn load(path: &Path) -> Self {
        let mut config: Self = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        config.thickness = config.thickness.clamp(48, 400);
        config
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self)?)
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_smallest_size_is_slimmer_along_the_top_and_bottom() {
        let at = |edge, thickness| Config { edge, thickness, ..Config::default() }.breadth();
        assert_eq!(at(Edge::Left, 72), 72);
        assert_eq!(at(Edge::Top, 72), 56);
        assert_eq!(at(Edge::Bottom, 72), 56);
        assert_eq!(at(Edge::Top, 96), 96);
    }

    #[test]
    fn knows_which_sides_lead_to_another_screen() {
        let own = [0.0, 0.0, 1920.0, 1080.0];
        let right = [1920.0, 200.0, 2560.0, 1440.0];
        let below = [-500.0, 1080.0, 1920.0, 1080.0];
        assert!(Edge::Right.leads_to(own, right));
        assert!(Edge::Bottom.leads_to(own, below));
        for edge in [Edge::Left, Edge::Top, Edge::Bottom] {
            assert!(!edge.leads_to(own, right), "{edge:?}");
        }
        // Touching at a corner only, or not at all, leads nowhere.
        assert!(!Edge::Right.leads_to(own, [1920.0, 1080.0, 800.0, 600.0]));
        assert!(!Edge::Right.leads_to(own, [2000.0, 0.0, 800.0, 600.0]));
    }
}
