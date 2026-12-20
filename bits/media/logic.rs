//! Media labels, which transport buttons a session allows, where the track is now, and the lyrics address.

use mochi_core::command::Action;
use mochi_core::events::MediaState;
use mochi_ui::glyph;

/// `Title — Artist`, or whichever of the two is known, or the app.
pub fn label(state: &MediaState) -> String {
    match (state.title.trim(), state.artist.trim()) {
        ("", "") if state.app.trim().is_empty() => if state.playing { "Playing" } else { "Paused" }.into(),
        ("", "") => state.app.trim().into(),
        (title, "") => title.to_string(),
        ("", artist) => artist.to_string(),
        (title, artist) => format!("{title} — {artist}"),
    }
}

/// The glyph showing what the session is doing.
pub fn state_glyph(state: &MediaState) -> char {
    if state.playing { glyph::PLAY } else { glyph::PAUSE }
}

/// The transport buttons the session allows, in order: glyph, label, action.
pub fn buttons(state: &MediaState) -> Vec<(char, &'static str, Action)> {
    let mut out = Vec::new();
    if state.can_previous {
        out.push((glyph::PREVIOUS, "Previous", Action::command("media.previous")));
    }
    if state.can_play_pause {
        let (g, label) = if state.playing { (glyph::PAUSE, "Pause") } else { (glyph::PLAY, "Play") };
        out.push((g, label, Action::command("media.play_pause")));
    }
    if state.can_next {
        out.push((glyph::NEXT, "Next", Action::command("media.next")));
    }
    out
}

/// Where the track is `elapsed` seconds after the session last reported: moving while it plays, still while it is
/// paused, never past the end.
pub fn position_ms(state: &MediaState, elapsed: u64) -> Option<u64> {
    let reported = state.position_ms?;
    let moved = if state.playing { reported.saturating_add(elapsed.saturating_mul(1000)) } else { reported };
    Some(state.duration_ms.map_or(moved, |duration| moved.min(duration)))
}

/// Where `position` is in the track, 0 to 1, when the session can seek and knows the length.
pub fn seek_fraction(state: &MediaState, position: Option<u64>) -> Option<f32> {
    let duration = state.duration_ms.filter(|&d| d > 0 && state.can_seek)?;
    Some(position.unwrap_or(0).min(duration) as f32 / duration as f32)
}

/// lrclib.net's address for the track's lyrics, when its title and artist are known; the album and the length in
/// seconds are added when known, as they make the match exact.
pub fn lyrics_url(state: &MediaState) -> Option<String> {
    let (title, artist, album) = (state.title.trim(), state.artist.trim(), state.album.trim());
    if title.is_empty() || artist.is_empty() {
        return None;
    }
    let mut url = format!(
        "https://lrclib.net/api/get?artist_name={}&track_name={}",
        percent_encode(artist),
        percent_encode(title)
    );
    if !album.is_empty() {
        url.push_str("&album_name=");
        url.push_str(&percent_encode(album));
    }
    if let Some(duration) = state.duration_ms.filter(|&d| d >= 500) {
        url.push_str(&format!("&duration={}", duration / 1000 + u64::from(duration % 1000 >= 500)));
    }
    Some(url)
}

/// Text made safe for a query value: every byte except letters, digits and `-._~` becomes `%XX` (UTF-8).
pub fn percent_encode(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.extend(['%', HEX[usize::from(byte >> 4)] as char, HEX[usize::from(byte & 15)] as char]);
        }
    }
    out
}

/// `m:ss` for songs, or `h:mm:ss` for longer recordings.
pub fn clock(ms: u64) -> String {
    let seconds = ms / 1000;
    if seconds < 3600 {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    } else {
        format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        let mut s = MediaState { app: "Spotify".into(), ..Default::default() };
        assert_eq!(label(&s), "Spotify");
        s.title = "Song".into();
        assert_eq!(label(&s), "Song");
        s.artist = "Band".into();
        assert_eq!(label(&s), "Song — Band");
    }

    #[test]
    fn buttons_follow_what_the_session_allows() {
        let mut s = MediaState { can_next: true, playing: true, ..Default::default() };
        let names = |s: &MediaState| buttons(s).into_iter().map(|b| b.1).collect::<Vec<_>>();
        assert_eq!(names(&s), ["Next"]);
        s.can_previous = true;
        s.can_play_pause = true;
        assert_eq!(names(&s), ["Previous", "Pause", "Next"]);
        s.playing = false;
        s.can_next = false;
        assert_eq!(names(&s), ["Previous", "Play"]);
    }

    #[test]
    fn seeks_only_when_allowed_and_known() {
        let mut s = MediaState { position_ms: Some(30_000), duration_ms: Some(120_000), ..Default::default() };
        assert_eq!(seek_fraction(&s, s.position_ms), None);
        s.can_seek = true;
        assert_eq!(seek_fraction(&s, s.position_ms), Some(0.25));
        assert_eq!(seek_fraction(&s, Some(500_000)), Some(1.0));
        s.duration_ms = Some(0);
        assert_eq!(seek_fraction(&s, s.position_ms), None);
        assert_eq!(clock(125_400), "2:05");
        assert_eq!(clock(3_725_400), "1:02:05");
    }

    #[test]
    fn position_moves_only_while_playing() {
        let mut s = MediaState { position_ms: Some(95_000), duration_ms: Some(100_000), ..Default::default() };
        assert_eq!(position_ms(&s, 3), Some(95_000));
        s.playing = true;
        assert_eq!(position_ms(&s, 3), Some(98_000));
        assert_eq!(position_ms(&s, 60), Some(100_000), "never past the end");
        s.duration_ms = None;
        assert_eq!(position_ms(&s, 60), Some(155_000));
        s.position_ms = None;
        assert_eq!(position_ms(&s, 60), None);
    }

    #[test]
    fn lyrics_addresses() {
        assert_eq!(percent_encode("AC/DC & Ünal 100%~ok"), "AC%2FDC%20%26%20%C3%9Cnal%20100%25~ok");
        let mut s = MediaState { title: "Teardrop".into(), duration_ms: Some(330_600), ..Default::default() };
        assert_eq!(lyrics_url(&s), None, "the artist is needed");
        s.artist = "Massive Attack".into();
        assert_eq!(
            lyrics_url(&s).as_deref(),
            Some("https://lrclib.net/api/get?artist_name=Massive%20Attack&track_name=Teardrop&duration=331")
        );
        s.album = "Mezzanine".into();
        s.duration_ms = None;
        assert_eq!(
            lyrics_url(&s).as_deref(),
            Some("https://lrclib.net/api/get?artist_name=Massive%20Attack&track_name=Teardrop&album_name=Mezzanine")
        );
    }
}
