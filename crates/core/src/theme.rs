//! Themes are small data files. Twenty-two are built in (the `themes` folder); more,
//! or changed copies, go in `~/.config/edgemon/themes/<name>.json`.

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

    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }

    /// From red, green and blue between 0 and 1.
    pub fn from_shares(red: f64, green: f64, blue: f64) -> Self {
        let byte = |share: f64| (share.clamp(0.0, 1.0) * 255.0).round() as u8;
        Self(byte(red), byte(green), byte(blue))
    }

    /// How bright the colour looks, 0 to 1 (the WCAG formula).
    pub fn luminance(self) -> f32 {
        let linear = |byte: u8| {
            let share = f32::from(byte) / 255.0;
            if share <= 0.04045 {
                share / 12.92
            } else {
                ((share + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(self.0) + 0.7152 * linear(self.1) + 0.0722 * linear(self.2)
    }

    /// Hue in degrees, saturation and lightness.
    fn hsl(self) -> (f32, f32, f32) {
        let [r, g, b] = [self.0, self.1, self.2].map(|byte| f32::from(byte) / 255.0);
        let (most, least) = (r.max(g).max(b), r.min(g).min(b));
        let (spread, light) = (most - least, (most + least) / 2.0);
        if spread == 0.0 {
            return (0.0, 0.0, light);
        }
        let hue = if most == r {
            (g - b) / spread
        } else if most == g {
            (b - r) / spread + 2.0
        } else {
            (r - g) / spread + 4.0
        };
        let saturation = spread / (1.0 - (2.0 * light - 1.0).abs());
        ((hue * 60.0).rem_euclid(360.0), saturation.min(1.0), light)
    }

    fn from_hsl(hue: f32, saturation: f32, light: f32) -> Self {
        let chroma = (1.0 - (2.0 * light - 1.0).abs()) * saturation;
        let part = |offset: f32| {
            let k = (offset + hue / 30.0).rem_euclid(12.0);
            let share = light - chroma / 2.0 * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0);
            f64::from(share)
        };
        Self::from_shares(part(0.0), part(8.0), part(4.0))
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
    /// A faint picture behind the cards, by name; empty for none.
    pub art: String,
    /// How solid the cards are, so a picture can show through: 1 hides it.
    pub panel_opacity: f32,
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
            art: String::new(),
            panel_opacity: 1.0,
            font: String::new(),
        }
    }
}

const BUILT_IN: [(&str, &str); 22] = [
    ("neon", include_str!("../../../themes/neon.json")),
    ("cyberpunk", include_str!("../../../themes/cyberpunk.json")),
    ("phosphor", include_str!("../../../themes/phosphor.json")),
    ("dracula", include_str!("../../../themes/dracula.json")),
    ("amber", include_str!("../../../themes/amber.json")),
    ("mono", include_str!("../../../themes/mono.json")),
    ("catppuccin-mocha", include_str!("../../../themes/catppuccin-mocha.json")),
    ("catppuccin-latte", include_str!("../../../themes/catppuccin-latte.json")),
    ("jetbrains-dark", include_str!("../../../themes/jetbrains-dark.json")),
    ("jetbrains-light", include_str!("../../../themes/jetbrains-light.json")),
    ("everforest-dark", include_str!("../../../themes/everforest-dark.json")),
    ("everforest-light", include_str!("../../../themes/everforest-light.json")),
    ("crimson", include_str!("../../../themes/crimson.json")),
    ("sakura", include_str!("../../../themes/sakura.json")),
    ("arc", include_str!("../../../themes/arc.json")),
    ("scanner", include_str!("../../../themes/scanner.json")),
    ("samurai", include_str!("../../../themes/samurai.json")),
    ("lava", include_str!("../../../themes/lava.json")),
    ("synthwave", include_str!("../../../themes/synthwave.json")),
    ("aurora", include_str!("../../../themes/aurora.json")),
    ("rain", include_str!("../../../themes/rain.json")),
    ("deep", include_str!("../../../themes/deep.json")),
];

impl Theme {
    pub fn parse(id: &str, json: &str) -> Result<Self, serde_json::Error> {
        let theme: Self = serde_json::from_str(json)?;
        Ok(Self { id: id.into(), ..theme })
    }
}

/// The id of the theme made from colours picked off the wallpaper.
pub const WALLPAPER: &str = "wallpaper";

/// A picked colour, made bright enough to read on a dark card.
fn accent(picked: Rgb) -> Rgb {
    let (hue, saturation, light) = picked.hsl();
    // A grey stays grey; anything with a colour keeps at least some of it.
    let saturation = if saturation < 0.12 { saturation } else { saturation.max(0.35) };
    let mut light = light.clamp(0.45, 0.78);
    let mut colour = Rgb::from_hsl(hue, saturation, light);
    // Pure blue and the like look dark at any given lightness.
    while colour.luminance() < 0.2 && light < 0.9 {
        light += 0.02;
        colour = Rgb::from_hsl(hue, saturation, light);
    }
    colour
}

/// A dark theme in the wallpaper's colours. The first colour tints everything
/// and starts the dials; they end in the second, or in a neighbouring hue.
pub fn wallpaper(main: Rgb, second: Option<Rgb>) -> Theme {
    let (hue, saturation, _) = main.hsl();
    let tint = |share: f32, light: f32| Rgb::from_hsl(hue, saturation.min(0.7) * share, light);
    let arc_from = accent(main);
    let arc_to = accent(second.unwrap_or_else(|| {
        let (hue, saturation, light) = arc_from.hsl();
        Rgb::from_hsl((hue + 40.0) % 360.0, saturation, light)
    }));
    Theme {
        id: WALLPAPER.into(),
        name: "Wallpaper".into(),
        background: tint(0.7, 0.022),
        panel: tint(0.7, 0.065),
        border: tint(0.7, 0.23),
        text: tint(1.0, 0.95),
        dim: tint(0.55, 0.71),
        track: tint(0.7, 0.17),
        arc_from,
        arc_to,
        button: tint(0.7, 0.11),
        button_hover: tint(0.75, 0.24),
        glow: 0.22,
        ..Theme::default()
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
        assert_eq!(
            names,
            [
                "Neon", "Cyberpunk", "Phosphor", "Dracula", "Amber VFD", "Mono",
                "Catppuccin Mocha", "Catppuccin Latte", "JetBrains Dark", "JetBrains Light",
                "Everforest Dark", "Everforest Light", "Crimson", "Sakura", "Arc HUD", "Night Scanner", "Samurai", "Lava", "Synthwave", "Aurora",
                "Digital Rain", "Deep Sea"
            ]
        );
    }

    #[test]
    fn themes_with_artwork_can_still_be_read() {
        let contrast = |a: Rgb, b: Rgb| (a.luminance() + 0.05) / (b.luminance() + 0.05);
        for theme in with_folder(None).into_iter().filter(|t| !t.art.is_empty()) {
            assert!(theme.panel_opacity < 1.0, "{} hides its picture", theme.id);
            for surface in [theme.panel, theme.background, theme.button] {
                assert!(contrast(theme.text, surface) > 10.0, "{} text", theme.id);
                assert!(contrast(theme.dim, surface) > 4.5, "{} dim", theme.id);
            }
        }
    }

    #[test]
    fn editor_themes_can_be_read_light_or_dark() {
        let contrast = |a: Rgb, b: Rgb| {
            let (a, b) = (a.luminance() + 0.05, b.luminance() + 0.05);
            a.max(b) / a.min(b)
        };
        let editor = ["catppuccin-", "jetbrains-", "everforest-"];
        let themes = with_folder(None);
        let themes: Vec<_> =
            themes.iter().filter(|t| editor.iter().any(|name| t.id.starts_with(name))).collect();
        assert_eq!(themes.len(), 6);
        for theme in themes {
            for surface in [theme.panel, theme.button] {
                assert!(contrast(theme.text, surface) > 4.5, "{} text", theme.id);
            }
            assert!(contrast(theme.dim, theme.panel) > 3.5, "{} dim", theme.id);
        }
    }

    #[test]
    fn any_picked_colour_makes_a_readable_theme() {
        let contrast = |a: Rgb, b: Rgb| (a.luminance() + 0.05) / (b.luminance() + 0.05);
        let picks = [
            Rgb(0, 0, 0),
            Rgb(255, 255, 255),
            Rgb(0, 0, 255),
            Rgb(128, 128, 128),
            Rgb(255, 230, 0),
            Rgb(20, 40, 25),
            Rgb(200, 30, 30),
        ];
        for main in picks {
            for second in picks.map(Some).into_iter().chain([None]) {
                let theme = wallpaper(main, second);
                for surface in [theme.panel, theme.button] {
                    assert!(contrast(theme.text, surface) > 10.0, "{main:?} text");
                    assert!(contrast(theme.dim, surface) > 4.5, "{main:?} dim");
                }
                for arc in [theme.arc_from, theme.arc_to] {
                    assert!(contrast(arc, theme.panel) > 3.5, "{main:?} {second:?} arc {arc:?}");
                }
            }
        }
    }

    #[test]
    fn picked_colours_are_kept_as_they_are_when_they_can_be() {
        let orange = Rgb(0xe8, 0x8a, 0x2c);
        let teal = Rgb(0x2c, 0xc4, 0xb8);
        let theme = wallpaper(orange, Some(teal));
        let near = |a: Rgb, b: Rgb| {
            a.0.abs_diff(b.0) <= 2 && a.1.abs_diff(b.1) <= 2 && a.2.abs_diff(b.2) <= 2
        };
        assert!(near(theme.arc_from, orange) && near(theme.arc_to, teal), "{theme:?}");
        assert_eq!(Rgb::parse(&orange.hex()), Some(orange));
        assert_eq!(wallpaper(Rgb(128, 128, 128), None).arc_from.hsl().1, 0.0);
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
        assert_eq!(themes.len(), 23);
        assert_eq!(themes[0].name, "My neon");
        assert_eq!((themes[22].id.as_str(), themes[22].text), ("zed", Rgb(1, 2, 3)));
    }
}
