//! What is playing on Windows, from the system's own media controls (the panel
//! by the volume slider). Spotify, browsers and most players report to it. It
//! runs on its own thread and only asks while the strip wants to know.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;

use windows::core::Result;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

use crate::media::{choose, decode_art, Art, Control, Playing};

/// A picture larger than this is not a song's cover.
const LARGEST: u64 = 8 << 20;
/// Players often change the picture a moment after the title, so it is looked
/// at again this many times.
const LOOKS: u8 = 3;

enum Request {
    Refresh,
    Control(Control),
}

/// The strip's end of the music thread.
#[derive(Clone)]
pub struct Remote(Sender<Request>);

impl Remote {
    /// Look again at what is playing.
    pub fn refresh(&self) {
        let _ = self.0.send(Request::Refresh);
    }

    /// Press a button on whatever is playing.
    pub fn control(&self, control: Control) {
        let _ = self.0.send(Request::Control(control));
    }
}

/// Start the music thread. `changed` is called whenever the card should change.
pub fn spawn<F>(changed: F) -> Remote
where
    F: Fn(Option<Playing>) + Send + 'static,
{
    let (sender, requests) = channel();
    std::thread::spawn(move || {
        let mut reader = Reader::new();
        let mut last: Option<Option<Playing>> = None;
        for request in requests {
            if let Request::Control(control) = request {
                reader.press(control);
                // Give the player a moment before asking what it did.
                std::thread::sleep(Duration::from_millis(150));
            }
            let now = reader.read();
            if last.as_ref() != Some(&now) {
                changed(now.clone());
                last = Some(now);
            }
        }
    });
    Remote(sender)
}

/// One look at what is playing, for `--sensors`.
pub fn read_once() -> Option<Playing> {
    std::thread::spawn(|| Reader::new().read()).join().ok().flatten()
}

/// The picture on the card, and which song it came with.
#[derive(Default)]
struct Cover {
    song: u64,
    art: Option<Art>,
    looks: u8,
}

struct Reader {
    manager: Option<Manager>,
    /// The player on the card, which the buttons reach.
    shown: Option<String>,
    cover: Cover,
    complained: bool,
}

/// Each player's session under its own name; two windows of one program are
/// numbered apart.
fn sessions(manager: &Manager) -> Result<Vec<(String, Session)>> {
    let mut seen: HashMap<String, u32> = HashMap::new();
    let mut found = Vec::new();
    for session in manager.GetSessions()? {
        let app = session.SourceAppUserModelId().map(|id| id.to_string()).unwrap_or_default();
        let count = seen.entry(app.clone()).or_default();
        *count += 1;
        let name = if *count > 1 { format!("{app}#{count}") } else { app };
        found.push((name, session));
    }
    Ok(found)
}

/// What the player says it is doing and can do.
fn state(name: &str, session: &Session) -> Result<Playing> {
    let playback = session.GetPlaybackInfo()?;
    let controls = playback.Controls()?;
    let playing = playback.PlaybackStatus()? == Status::Playing;
    Ok(Playing {
        player: name.to_string(),
        playing,
        can_previous: controls.IsPreviousEnabled()?,
        can_next: controls.IsNextEnabled()?,
        can_play_pause: controls.IsPlayPauseToggleEnabled()?
            || if playing { controls.IsPauseEnabled()? } else { controls.IsPlayEnabled()? },
        ..Playing::default()
    })
}

fn picture(reference: &IRandomAccessStreamReference) -> Result<Vec<u8>> {
    let stream = reference.OpenReadAsync()?.join()?;
    let size = stream.Size()?.min(LARGEST) as u32;
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    let loaded = reader.LoadAsync(size)?.join()?;
    let mut bytes = vec![0u8; loaded as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}

fn hash(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

impl Reader {
    fn new() -> Self {
        // SAFETY: once per thread, before any of the calls below.
        let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
        Self { manager: None, shown: None, cover: Cover::default(), complained: false }
    }

    fn manager(&mut self) -> Option<Manager> {
        if self.manager.is_none() {
            match Manager::RequestAsync().and_then(|asking| asking.join()) {
                Ok(manager) => self.manager = Some(manager),
                Err(error) if !self.complained => {
                    println!("edgemon: music card unavailable: {error}");
                    self.complained = true;
                }
                Err(_) => {}
            }
        }
        self.manager.clone()
    }

    fn read(&mut self) -> Option<Playing> {
        let manager = self.manager()?;
        let found = match sessions(&manager) {
            Ok(found) => found,
            Err(_) => {
                // Asked for afresh next time.
                self.manager = None;
                return None;
            }
        };
        let players: Vec<Playing> =
            found.iter().filter_map(|(name, session)| state(name, session).ok()).collect();
        let mut chosen = choose(&players, self.shown.as_deref())?.clone();
        self.shown = Some(chosen.player.clone());
        let session = &found.iter().find(|(name, _)| *name == chosen.player)?.1;

        let properties = session.TryGetMediaPropertiesAsync().and_then(|asking| asking.join());
        let (title, artist, album, thumbnail) = match &properties {
            Ok(p) => (
                p.Title().map(|t| t.to_string()).unwrap_or_default(),
                p.Artist().map(|t| t.to_string()).unwrap_or_default(),
                p.AlbumTitle().map(|t| t.to_string()).unwrap_or_default(),
                p.Thumbnail().ok(),
            ),
            Err(_) => (String::new(), String::new(), String::new(), None),
        };
        if title.is_empty() && !chosen.playing {
            return None;
        }

        let song = hash((&chosen.player, &title, &artist, &album));
        if song != self.cover.song {
            self.cover = Cover { song, art: None, looks: 0 };
        }
        if self.cover.looks < LOOKS {
            self.cover.looks += 1;
            let bytes = thumbnail.and_then(|reference| picture(&reference).ok());
            if let Some(bytes) = bytes.filter(|bytes| !bytes.is_empty()) {
                let id = hash(&bytes);
                if self.cover.art.as_ref().map(|a| a.id) != Some(id) {
                    self.cover.art = decode_art(bytes, id);
                }
            }
        }

        chosen.title = if title.is_empty() { "Unknown title".into() } else { title };
        chosen.artist = artist;
        chosen.art = self.cover.art.clone();
        Some(chosen)
    }

    fn press(&mut self, control: Control) {
        let Some(manager) = self.manager() else { return };
        let Ok(found) = sessions(&manager) else { return };
        let Some((_, session)) = found.iter().find(|(name, _)| Some(name) == self.shown.as_ref())
        else {
            return;
        };
        let pressed = match control {
            Control::Previous => session.TrySkipPreviousAsync(),
            Control::PlayPause => session.TryTogglePlayPauseAsync(),
            Control::Next => session.TrySkipNextAsync(),
        };
        if let Err(error) = pressed.and_then(|asking| asking.join()) {
            println!("edgemon: the player did not take the button: {error}");
        }
    }
}
