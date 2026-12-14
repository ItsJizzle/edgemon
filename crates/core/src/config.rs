use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Length of the ten menu buttons side by side.
const MENU_ROW: u32 = 10 * 66 + 8;
/// Thickness presets, in screen points.
pub const THICKNESS: [u32; 3] = [72, 96, 140];

/// (width, height) of one sensor card in a strip with `inside` points to spare
/// across it. A side strip puts the text under the gauge, a top or bottom strip
/// puts it beside the gauge.
pub fn card_size(inside: u32, vertical: bool) -> (u32, u32) {
    if vertical {
        (inside, inside + 3 * 14)
    } else {
        (inside + 72, inside)
    }
}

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

    /// (width, height) of the floating window.
    pub fn float_size(&self) -> (u32, u32) {
        let inside = self.thickness.saturating_sub(8);
        // Four cards plus room for the Menu button.
        if self.edge.is_vertical() {
            let (_, card) = card_size(inside, true);
            (self.thickness, 4 * (card + 4) + 40)
        } else {
            let (card, _) = card_size(inside, false);
            ((4 * (card + 4) + 80).max(MENU_ROW), self.thickness)
        }
    }
}
