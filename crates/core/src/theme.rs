//! Themes are small data files. Six are built in (the `themes` folder); more, or
//! changed copies, go in `~/.config/edgemon/themes/<name>.json`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// `#rrggbb`
    pub fn parse(text: &str) -> Option<Self> {
        let hex = text.strip_prefix('#')?;
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let byte = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).ok();
        Some(Self(byte(0)?, byte(2)?, byte(4)?))
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text)
            .ok_or_else(|| serde::de::Error::custom(format!("\"{text}\" is not a #rrggbb colour")))
    }
}

/// Anything a theme file leaves out comes from the neon theme's plain values.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Theme {
    /// The file name, without `.json`.
    #[serde(skip)]
    pub id: String,
    pub name: String,
    pub background: Rgb,
    pub panel: Rgb,
    pub border: Rgb,
    pub text: Rgb,
    pub dim: Rgb,
    pub track: Rgb,
    /// The dial runs from this colour to `arc_to`.
    pub arc_from: Rgb,
    pub arc_to: Rgb,
    pub button: Rgb,
    pub button_hover: Rgb,
    /// Strength of the glow behind the dial, 0 to 1.
    pub glow: f32,
    /// Roundness of the card corners.
    pub corner: f32,
    /// Dial thickness, 1 is normal.
    pub arc_width: f32,
    /// Number of separate blocks in the dial; 0 draws one smooth arc.
    pub segments: u32,
    pub round_ends: bool,
    /// Extra shapes: "cyber", or empty for plain cards.
    pub decor: String,
    /// An installed font's name; empty uses the system's usual font.
    pub font: String,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            id: "neon".into(),
            name: "Neon".into(),
            background: Rgb(0, 0, 0),
            panel: Rgb(0x0d, 0x07, 0x16),
            border: Rgb(0x3a, 0x1d, 0x57),
            text: Rgb(0xf5, 0xe9, 0xff),
            dim: Rgb(0xb9, 0x9c, 0xd6),
            track: Rgb(0x2a, 0x17, 0x3f),
            arc_from: Rgb(0xa8, 0x55, 0xf7),
            arc_to: Rgb(0xec, 0x48, 0x99),
            button: Rgb(0x17, 0x0d, 0x24),
            button_hover: Rgb(0x3b, 0x1f, 0x5c),
            glow: 0.25,
            corner: 8.0,
            arc_width: 1.0,
            segments: 0,
            round_ends: true,
            decor: String::new(),
            font: String::new(),
        }
    }
}

const BUILT_IN: [(&str, &str); 6] = [
    ("neon", include_str!("../../../themes/neon.json")),
    ("cyberpunk", include_str!("../../../themes/cyberpunk.json")),
    ("phosphor", include_str!("../../../themes/phosphor.json")),
    ("dracula", include_str!("../../../themes/dracula.json")),
    ("amber", include_str!("../../../themes/amber.json")),
    ("mono", include_str!("../../../themes/mono.json")),
];

impl Theme {
    pub fn parse(id: &str, json: &str) -> Result<Self, serde_json::Error> {
        let theme: Self = serde_json::from_str(json)?;
        Ok(Self { id: id.into(), ..theme })
    }
}

fn user_folder() -> Option<PathBuf> {
    crate::config::Config::path("x")?.parent().map(|dir| dir.join("themes"))
}

/// The built-in themes, then any of the user's own.
pub fn all() -> Vec<Theme> {
    with_folder(user_folder().as_deref())
}

fn with_folder(folder: Option<&Path>) -> Vec<Theme> {
    let mut themes: Vec<Theme> = BUILT_IN
        .iter()
        .filter_map(|(id, json)| Theme::parse(id, json).ok())
        .collect();
    let mut files: Vec<PathBuf> = folder
        .and_then(|dir| std::fs::read_dir(dir).ok())
        .map(|dir| dir.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    files.sort();
    for file in files {
        if file.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let Some(id) = file.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let parsed = std::fs::read_to_string(&file)
            .map_err(|e| e.to_string())
            .and_then(|json| Theme::parse(id, &json).map_err(|e| e.to_string()));
        match parsed {
            // A file named like a built-in theme replaces it.
            Ok(theme) => match themes.iter_mut().find(|t| t.id == theme.id) {
                Some(existing) => *existing = theme,
                None => themes.push(theme),
            },
            Err(error) => eprintln!("edgemon: theme {} skipped: {error}", file.display()),
        }
    }
    themes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_built_in_themes_load() {
        let themes = with_folder(None);
        let names: Vec<&str> = themes.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Neon", "Cyberpunk", "Phosphor", "Dracula", "Amber VFD", "Mono"]);
    }

    #[test]
    fn colours_must_be_six_hex_digits() {
        assert_eq!(Rgb::parse("#ff8000"), Some(Rgb(255, 128, 0)));
        for bad in ["ff8000", "#ff80", "#gg0000", "#é0000"] {
            assert_eq!(Rgb::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_users_files_replace_or_add_themes_and_bad_ones_are_skipped() {
        let dir = std::env::temp_dir().join(format!("edgemon-themes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("neon.json"), r##"{"name":"My neon"}"##).unwrap();
        std::fs::write(dir.join("zed.json"), r##"{"name":"Zed","text":"#010203"}"##).unwrap();
        std::fs::write(dir.join("broken.json"), "{").unwrap();
        let themes = with_folder(Some(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(themes.len(), 7);
        assert_eq!(themes[0].name, "My neon");
        assert_eq!((themes[6].id.as_str(), themes[6].text), ("zed", Rgb(1, 2, 3)));
    }
}
