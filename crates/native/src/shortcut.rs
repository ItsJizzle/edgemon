//! The show and hide key on macOS and Windows: putting it in place, and
//! reading a new one off the keyboard. Linux leaves all of this to the desktop.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use iced::keyboard::{self, key};

/// Control + Option + E on a Mac, Ctrl + Alt + E on Windows.
pub fn usual() -> HotKey {
    HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyE)
}

/// The key saved in the settings, or the usual one.
pub fn saved(text: Option<&str>) -> HotKey {
    text.and_then(|text| text.parse().ok()).unwrap_or_else(usual)
}

/// What this system calls the modifier keys.
const NAMES: [&str; 4] = if cfg!(windows) {
    ["Ctrl", "Alt", "Shift", "Win"]
} else {
    ["Control", "Option", "Shift", "Command"]
};

/// The key as its user would say it.
pub fn words(key: HotKey) -> String {
    let mut words: Vec<String> = [
        (Modifiers::CONTROL, NAMES[0]),
        (Modifiers::ALT, NAMES[1]),
        (Modifiers::SHIFT, NAMES[2]),
        (Modifiers::META, NAMES[3]),
    ]
    .into_iter()
    .filter(|(held, _)| key.mods.contains(*held))
    .map(|(_, name)| name.to_string())
    .collect();
    let name = key.key.to_string();
    let short = ["Key", "Digit", "Arrow"].iter().find_map(|start| name.strip_prefix(start));
    words.push(short.unwrap_or(&name).to_string());
    words.join(" + ")
}

/// What a key press means while the menu is waiting for a new key.
#[derive(Debug, PartialEq)]
pub enum Press {
    Keys(HotKey),
    Cancel,
    /// Only a modifier so far.
    Wait,
    Refused(&'static str),
}

pub fn read(physical: key::Physical, held: keyboard::Modifiers) -> Press {
    let key::Physical::Code(code) = physical else {
        return Press::Refused("That key can't be used.");
    };
    // Both libraries name keys as the web does.
    let name = format!("{code:?}");
    let modifier = ["Control", "Shift", "Alt", "Super", "Meta"];
    if modifier.iter().any(|start| name.starts_with(start)) || name == "Fn" {
        return Press::Wait;
    }
    if name == "Escape" && held.is_empty() {
        return Press::Cancel;
    }
    let function = name.strip_prefix('F').is_some_and(|rest| rest.parse::<u8>().is_ok());
    // A letter on its own, or with Shift, would be taken from all typing.
    if !(held.control() || held.alt() || held.logo() || function) {
        return Press::Refused(if cfg!(windows) {
            "Hold Ctrl, Alt or the Windows key as well."
        } else {
            "Hold Control, Option or Command as well."
        });
    }
    let Ok(key) = name.parse::<HotKey>() else {
        return Press::Refused("That key can't be used. Try a letter, number or F key.");
    };
    let mut mods = Modifiers::empty();
    mods.set(Modifiers::CONTROL, held.control());
    mods.set(Modifiers::ALT, held.alt());
    mods.set(Modifiers::SHIFT, held.shift());
    mods.set(Modifiers::META, held.logo());
    Press::Keys(HotKey::new(Some(mods), key.key))
}

/// The registered key. It has to be made and used on the main thread.
pub struct Keys {
    manager: Option<GlobalHotKeyManager>,
    /// What is registered now.
    active: Option<HotKey>,
    /// Its number, for the thread that hears presses.
    heard: Arc<AtomicU32>,
}

impl Keys {
    pub fn new(pressed: impl Fn() + Send + Sync + 'static) -> Self {
        let heard = Arc::new(AtomicU32::new(0));
        let wanted = heard.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.id == wanted.load(Ordering::Relaxed) && event.state == HotKeyState::Pressed {
                pressed();
            }
        }));
        let manager = GlobalHotKeyManager::new()
            .map_err(|error| eprintln!("edgemon: hotkey unavailable: {error}"))
            .ok();
        Self { manager, active: None, heard }
    }

    /// The key in place now, if any.
    pub fn active(&self) -> Option<HotKey> {
        self.active
    }

    /// Swap to this key. If it cannot be had, there is no key afterwards.
    pub fn set(&mut self, key: HotKey) -> Result<(), String> {
        self.clear();
        let manager = self.manager.as_ref().ok_or("This computer offers no shortcut keys.")?;
        manager.register(key).map_err(|error| {
            eprintln!("edgemon: hotkey unavailable: {error}");
            format!("{} is not free. Try another.", words(key))
        })?;
        self.heard.store(key.id(), Ordering::Relaxed);
        self.active = Some(key);
        println!("edgemon: hotkey is {}", words(key));
        Ok(())
    }

    /// Let go of the key, so pressing it can be read as a new choice.
    pub fn clear(&mut self) {
        if let (Some(manager), Some(key)) = (&self.manager, self.active.take()) {
            let _ = manager.unregister(key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use key::{Code as Pressed, Physical};
    use keyboard::Modifiers as Held;

    fn press(code: Pressed, held: Held) -> Press {
        read(Physical::Code(code), held)
    }

    #[test]
    fn a_new_key_is_read_and_survives_saving() {
        let held = Held::CTRL | Held::SHIFT | Held::LOGO;
        let Press::Keys(key) = press(Pressed::Digit4, held) else {
            panic!("not taken");
        };
        let [control, _, shift, meta] = NAMES;
        assert_eq!(words(key), format!("{control} + {shift} + {meta} + 4"));
        assert_eq!(saved(Some(&key.into_string())), key);
        let usually = if cfg!(windows) { "Ctrl + Alt + E" } else { "Control + Option + E" };
        assert_eq!(words(saved(None)), usually);
        assert_eq!(saved(Some("nonsense")), usual());
        assert!(matches!(press(Pressed::F6, Held::empty()), Press::Keys(_)));
        assert!(matches!(press(Pressed::Space, Held::ALT), Press::Keys(_)));
    }

    #[test]
    fn keys_that_would_get_in_the_way_are_refused() {
        assert!(matches!(press(Pressed::KeyE, Held::empty()), Press::Refused(_)));
        assert!(matches!(press(Pressed::KeyE, Held::SHIFT), Press::Refused(_)));
        assert!(matches!(press(Pressed::Fn, Held::empty()), Press::Wait));
        assert_eq!(press(Pressed::ControlLeft, Held::CTRL), Press::Wait);
        assert_eq!(press(Pressed::Escape, Held::empty()), Press::Cancel);
    }
}
