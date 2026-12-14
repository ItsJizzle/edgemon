//! What is playing on macOS. macOS only tells Apple's own programs, so this has
//! Apple's `/usr/bin/perl` load a small library of ours (`mac/nowplaying.m`) and
//! talks to it over a pipe. It runs on its own thread, only asks while the strip
//! wants to know, and a macOS update could stop it working.
//!
//! The packaged app carries the library in `Contents/Frameworks`; a build run
//! from the source folder uses the one cargo made.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;

use base64::Engine;
use serde::Deserialize;

use crate::media::{decode_art, Art, Control, Playing};

/// Where cargo put the library when this was built.
const BUILT: &str = env!("EDGEMON_MEDIA_LIB");
/// Loads the library named after it and hands over to it.
const PERL: &str = r#"
    my $library = DynaLoader::dl_load_file($ARGV[0], 0) or die DynaLoader::dl_error() . "\n";
    my $symbol = DynaLoader::dl_find_symbol($library, "edgemon_media") or die "no entry point\n";
    DynaLoader::dl_install_xsub("main::media", $symbol);
    media();
"#;
/// A helper that keeps dying is not started again after this many tries.
const STARTS: u32 = 3;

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
        let mut helper = Helper::default();
        let mut last: Option<Option<Playing>> = None;
        for request in requests {
            if let Request::Control(control) = request {
                helper.ask(match control {
                    Control::Previous => "previous",
                    Control::PlayPause => "toggle",
                    Control::Next => "next",
                });
                // Give the player a moment before asking what it did.
                std::thread::sleep(Duration::from_millis(150));
            }
            let now = helper.read();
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
    Helper::default().read()
}

/// The running helper. Its input closes when EdgeMon ends, which ends it too.
struct Process {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn library() -> PathBuf {
    let packaged = std::env::current_exe()
        .ok()
        .and_then(|program| Some(program.parent()?.parent()?.join("Frameworks/media.dylib")))
        .filter(|path| path.is_file());
    packaged.unwrap_or_else(|| PathBuf::from(BUILT))
}

fn start() -> Option<Process> {
    let mut child = Command::new("/usr/bin/perl")
        .args(["-MDynaLoader", "-e", PERL])
        .arg(library())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| eprintln!("edgemon: music card unavailable: {error}"))
        .ok()?;
    let input = child.stdin.take()?;
    let output = BufReader::new(child.stdout.take()?);
    Some(Process { child, input, output })
}

#[derive(Default)]
struct Helper {
    process: Option<Process>,
    starts: u32,
    answered: bool,
    /// The picture on the card. The helper sends each one only once.
    art: Option<Art>,
}

impl Helper {
    /// Send one word and wait for the line that answers it.
    fn ask(&mut self, word: &str) -> Option<String> {
        // One that has never answered is probably being blocked by macOS, which
        // would warn again at every try.
        let tries = if self.answered { STARTS } else { 1 };
        if self.process.is_none() && self.starts < tries {
            self.starts += 1;
            self.process = start();
        }
        let process = self.process.as_mut()?;
        let mut line = String::new();
        let answered = writeln!(process.input, "{word}").is_ok()
            && process.output.read_line(&mut line).is_ok_and(|length| length > 0);
        if !answered {
            self.process = None;
            return None;
        }
        self.starts = 0;
        self.answered = true;
        Some(line)
    }

    fn read(&mut self) -> Option<Playing> {
        let line = self.ask("get")?;
        let reply: Reply = serde_json::from_str(&line).ok()?;
        self.playing(reply)
    }

    fn playing(&mut self, reply: Reply) -> Option<Playing> {
        let title = reply.title?;
        if title.is_empty() && !reply.playing {
            return None;
        }
        let id = reply.art_id.as_deref().map(number);
        if let (Some(id), Some(sent)) = (id, reply.art) {
            let bytes = base64::engine::general_purpose::STANDARD.decode(sent).ok();
            self.art = bytes.and_then(|bytes| decode_art(bytes, id));
        }
        Some(Playing {
            player: reply.player,
            title: if title.is_empty() { "Unknown title".into() } else { title },
            artist: reply.artist,
            playing: reply.playing,
            can_previous: reply.previous,
            can_play_pause: reply.toggle,
            can_next: reply.next,
            // Never the last song's picture on this one.
            art: self.art.clone().filter(|art| Some(art.id) == id),
        })
    }
}

fn number(name: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    name.hash(&mut hasher);
    hasher.finish()
}

/// The helper's answer. All of it is missing when nothing is playing.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Reply {
    player: String,
    title: Option<String>,
    artist: String,
    playing: bool,
    previous: bool,
    next: bool,
    toggle: bool,
    art_id: Option<String>,
    art: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(line: &str) -> Reply {
        serde_json::from_str(line).expect("an answer")
    }

    /// A 1 x 1 PNG.
    const DOT: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==";

    #[test]
    fn nothing_playing_leaves_the_card_empty() {
        assert_eq!(Helper::default().playing(reply("{}")), None);
    }

    #[test]
    fn a_picture_stays_with_its_own_song() {
        let mut helper = Helper::default();
        let first = format!(r#"{{"title":"One","playing":true,"art_id":"a","art":"{DOT}"}}"#);
        assert!(helper.playing(reply(&first)).unwrap().art.is_some());
        // Sent once; still there for the same song, gone for another.
        let same = reply(r#"{"title":"One","art_id":"a"}"#);
        assert!(helper.playing(same).unwrap().art.is_some());
        let next = reply(r#"{"title":"Two","art_id":"b"}"#);
        assert!(helper.playing(next).unwrap().art.is_none());
    }

    #[test]
    fn a_dead_helper_is_given_up_on() {
        for (starts, answered) in [(STARTS, true), (1, false)] {
            let mut helper = Helper { starts, answered, ..Helper::default() };
            assert_eq!(helper.ask("get"), None);
            assert!(helper.process.is_none());
        }
    }
}
