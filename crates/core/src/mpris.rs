//! Media players on Linux, over the MPRIS D-Bus standard. Runs on its own
//! thread and only talks to players when asked, so a hidden strip costs nothing.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io::{Error, ErrorKind};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::Duration;

use zbus::{OwnedVariant, Variant};
use zbus::Connection;

use crate::media::{choose, Art, Control, Playing};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const BUS: &str = "org.freedesktop.DBus";
/// A player that does not answer in this long is skipped.
const WAIT: Duration = Duration::from_millis(500);
/// Pictures bigger than this are not opened.
const MAX_ART_BYTES: u64 = 8 << 20;
/// Spotify gives its cover art as a web link. This is the only address EdgeMon
/// ever connects to.
const SPOTIFY_ART: &str = "https://i.scdn.co/image/";
/// Longest side of the picture kept in memory.
const ART_SIDE: u32 = 256;

enum Request {
    Refresh,
    Control(Control),
}

/// The strip's end of the media thread.
#[derive(Clone)]
pub struct Remote(Sender<Request>);

impl Remote {
    /// Look again at what is playing.
    pub fn refresh(&self) {
        let _ = self.0.send(Request::Refresh);
    }

    /// Press a button on the player that is on the card.
    pub fn control(&self, control: Control) {
        let _ = self.0.send(Request::Control(control));
    }
}

/// Start the media thread. `changed` is called whenever the card should change.
pub fn spawn<F>(changed: F) -> Remote
where
    F: Fn(Option<Playing>) + Send + 'static,
{
    let (sender, requests) = channel();
    std::thread::spawn(move || {
        let Some(runtime) = runtime() else { return };
        let connection = match runtime.block_on(Connection::session()) {
            Ok(connection) => connection,
            Err(error) => return eprintln!("edgemon: media card unavailable: {error}"),
        };
        let mut players = Players::new(connection);
        let mut last: Option<Option<Playing>> = None;
        for request in requests {
            if let Request::Control(control) = request {
                runtime.block_on(players.press(control));
                // Give the player a moment before asking what it did.
                std::thread::sleep(Duration::from_millis(150));
            }
            let now = runtime.block_on(players.read());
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
    let runtime = runtime()?;
    runtime.block_on(async { Players::new(Connection::session().await.ok()?).read().await })
}

fn runtime() -> Option<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| eprintln!("edgemon: media card unavailable: {error}"))
        .ok()
}

struct Players {
    connection: Connection,
    /// The player on the card.
    shown: Option<String>,
    /// The last picture asked for, so it is not decoded every second, and so
    /// one that failed is not tried again until the song changes.
    art: Option<(u64, Option<Art>)>,
}

impl Players {
    fn new(connection: Connection) -> Self {
        Self { connection, shown: None, art: None }
    }

    async fn call<B>(
        &self,
        to: &str,
        path: &str,
        interface: &str,
        method: &str,
        body: &B,
    ) -> Option<zbus::Message>
    where
        B: serde::ser::Serialize + zbus::zvariant::DynamicType,
    {
        let call = self.connection.call_method(Some(to), path, Some(interface), method, body);
        tokio::time::timeout(WAIT, call).await.ok()?.ok()
    }

    async fn names(&self) -> Vec<String> {
        let reply = self.call(BUS, "/org/freedesktop/DBus", BUS, "ListNames", &()).await;
        let mut names: Vec<String> = reply
            .and_then(|reply| reply.body().deserialize().ok())
            .unwrap_or_default();
        // `playerctld` only repeats what another player says.
        names.retain(|n| n.strip_prefix(PREFIX).is_some_and(|rest| rest != "playerctld"));
        names.sort();
        names
    }

    async fn properties(&self, name: &str) -> Option<HashMap<String, OwnedVariant>> {
        let interface = "org.freedesktop.DBus.Properties";
        let reply = self.call(name, PATH, interface, "GetAll", &(PLAYER,)).await?;
        reply.body().deserialize().ok()
    }

    async fn read(&mut self) -> Option<Playing> {
        let mut found = Vec::new();
        let mut pictures = HashMap::new();
        for name in self.names().await {
            let Some(properties) = self.properties(&name).await else { continue };
            if let Some((playing, art_url)) = describe(name, properties) {
                pictures.insert(playing.player.clone(), art_url);
                found.push(playing);
            }
        }
        let mut playing = choose(&found, self.shown.as_deref()).cloned()?;
        self.shown = Some(playing.player.clone());
        let url = pictures.remove(&playing.player).flatten();
        playing.art = url.and_then(|url| self.picture(&url));
        Some(playing)
    }

    fn picture(&mut self, url: &str) -> Option<Art> {
        let mut hasher = DefaultHasher::new();
        url.hash(&mut hasher);
        let file = file_path(url);
        if let Some(path) = &file {
            // Some players reuse a file name for the next picture.
            let details = std::fs::metadata(path).ok()?;
            if !details.is_file() || details.len() > MAX_ART_BYTES {
                return None;
            }
            (details.len(), details.modified().ok()).hash(&mut hasher);
        } else if !is_spotify_art(url) {
            return None;
        }
        let id = hasher.finish();
        if self.art.as_ref().is_none_or(|(asked, _)| *asked != id) {
            let art = match &file {
                Some(path) => std::fs::read(path).ok().and_then(|bytes| decode(bytes, id).ok()),
                None => download(url).and_then(|bytes| decode(bytes, id).ok()),
            };
            self.art = Some((id, art));
        }
        self.art.as_ref().and_then(|(_, art)| art.clone())
    }

    async fn press(&self, control: Control) {
        let Some(player) = self.shown.as_deref() else { return };
        let method = match control {
            Control::Previous => "Previous",
            Control::PlayPause => "PlayPause",
            Control::Next => "Next",
        };
        self.call(player, PATH, PLAYER, method, &()).await;
    }
}

fn is_spotify_art(url: &str) -> bool {
    url.strip_prefix(SPOTIFY_ART)
        .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// Fetch a picture, giving up quickly. Redirects are not followed, so the
/// request cannot be sent anywhere else.
fn download(url: &str) -> Option<Vec<u8>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(3)))
        .build()
        .into();
    let mut response = agent.get(url).call().ok()?;
    response.body_mut().with_config().limit(MAX_ART_BYTES).read_to_vec().ok()
}

fn decode(bytes: Vec<u8>, id: u64) -> std::io::Result<Art> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(3000);
    limits.max_image_height = Some(3000);
    reader.limits(limits);
    let picture = reader
        .decode()
        .map_err(|error| Error::new(ErrorKind::InvalidData, error))?
        .thumbnail(ART_SIDE, ART_SIDE)
        .into_rgba8();
    let (width, height) = picture.dimensions();
    Ok(Art { id, width, height, pixels: Arc::new(picture.into_raw()) })
}

/// The path in a `file://` link, with `%20` and friends turned back.
fn file_path(url: &str) -> Option<std::path::PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let bytes = url.strip_prefix("file://")?.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let escaped = (bytes[at] == b'%')
            .then(|| bytes.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        out.push(escaped.unwrap_or(bytes[at]));
        at += if escaped.is_some() { 3 } else { 1 };
    }
    Some(std::ffi::OsString::from_vec(out).into())
}

fn text(value: Option<&OwnedVariant>) -> Option<String> {
    match value.map(|v| &**v)? {
        Variant::Str(text) => Some(text.to_string()),
        // Artists come as a list.
        Variant::Array(list) => {
            let names: Vec<String> = list
                .iter()
                .filter_map(|item| match item {
                    Variant::Str(text) => Some(text.to_string()),
                    _ => None,
                })
                .collect();
            Some(names.join(", "))
        }
        _ => None,
    }
}

/// What a player's properties say, and where its picture is. `None` for a player
/// with nothing loaded.
fn describe(
    name: String,
    mut properties: HashMap<String, OwnedVariant>,
) -> Option<(Playing, Option<String>)> {
    let status = text(properties.get("PlaybackStatus")).unwrap_or_default();
    let yes = |key: &str| {
        matches!(properties.get(key).map(|v| &**v), Some(Variant::Bool(true)))
    };
    let (can_previous, can_next) = (yes("CanGoPrevious"), yes("CanGoNext"));
    let can_play_pause = yes("CanPause") || yes("CanPlay");
    let song: HashMap<String, OwnedVariant> = properties
        .remove("Metadata")
        .and_then(|value| value.try_into().ok())
        .unwrap_or_default();
    let title = text(song.get("xesam:title")).unwrap_or_default();
    if title.is_empty() && status != "Playing" {
        return None;
    }
    let playing = Playing {
        title: if title.is_empty() { "Unknown title".into() } else { title },
        artist: text(song.get("xesam:artist")).unwrap_or_default(),
        playing: status == "Playing",
        can_previous,
        can_play_pause,
        can_next,
        art: None,
        player: name,
    };
    Some((playing, text(song.get("mpris:artUrl"))))
}

#[cfg(test)]
#[path = "mpris_tests.rs"]
mod tests;
