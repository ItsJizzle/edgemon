//! A pretend player on a private message bus, so nothing here touches the real
//! players on the desktop. Skipped where `dbus-daemon` is not installed.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use zbus::connection::Builder;

use super::*;

struct Fake(Arc<Mutex<Vec<&'static str>>>, String);

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl Fake {
    fn previous(&self) {
        self.0.lock().unwrap().push("Previous");
    }

    fn play_pause(&self) {
        self.0.lock().unwrap().push("PlayPause");
    }

    fn next(&self) {
        self.0.lock().unwrap().push("Next");
    }

    #[zbus(property)]
    fn playback_status(&self) -> String {
        "Playing".into()
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedVariant> {
        let owned = |value: Variant| value.try_to_owned().unwrap();
        HashMap::from([
            ("xesam:title".into(), owned(Variant::from("Song"))),
            ("xesam:artist".into(), owned(Variant::from(vec!["One", "Two"]))),
            ("mpris:artUrl".into(), owned(Variant::from(self.1.as_str()))),
        ])
    }
}

struct Bus(Child);

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn reads_a_player_and_presses_its_buttons() {
    let Ok(child) = Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--print-address"])
        .stdout(Stdio::piped())
        .spawn()
    else {
        eprintln!("skipped: no dbus-daemon");
        return;
    };
    let mut bus = Bus(child);
    let mut address = String::new();
    BufReader::new(bus.0.stdout.take().unwrap()).read_line(&mut address).unwrap();
    let address = address.trim();

    // A picture with a space in its name, as a link would give it.
    let folder = std::env::temp_dir().join(format!("edgemon-art-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    image::RgbImage::new(600, 300).save(folder.join("cover art.png")).unwrap();
    let url = format!("file://{}/cover%20art.png", folder.display());

    let pressed = Arc::new(Mutex::new(Vec::new()));
    // Multi-threaded, so the pretend player answers while the test waits.
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let _player = Builder::address(address)
            .serve_at(PATH, Fake(pressed.clone(), url))
            .name("org.mpris.MediaPlayer2.fake")
            .build()
            .await
            .unwrap();
        let connection = Builder::address(address).build().await.unwrap();
        let mut players = Players::new(connection);

        let playing = players.read().await.expect("the fake player");
        assert_eq!(playing.title, "Song");
        assert_eq!(playing.artist, "One, Two");
        assert!(playing.playing && playing.can_next && playing.can_play_pause);
        assert!(!playing.can_previous);
        let art = playing.art.expect("its picture");
        assert_eq!((art.width, art.height), (256, 128));

        players.press(Control::PlayPause).await;
        players.press(Control::Next).await;
    });
    assert_eq!(*pressed.lock().unwrap(), ["PlayPause", "Next"]);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn only_spotify_pictures_are_downloaded() {
    assert!(is_spotify_art("https://i.scdn.co/image/ab67616d0000b273"));
    for url in [
        "http://i.scdn.co/image/ab67",
        "https://i.scdn.co.example.com/image/ab67",
        "https://example.com/image/ab67",
        "https://i.scdn.co/image/",
        "https://i.scdn.co/image/../x",
        "https://i.scdn.co/image/ab?u=x",
    ] {
        assert!(!is_spotify_art(url), "{url}");
    }
}

#[test]
fn file_links_become_paths() {
    assert_eq!(file_path("file:///tmp/a%20b.png").unwrap().to_str(), Some("/tmp/a b.png"));
    assert_eq!(file_path("file:///tmp/100%").unwrap().to_str(), Some("/tmp/100%"));
    assert_eq!(file_path("https://example.com/a.png"), None);
}
