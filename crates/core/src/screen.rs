//! What is known about a monitor, and whether EdgeMon should fill it.

use std::collections::BTreeMap;

/// A monitor, as much as the system says about it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Screen {
    pub name: String,
    /// Real pixels, not scaled points.
    pub pixels: (u32, u32),
    /// The size of the glass, if the monitor says.
    pub millimetres: Option<(u32, u32)>,
    /// The system's main screen, where that is known.
    pub primary: bool,
}

/// A slim screen is at least this many times longer than it is wide. Ultrawide
/// monitors stop short of it, but the widest of them do not, hence the size.
const SHAPE: u32 = 3;
/// A slim screen's short side is under this. A 49 inch super-ultrawide has the
/// same shape as a 14.5 inch case screen, and is about 34 cm tall.
const SHORT_MM: u32 = 200;
/// What to go by when a monitor does not say how big it is.
const SHORT_PIXELS: u32 = 800;

fn sorted((a, b): (u32, u32)) -> (u32, u32) {
    (a.max(b), a.min(b))
}

impl Screen {
    /// The short side in millimetres, if what the monitor says can be true.
    /// Cheap panels may report nothing, or a size of some other shape.
    fn short_mm(&self) -> Option<u32> {
        let (long, short) = sorted(self.millimetres?);
        if !(20..=1000).contains(&short) || long > 3000 {
            return None;
        }
        let (wide, tall) = sorted(self.pixels);
        let glass = long as f32 / short as f32;
        let picture = wide as f32 / tall.max(1) as f32;
        (0.67..=1.5).contains(&(glass / picture)).then_some(short)
    }

    /// Shaped and sized like a case screen or bar display.
    pub fn is_slim(&self) -> bool {
        let (long, short) = sorted(self.pixels);
        if short == 0 || long < SHAPE * short {
            return false;
        }
        match self.short_mm() {
            Some(size) => size < SHORT_MM,
            None => short <= SHORT_PIXELS,
        }
    }

    /// Whether EdgeMon fills this screen: what was chosen for it, else whether
    /// it is slim.
    pub fn fills(&self, choices: &BTreeMap<String, bool>) -> bool {
        choices.get(&self.name).copied().unwrap_or_else(|| self.is_slim())
    }
}

/// Which screen EdgeMon goes on, and how.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Placement {
    /// `None` leaves it to the system.
    pub screen: Option<String>,
    pub fill: bool,
}

/// EdgeMon goes on the screen it was last put on (`wanted`), else the one the
/// system would open it on (`here`). It never moves to a screen because of its
/// shape: the shape only decides how it sits where it is.
pub fn place(
    screens: &[Screen],
    wanted: Option<&str>,
    here: Option<&str>,
    choices: &BTreeMap<String, bool>,
) -> Placement {
    let named = |name: Option<&str>| {
        screens.iter().find(|screen| Some(screen.name.as_str()) == name)
    };
    let only = match screens {
        [only] => Some(only),
        _ => None,
    };
    match named(wanted).or_else(|| named(here)).or(only) {
        Some(screen) => {
            Placement { screen: Some(screen.name.clone()), fill: screen.fills(choices) }
        }
        None => Placement { screen: wanted.map(String::from), fill: false },
    }
}

/// What looking at the desktop again calls for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Nothing,
    /// A screen came, went, was turned or changed size.
    Replace,
    /// The window was dragged to this screen.
    Moved(String),
}

/// Compare the screens the window was placed by with those there now. `on` is
/// the screen it was put on and `under` the one it is over; only a window with a
/// title bar can be dragged, and nothing happens while the button is held.
pub fn change(
    before: &[Screen],
    now: &[Screen],
    on: Option<&str>,
    under: Option<&str>,
    floating: bool,
    held: bool,
) -> Change {
    if held || now.is_empty() {
        Change::Nothing
    } else if before != now {
        Change::Replace
    } else {
        match (on, under) {
            (Some(on), Some(under)) if floating && on != under => Change::Moved(under.into()),
            _ => Change::Nothing,
        }
    }
}

/// The size of the glass from a monitor's EDID, which Windows keeps a copy of.
pub fn edid_millimetres(edid: &[u8]) -> Option<(u32, u32)> {
    if edid.len() < 128 || edid[..8] != [0, 255, 255, 255, 255, 255, 255, 0] {
        return None;
    }
    // The first timing block gives millimetres; it starts at 54 and has a
    // pixel clock unless it holds something else.
    let timing = &edid[54..72];
    if timing[0] != 0 || timing[1] != 0 {
        let wide = u32::from(timing[12]) | (u32::from(timing[14] & 0xF0) << 4);
        let tall = u32::from(timing[13]) | (u32::from(timing[14] & 0x0F) << 8);
        if wide > 0 && tall > 0 {
            return Some((wide, tall));
        }
    }
    // Else whole centimetres.
    let (wide, tall) = (u32::from(edid[21]), u32::from(edid[22]));
    (wide > 0 && tall > 0).then_some((wide * 10, tall * 10))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(name: &str, pixels: (u32, u32), millimetres: Option<(u32, u32)>) -> Screen {
        Screen { name: name.into(), pixels, millimetres, primary: false }
    }

    #[test]
    fn case_screens_are_slim_and_monitors_are_not() {
        let slim = [
            // Corsair Xeneon Edge 14.5 and Lian Li 8.8, either way up.
            screen("edge", (2560, 720), Some((355, 100))),
            screen("edge upright", (720, 2560), Some((355, 100))),
            screen("lian li", (1920, 480), Some((217, 54))),
            screen("lian li, no size", (480, 1920), None),
            // A size of another shape is not believed.
            screen("lying", (1920, 480), Some((1600, 900))),
        ];
        let monitors = [
            screen("16:9", (1920, 1080), Some((310, 174))),
            screen("21:9", (3440, 1440), Some((800, 335))),
            screen("49 inch 32:9", (5120, 1440), Some((1196, 336))),
            screen("49 inch, no size", (5120, 1440), None),
            screen("43 inch 32:10", (3840, 1200), Some((1052, 329))),
            screen("small 16:9", (1024, 600), Some((154, 86))),
            screen("nothing known", (0, 0), None),
        ];
        for one in &slim {
            assert!(one.is_slim(), "{}", one.name);
        }
        for one in &monitors {
            assert!(!one.is_slim(), "{}", one.name);
        }
    }

    #[test]
    fn edgemon_stays_put_until_moved_to_a_slim_screen() {
        let screens =
            [screen("main", (2560, 1440), None), screen("bar", (1920, 480), Some((217, 54)))];
        let mut choices = BTreeMap::new();
        let on = |name: &str, fill| Placement { screen: Some(name.into()), fill };
        let at = |wanted, here, choices: &_| place(&screens, wanted, here, choices);
        // Plugging in a slim screen does not take it off the main one.
        assert_eq!(at(None, Some("main"), &choices), on("main", false));
        assert_eq!(at(None, None, &choices), Placement::default());
        // Put there, or opened there by the system, it fills.
        assert_eq!(at(Some("bar"), Some("main"), &choices), on("bar", true));
        assert_eq!(at(None, Some("bar"), &choices), on("bar", true));
        // Its screen unplugged, it is a strip where the system puts it.
        assert_eq!(at(Some("gone"), Some("main"), &choices), on("main", false));
        choices.insert("bar".into(), false);
        assert_eq!(at(Some("bar"), None, &choices), on("bar", false));
        choices.insert("main".into(), true);
        assert_eq!(at(Some("main"), None, &choices), on("main", true));
        // With one screen, that is where it is.
        assert_eq!(place(&screens[1..], None, None, &BTreeMap::new()), on("bar", true));
    }

    #[test]
    fn a_turned_screen_or_a_dragged_window_is_noticed() {
        let across = [screen("main", (2560, 1440), None), screen("bar", (1920, 480), None)];
        let turned = [across[0].clone(), screen("bar", (480, 1920), None)];
        let (main, bar) = (Some("main"), Some("bar"));
        assert_eq!(change(&across, &across, main, main, true, false), Change::Nothing);
        assert_eq!(change(&across, &turned, main, main, false, false), Change::Replace);
        assert_eq!(change(&across, &across[..1], bar, main, true, false), Change::Replace);
        assert_eq!(change(&across, &across, main, bar, true, false), Change::Moved("bar".into()));
        // Not while it is still being dragged, and a docked strip is not.
        assert_eq!(change(&across, &across, main, bar, true, true), Change::Nothing);
        assert_eq!(change(&across, &across, main, bar, false, false), Change::Nothing);
    }

    #[test]
    fn reads_a_size_out_of_an_edid() {
        let mut edid = [0u8; 128];
        edid[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
        (edid[21], edid[22]) = (36, 10);
        assert_eq!(edid_millimetres(&edid), Some((360, 100)));
        // A timing block with 355 x 100.
        (edid[54], edid[66], edid[67], edid[68]) = (1, 0x63, 100, 0x10);
        assert_eq!(edid_millimetres(&edid), Some((355, 100)));
        assert_eq!(edid_millimetres(&edid[..20]), None);
        assert_eq!(edid_millimetres(&[0; 128]), None);
    }
}
