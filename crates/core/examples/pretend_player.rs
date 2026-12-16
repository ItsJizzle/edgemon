//! A silent player for testing the music card on Windows. It tells the system
//! it is playing a made-up song and prints each button pressed on it.
//!
//! `pretend_player` runs until stopped. `pretend_player check` also reads it
//! back and presses its buttons the way the card does, and fails if that does
//! not work.

#[cfg(windows)]
mod player {
    use std::io::{Cursor, Write};
    use std::sync::mpsc::{channel, Receiver};
    use std::time::{Duration, Instant};

    use edgemon_core::media::{Control, Playing};
    use edgemon_core::win_media;
    use windows::core::{Ref, Result, HSTRING};
    use windows::Foundation::TypedEventHandler;
    use windows::Media::Playback::MediaPlayer;
    use windows::Media::{
        MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls,
        SystemMediaTransportControlsButton as Button,
        SystemMediaTransportControlsButtonPressedEventArgs as Pressed,
    };
    use windows::Storage::Streams::{
        DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference,
    };

    const TITLE: &str = "EdgeMon pretend song";

    /// A small two-colour cover.
    fn cover() -> Vec<u8> {
        let picture = image::RgbaImage::from_fn(96, 96, |x, y| {
            let warm = (x + y) < 96;
            image::Rgba(if warm { [255, 120, 40, 255] } else { [40, 90, 255, 255] })
        });
        let mut bytes = Vec::new();
        picture
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .expect("a png");
        bytes
    }

    fn announce() -> Result<(MediaPlayer, Receiver<&'static str>)> {
        let player = MediaPlayer::new()?;
        player.CommandManager()?.SetIsEnabled(false)?;
        let controls = player.SystemMediaTransportControls()?;
        controls.SetIsEnabled(true)?;
        controls.SetIsPlayEnabled(true)?;
        controls.SetIsPauseEnabled(true)?;
        controls.SetIsNextEnabled(true)?;
        controls.SetIsPreviousEnabled(true)?;

        let (sender, pressed) = channel();
        controls.ButtonPressed(&TypedEventHandler::new(
            move |from: Ref<SystemMediaTransportControls>, args: Ref<Pressed>| {
                let button = args.ok()?.Button()?;
                let name = match button {
                    Button::Play => "play",
                    Button::Pause => "pause",
                    Button::Next => "next",
                    Button::Previous => "previous",
                    _ => "other",
                };
                // Answer as a player would, so the card's button flips.
                if button == Button::Play {
                    from.ok()?.SetPlaybackStatus(MediaPlaybackStatus::Playing)?;
                } else if button == Button::Pause {
                    from.ok()?.SetPlaybackStatus(MediaPlaybackStatus::Paused)?;
                }
                println!("pressed {name}");
                let _ = std::io::stdout().flush();
                let _ = sender.send(name);
                Ok(())
            },
        ))?;

        let display = controls.DisplayUpdater()?;
        display.SetType(MediaPlaybackType::Music)?;
        let music = display.MusicProperties()?;
        music.SetTitle(&HSTRING::from(TITLE))?;
        music.SetArtist(&HSTRING::from("EdgeMon tests"))?;
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream)?;
        writer.WriteBytes(&cover())?;
        writer.StoreAsync()?.join()?;
        writer.DetachStream()?;
        stream.Seek(0)?;
        display.SetThumbnail(&RandomAccessStreamReference::CreateFromStream(&stream)?)?;
        display.Update()?;
        controls.SetPlaybackStatus(MediaPlaybackStatus::Playing)?;
        Ok((player, pressed))
    }

    /// Wait for the card's reader to say something that satisfies `wanted`.
    fn wait(
        seen: &Receiver<Option<Playing>>,
        refresh: impl Fn(),
        wanted: impl Fn(&Playing) -> bool,
    ) -> Option<Playing> {
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(15) {
            refresh();
            while let Ok(playing) = seen.recv_timeout(Duration::from_millis(400)) {
                if let Some(playing) = playing.filter(|playing| wanted(playing)) {
                    return Some(playing);
                }
            }
        }
        None
    }

    fn check(pressed: &Receiver<&'static str>) -> std::result::Result<(), String> {
        let (sender, seen) = channel();
        let remote = win_media::spawn(move |playing| {
            let _ = sender.send(playing);
        });
        let song = wait(&seen, || remote.refresh(), |p| p.title == TITLE && p.art.is_some())
            .ok_or("the card never saw the pretend song with its cover")?;
        println!(
            "read: {} / {} from {:?}, playing {}, previous {}, play {}, next {}",
            song.title,
            song.artist,
            song.player,
            song.playing,
            song.can_previous,
            song.can_play_pause,
            song.can_next
        );
        if !(song.playing && song.can_previous && song.can_play_pause && song.can_next) {
            return Err("the player's state was not read correctly".into());
        }
        for (control, expected) in [
            (Control::Next, "next"),
            (Control::Previous, "previous"),
            (Control::PlayPause, "pause"),
        ] {
            remote.control(control);
            match pressed.recv_timeout(Duration::from_secs(10)) {
                Ok(name) if name == expected => {}
                other => return Err(format!("wanted {expected}, got {other:?}")),
            }
        }
        wait(&seen, || remote.refresh(), |p| p.title == TITLE && !p.playing)
            .ok_or("the card never saw the song pause")?;
        Ok(())
    }

    pub fn run() {
        let (_player, pressed) = match announce() {
            Ok(made) => made,
            Err(error) => {
                eprintln!("could not make a pretend player: {error}");
                std::process::exit(2);
            }
        };
        println!("playing");
        let _ = std::io::stdout().flush();
        if std::env::args().any(|arg| arg == "check") {
            match check(&pressed) {
                Ok(()) => println!("music card check passed"),
                Err(why) => {
                    eprintln!("music card check failed: {why}");
                    std::process::exit(1);
                }
            }
        } else {
            loop {
                std::thread::sleep(Duration::from_secs(60));
            }
        }
    }
}

fn main() {
    #[cfg(windows)]
    player::run();
    #[cfg(not(windows))]
    println!("This test player is for Windows.");
}
