use crate::config::{Card, Edge};

/// A page of the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Cards,
    Themes,
    Position,
    Settings,
}

impl Page {
    /// In the order their buttons are stacked.
    pub const ALL: [Self; 4] = [Self::Cards, Self::Themes, Self::Position, Self::Settings];

    pub fn name(self) -> &'static str {
        match self {
            Self::Cards => "Cards",
            Self::Themes => "Themes",
            Self::Position => "Position",
            Self::Settings => "Settings",
        }
    }

    fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|page| page.name().eq_ignore_ascii_case(word))
    }
}

/// Everything that can change the strip, whether it comes from a button, the
/// command line or the hotkey.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Toggle,
    Show,
    Hide,
    Dock(Edge),
    NextEdge,
    TogglePin,
    ToggleReserve,
    NextSize,
    NextScreen,
    /// Fill the screen EdgeMon is on, or not; `None` goes by its shape.
    Fill(Option<bool>),
    /// A width picked directly, one of `THICKNESS`.
    Thickness(u32),
    /// A monitor picked directly, by its place in the desktop's list.
    Screen(usize),
    /// Open or close the menu.
    Menu,
    /// Open the menu at a page; the same page again closes it.
    Page(Page),
    /// Step what a card's dial shows: the next reading this computer has.
    Dial(Card),
    /// Show the lines under the dials, or the dials alone.
    Details,
    /// Switch the clock between 24 and 12 hours.
    ClockFormat,
    /// Show or hide a card.
    ToggleCard(Card),
    /// Draw a card as a line graph, or go back to its dial or list.
    Graph(Card),
    /// Move a card one place earlier.
    CardUp(Card),
    NextTheme,
    /// Open the colour picker for the wallpaper theme: its main colour, or
    /// with `true` its second.
    Pick(bool),
    /// Start a fan boost, or end it.
    Boost,
    /// Boost by itself when hot, on or off.
    FanAuto,
    /// Switch to the fan Mode after the one that is on.
    NextFanMode,
    Quit,
}

impl Command {
    /// `name` is the word without dashes; `value` is used by `dock`, `dial`, `graph`,
    /// `card`, `card-up`, `pick` and `fill`.
    pub fn parse(name: &str, value: Option<&str>) -> Option<Self> {
        Some(match name {
            "toggle" => Self::Toggle,
            "show" => Self::Show,
            "hide" => Self::Hide,
            "dock" => Self::Dock(Edge::parse(value?)?),
            "edge" => Self::NextEdge,
            "pin" => Self::TogglePin,
            "reserve" => Self::ToggleReserve,
            "size" => Self::NextSize,
            "screen" => Self::NextScreen,
            "fill" => Self::Fill(match value? {
                "auto" => None,
                "yes" => Some(true),
                "no" => Some(false),
                _ => return None,
            }),
            "thickness" => Self::Thickness(value?.parse().ok()?),
            "screen-number" => Self::Screen(value?.parse().ok()?),
            "menu" => Self::Menu,
            "page" => Self::Page(Page::parse(value?)?),
            "dial" => Self::Dial(Card::parse(value?)?),
            "cpu-dial" => Self::Dial(Card::Cpu),
            "gpu-dial" => Self::Dial(Card::Gpu),
            "details" => Self::Details,
            "clock" => Self::ClockFormat,
            "card" => Self::ToggleCard(Card::parse(value?)?),
            "graph" => Self::Graph(
                Card::parse(value?).filter(|card| Card::GRAPHABLE.contains(card))?,
            ),
            "card-up" => Self::CardUp(Card::parse(value?)?),
            "theme" => Self::NextTheme,
            "pick" => match value? {
                "main" => Self::Pick(false),
                "second" => Self::Pick(true),
                _ => return None,
            },
            "boost" => Self::Boost,
            "fan-auto" => Self::FanAuto,
            "next-fan-mode" => Self::NextFanMode,
            "quit" => Self::Quit,
            _ => return None,
        })
    }

    pub fn to_wire(self) -> String {
        match self {
            Self::Toggle => "toggle".into(),
            Self::Show => "show".into(),
            Self::Hide => "hide".into(),
            Self::Dock(edge) => format!("dock {}", edge.name()),
            Self::NextEdge => "edge".into(),
            Self::TogglePin => "pin".into(),
            Self::ToggleReserve => "reserve".into(),
            Self::NextSize => "size".into(),
            Self::NextScreen => "screen".into(),
            Self::Fill(None) => "fill auto".into(),
            Self::Fill(Some(true)) => "fill yes".into(),
            Self::Fill(Some(false)) => "fill no".into(),
            Self::Thickness(width) => format!("thickness {width}"),
            Self::Screen(number) => format!("screen-number {number}"),
            Self::Menu => "menu".into(),
            Self::Page(page) => format!("page {}", page.name().to_lowercase()),
            Self::Dial(card) => format!("dial {}", card.name()),
            Self::Details => "details".into(),
            Self::ClockFormat => "clock".into(),
            Self::ToggleCard(card) => format!("card {}", card.name()),
            Self::Graph(card) => format!("graph {}", card.name()),
            Self::CardUp(card) => format!("card-up {}", card.name()),
            Self::NextTheme => "theme".into(),
            Self::Pick(false) => "pick main".into(),
            Self::Pick(true) => "pick second".into(),
            Self::Boost => "boost".into(),
            Self::FanAuto => "fan-auto".into(),
            Self::NextFanMode => "next-fan-mode".into(),
            Self::Quit => "quit".into(),
        }
    }

    pub fn from_wire(line: &str) -> Option<Self> {
        let mut words = line.split_whitespace();
        Self::parse(words.next()?, words.next())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_survives_the_socket() {
        let all = [
            Command::Toggle,
            Command::Show,
            Command::Hide,
            Command::Dock(Edge::Top),
            Command::NextEdge,
            Command::TogglePin,
            Command::ToggleReserve,
            Command::NextSize,
            Command::NextScreen,
            Command::Thickness(140),
            Command::Screen(1),
            Command::Fill(None),
            Command::Fill(Some(true)),
            Command::Fill(Some(false)),
            Command::Menu,
            Command::Page(Page::Position),
            Command::Dial(Card::Ram),
            Command::Details,
            Command::ClockFormat,
            Command::ToggleCard(Card::Vram),
            Command::CardUp(Card::Processes),
            Command::Graph(Card::Network),
            Command::NextTheme,
            Command::Pick(false),
            Command::Pick(true),
            Command::Boost,
            Command::FanAuto,
            Command::NextFanMode,
            Command::Quit,
        ];
        for command in all {
            assert_eq!(Command::from_wire(&command.to_wire()), Some(command));
        }
    }

    #[test]
    fn nonsense_is_rejected() {
        assert_eq!(Command::from_wire(""), None);
        assert_eq!(Command::from_wire("dock sideways"), None);
        assert_eq!(Command::from_wire("dock"), None);
        assert_eq!(Command::from_wire("graph clock"), None);
    }
}
