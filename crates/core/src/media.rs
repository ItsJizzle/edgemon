//! What a music or video player says it is playing. Linux reads this over MPRIS
//! (`mpris.rs`), macOS through MediaRemote (`mac_media.rs`) and Windows from its
//! media controls (`win_media.rs`).

use std::sync::Arc;

/// A button on the media card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Previous,
    PlayPause,
    Next,
}

/// Cover art, already decoded and shrunk. Red, green, blue, alpha.
#[derive(Clone)]
pub struct Art {
    /// Changes when the picture does.
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<Vec<u8>>,
}

impl PartialEq for Art {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl std::fmt::Debug for Art {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Art({} x {})", self.width, self.height)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Playing {
    /// Which player this is, so the buttons reach the same one.
    pub player: String,
    pub title: String,
    pub artist: String,
    /// False when paused or stopped.
    pub playing: bool,
    pub can_previous: bool,
    pub can_play_pause: bool,
    pub can_next: bool,
    pub art: Option<Art>,
}

/// Longest side of the picture kept in memory.
const ART_SIDE: u32 = 256;

/// A player's picture file, shrunk and ready to draw. `None` if it cannot be read
/// or claims to be enormous.
pub fn decode_art(bytes: Vec<u8>, id: u64) -> Option<Art> {
    let mut reader =
        image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(3000);
    limits.max_image_height = Some(3000);
    reader.limits(limits);
    let picture = reader.decode().ok()?.thumbnail(ART_SIDE, ART_SIDE).into_rgba8();
    let (width, height) = picture.dimensions();
    Some(Art { id, width, height, pixels: Arc::new(picture.into_raw()) })
}

/// Which of several players to show: one that is playing, and the one already on
/// the card if it still qualifies, so the card does not jump about.
pub fn choose<'a>(players: &'a [Playing], shown: Option<&str>) -> Option<&'a Playing> {
    let same = |p: &&Playing| Some(p.player.as_str()) == shown;
    let playing = || players.iter().filter(|p| p.playing);
    playing()
        .find(same)
        .or_else(|| playing().next())
        .or_else(|| players.iter().find(same))
        .or_else(|| players.first())
}

/// Made-up music for `--mock` and the drawing tests.
pub fn mock() -> Playing {
    let side = 128u32;
    let pixels = (0..side * side)
        .flat_map(|i| [(i % side) as u8 * 2, 40, (i / side) as u8 * 2, 255])
        .collect();
    Playing {
        player: "mock".into(),
        title: "A Rather Long Song Title".into(),
        artist: "The Placeholders".into(),
        playing: true,
        can_previous: true,
        can_play_pause: true,
        can_next: true,
        art: Some(Art { id: 1, width: side, height: side, pixels: Arc::new(pixels) }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(name: &str, playing: bool) -> Playing {
        Playing { player: name.into(), playing, ..Default::default() }
    }

    #[test]
    fn a_playing_player_wins_and_the_card_stays_put() {
        let chosen = |list: &[Playing], shown| choose(list, shown).map(|p| p.player.clone());
        let list = [player("a", false), player("b", true), player("c", true)];
        assert_eq!(chosen(&list, None).as_deref(), Some("b"));
        assert_eq!(chosen(&list, Some("c")).as_deref(), Some("c"));
        assert_eq!(chosen(&list, Some("a")).as_deref(), Some("b"));
        let paused = [player("a", false), player("b", false)];
        assert_eq!(chosen(&paused, Some("b")).as_deref(), Some("b"));
        assert_eq!(chosen(&paused, Some("gone")).as_deref(), Some("a"));
        assert_eq!(chosen(&[], None), None);
    }
}
