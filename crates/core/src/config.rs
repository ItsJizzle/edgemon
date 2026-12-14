use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Thickness presets, in screen points.
pub const THICKNESS: [u32; 3] = [72, 96, 140];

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
}

impl Card {
    pub const ALL: [Card; 11] = [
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
    Load,
}

impl Dial {
    pub fn other(self) -> Self {
        match self {
            Self::Temp => Self::Load,
            Self::Load => Self::Temp,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Temp => "temp",
            Self::Load => "load",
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
    /// Keep maximised windows out from under a docked strip.
    pub reserve: bool,
    /// Monitor name. `None` lets the desktop choose.
    pub monitor: Option<String>,
    pub cpu_dial: Dial,
    pub gpu_dial: Dial,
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
    /// Theme file name, without `.json`.
    pub theme: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            edge: Edge::default(),
            thickness: THICKNESS[1],
            pinned: true,
            reserve: false,
            monitor: None,
            cpu_dial: Dial::default(),
            gpu_dial: Dial::default(),
            boost_minutes: 10,
            fan_auto: false,
            fan_watch: Dial::Temp,
            fan_on: 80.0,
            fan_off: 70.0,
            cards: Card::ALL.to_vec(),
            theme: "neon".into(),
        }
    }
}

impl Config {
    /// `~/.config/edgemon/<variant>.json`
    pub fn path(variant: &str) -> Option<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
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
