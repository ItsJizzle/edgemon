//! Decides what a command does, so both builds behave the same way.

use std::path::PathBuf;

use crate::command::Command;
use crate::config::{Card, Config, Dial, THICKNESS};
use crate::theme::Rgb;

/// What the build has to do with its window after a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Nothing,
    Show,
    Hide,
    /// Close the window and open it again with the new settings.
    Rebuild,
    /// Open the colour picker; `true` is for the second colour. The answer
    /// comes back through `set_picked`.
    Pick(bool),
    Quit,
}

#[derive(Debug, Clone)]
pub struct Controller {
    pub config: Config,
    pub visible: bool,
    path: Option<PathBuf>,
    /// Theme ids, in the order `NextTheme` steps through them.
    pub themes: Vec<String>,
}

impl Controller {
    pub fn new(config: Config, path: Option<PathBuf>) -> Self {
        let mut themes: Vec<String> =
            crate::theme::all().into_iter().map(|theme| theme.id).collect();
        if config.wallpaper_theme().is_some() {
            themes.push(crate::theme::WALLPAPER.into());
        }
        Self { config, visible: true, path, themes }
    }

    pub fn load(variant: &str) -> Self {
        let path = Config::path(variant);
        let config = path.as_deref().map(Config::load).unwrap_or_default();
        Self::new(config, path)
    }

    /// Stepping a dial needs to know which readings exist, so the app works
    /// out the next one and sets it here.
    pub fn set_dial(&mut self, card: Card, dial: Dial) {
        let before = self.config.clone();
        self.config.set_dial(card, dial);
        if self.config != before {
            self.save();
        }
    }

    /// A card was dragged onto another: it takes that one's place, and those
    /// between move up or back to make room.
    pub fn move_card(&mut self, card: Card, onto: Card) {
        let cards = &mut self.config.cards;
        let at = |wanted| cards.iter().position(|c| *c == wanted);
        let (Some(from), Some(to)) = (at(card), at(onto)) else {
            return;
        };
        if from != to {
            let card = cards.remove(from);
            cards.insert(to, card);
            self.save();
        }
    }

    /// The Mac's show and hide key, as text; `None` is the usual one.
    pub fn set_hotkey(&mut self, keys: Option<String>) {
        if self.config.hotkey != keys {
            self.config.hotkey = keys;
            self.save();
        }
    }

    /// Choose a theme by its id. One that is not there changes nothing.
    pub fn set_theme(&mut self, id: &str) {
        if self.themes.iter().any(|theme| theme == id) && self.config.theme != id {
            self.config.theme = id.into();
            self.save();
        }
    }

    /// A colour came back from the picker: remember it and show the result.
    pub fn set_picked(&mut self, second: bool, colour: Rgb) {
        // Without a main colour there is no theme, so the first pick is that.
        if second && self.config.wallpaper_main.is_some() {
            self.config.wallpaper_second = Some(colour.hex());
        } else {
            self.config.wallpaper_main = Some(colour.hex());
        }
        let id = crate::theme::WALLPAPER;
        if !self.themes.iter().any(|theme| theme == id) {
            self.themes.push(id.into());
        }
        self.config.theme = id.into();
        self.save();
    }

    /// Fill `screen`, the one EdgeMon is on, or not; `None` goes by its
    /// shape. EdgeMon stays on it either way.
    pub fn set_fill(&mut self, screen: &str, choice: Option<bool>) -> Effect {
        let before = self.config.clone();
        self.config.monitor = Some(screen.into());
        match choice {
            Some(fill) => self.config.fill.insert(screen.into(), fill),
            None => self.config.fill.remove(screen),
        };
        if self.config == before {
            return Effect::Nothing;
        }
        self.save();
        if self.visible {
            Effect::Rebuild
        } else {
            self.set_visible(true)
        }
    }

    /// Keep to `screen` from now on.
    pub fn remember_screen(&mut self, screen: &str) {
        if self.config.monitor.as_deref() != Some(screen) {
            self.config.monitor = Some(screen.into());
            self.save();
        }
    }

    /// The window has been dragged to `screen`. It only changes how it sits
    /// there if that screen is one to fill.
    pub fn moved_to(&mut self, screen: &str, fills: bool) -> Effect {
        self.remember_screen(screen);
        if fills {
            Effect::Rebuild
        } else {
            Effect::Nothing
        }
    }

    /// `screens` lists the monitor names the desktop reports.
    pub fn apply(&mut self, command: Command, screens: &[String]) -> Effect {
        match command {
            Command::Toggle => return self.set_visible(!self.visible),
            Command::Show => return self.set_visible(true),
            Command::Hide => return self.set_visible(false),
            Command::Quit => return Effect::Quit,
            Command::Pick(second) if self.visible => return Effect::Pick(second),
            _ => {}
        }

        let before = self.config.clone();
        match command {
            Command::Dock(edge) => {
                self.config.edge = edge;
                self.config.pinned = true;
            }
            Command::NextEdge => self.config.edge = self.config.edge.next(),
            Command::TogglePin => self.config.pinned = !self.config.pinned,
            Command::ToggleReserve => self.config.reserve = !self.config.reserve,
            Command::NextSize => {
                self.config.thickness = THICKNESS
                    .into_iter()
                    .find(|size| *size > self.config.thickness)
                    .unwrap_or(THICKNESS[0]);
            }
            Command::NextScreen if screens.len() > 1 => {
                let current = self.config.monitor.as_ref();
                let next = current
                    .and_then(|name| screens.iter().position(|s| s == name))
                    .map_or(0, |index| (index + 1) % screens.len());
                self.config.monitor = Some(screens[next].clone());
            }
            Command::Thickness(width) if THICKNESS.contains(&width) => {
                self.config.thickness = width;
            }
            Command::Screen(number) => {
                if let Some(name) = screens.get(number) {
                    self.config.monitor = Some(name.clone());
                }
            }
            Command::Details => self.config.details = !self.config.details,
            Command::ClockFormat => self.config.clock_12h = !self.config.clock_12h,
            Command::FanAuto => self.config.fan_auto = !self.config.fan_auto,
            Command::ToggleCard(card) => {
                let cards = &mut self.config.cards;
                match cards.iter().position(|c| *c == card) {
                    Some(index) => {
                        cards.remove(index);
                    }
                    None => cards.push(card),
                }
            }
            Command::Graph(card) => {
                let graphs = &mut self.config.graphs;
                match graphs.iter().position(|c| *c == card) {
                    Some(index) => {
                        graphs.remove(index);
                    }
                    None => graphs.push(card),
                }
            }
            Command::CardUp(card) => {
                let cards = &mut self.config.cards;
                if let Some(index) = cards.iter().position(|c| *c == card).filter(|i| *i > 0) {
                    cards.swap(index, index - 1);
                }
            }
            Command::NextTheme if !self.themes.is_empty() => {
                let next = self
                    .themes
                    .iter()
                    .position(|id| *id == self.config.theme)
                    .map_or(0, |index| (index + 1) % self.themes.len());
                self.config.theme = self.themes[next].clone();
            }
            _ => {}
        }
        if self.config == before {
            return Effect::Nothing;
        }
        self.save();

        // Themes, dials and cards only change what is drawn, so the window can stay.
        if matches!(
            command,
            Command::Details
                | Command::ClockFormat
                | Command::FanAuto
                | Command::ToggleCard(_)
                | Command::Graph(_)
                | Command::CardUp(_)
                | Command::NextTheme
        ) {
            return Effect::Nothing;
        }
        if self.visible {
            Effect::Rebuild
        } else {
            self.set_visible(true)
        }
    }

    fn set_visible(&mut self, visible: bool) -> Effect {
        if self.visible == visible {
            return Effect::Nothing;
        }
        self.visible = visible;
        if visible {
            Effect::Show
        } else {
            Effect::Hide
        }
    }

    fn save(&self) {
        if let Some(path) = &self.path {
            if let Err(error) = self.config.save(path) {
                eprintln!("edgemon: settings not saved: {error}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Card, Dial, Edge};

    #[test]
    fn filling_is_chosen_for_the_screen_edgemon_is_on() {
        let mut c = Controller::new(Config::default(), None);
        assert_eq!(c.set_fill("bar", Some(false)), Effect::Rebuild);
        assert_eq!(c.config.fill.get("bar"), Some(&false));
        assert_eq!(c.config.monitor.as_deref(), Some("bar"), "it stays on that screen");
        assert_eq!(c.set_fill("bar", Some(false)), Effect::Nothing);
        assert_eq!(c.set_fill("bar", None), Effect::Rebuild);
        assert!(c.config.fill.is_empty());
    }

    #[test]
    fn a_dragged_window_is_remembered_and_changes_only_on_a_screen_to_fill() {
        let mut c = Controller::new(Config::default(), None);
        assert_eq!(c.moved_to("main", false), Effect::Nothing);
        assert_eq!(c.config.monitor.as_deref(), Some("main"));
        assert_eq!(c.moved_to("bar", true), Effect::Rebuild);
        assert_eq!(c.config.monitor.as_deref(), Some("bar"));
    }

    #[test]
    fn a_picked_colour_selects_the_wallpaper_theme() {
        let mut c = controller();
        c.set_theme("wallpaper");
        assert_eq!(c.config.theme, "neon", "not there before a colour is picked");
        assert_eq!(c.apply(Command::Pick(false), &[]), Effect::Pick(false));
        c.set_picked(true, Rgb(10, 200, 30));
        assert_eq!(c.config.wallpaper_main.as_deref(), Some("#0ac81e"));
        assert_eq!(c.config.theme, "wallpaper");
        c.set_picked(true, Rgb(1, 2, 3));
        assert_eq!(c.config.wallpaper_second.as_deref(), Some("#010203"));
        c.set_theme("mono");
        c.set_theme("wallpaper");
        assert_eq!(c.config.theme, "wallpaper");
    }

    fn controller() -> Controller {
        Controller::new(Config::default(), None)
    }

    #[test]
    fn toggle_hides_then_shows() {
        let mut c = controller();
        assert_eq!(c.apply(Command::Toggle, &[]), Effect::Hide);
        assert_eq!(c.apply(Command::Toggle, &[]), Effect::Show);
    }

    #[test]
    fn changes_rebuild_and_bring_a_hidden_strip_back() {
        let mut c = controller();
        assert_eq!(c.apply(Command::Dock(Edge::Top), &[]), Effect::Rebuild);
        assert_eq!(c.apply(Command::Dock(Edge::Top), &[]), Effect::Nothing);
        c.apply(Command::Hide, &[]);
        assert_eq!(c.apply(Command::NextSize, &[]), Effect::Show);
    }

    #[test]
    fn processor_dials_start_on_temperature_and_memory_on_use() {
        let mut c = controller();
        assert_eq!((c.config.cpu_dial, c.config.gpu_dial), (Dial::Temp, Dial::Temp));
        assert_eq!(c.config.dial(Card::Ram), Some(Dial::Load));
        c.set_dial(Card::Ram, Dial::Temp);
        assert_eq!(c.config.dial(Card::Ram), Some(Dial::Temp));
        assert_eq!(c.config.dial(Card::Clock), None);
    }

    #[test]
    fn cards_can_be_hidden_added_back_and_moved() {
        let mut c = controller();
        c.apply(Command::ToggleCard(Card::Gpu), &[]);
        assert!(!c.config.cards.contains(&Card::Gpu));
        c.apply(Command::ToggleCard(Card::Gpu), &[]);
        assert_eq!(c.config.cards.last(), Some(&Card::Gpu));
        c.apply(Command::CardUp(Card::Ram), &[]);
        assert_eq!(c.config.cards[..4], [Card::Clock, Card::Media, Card::Ram, Card::Cpu]);
        c.apply(Command::CardUp(Card::Ram), &[]);
        c.apply(Command::CardUp(Card::Ram), &[]);
        assert_eq!(c.config.cards[0], Card::Ram);
    }

    #[test]
    fn theme_steps_round_the_list() {
        let mut c = controller();
        c.themes = vec!["neon".into(), "mono".into()];
        assert_eq!(c.apply(Command::NextTheme, &[]), Effect::Nothing);
        assert_eq!(c.config.theme, "mono");
        c.apply(Command::NextTheme, &[]);
        assert_eq!(c.config.theme, "neon");
    }

    #[test]
    fn size_cycles_through_the_presets() {
        let mut c = controller();
        let sizes: Vec<u32> = (0..5)
            .map(|_| {
                c.apply(Command::NextSize, &[]);
                c.config.thickness
            })
            .collect();
        assert_eq!(sizes, [140, 210, 280, 72, 96]);
    }

    #[test]
    fn screen_needs_two_monitors() {
        let mut c = controller();
        assert_eq!(c.apply(Command::NextScreen, &["DP-1".into()]), Effect::Nothing);
        let two = ["DP-1".to_string(), "HDMI-A-1".to_string()];
        c.apply(Command::NextScreen, &two);
        assert_eq!(c.config.monitor.as_deref(), Some("DP-1"));
        c.apply(Command::NextScreen, &two);
        assert_eq!(c.config.monitor.as_deref(), Some("HDMI-A-1"));
    }
}
