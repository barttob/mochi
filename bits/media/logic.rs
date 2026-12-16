//! Media labels and which transport buttons a session allows.

use mochi_core::command::Action;
use mochi_core::events::MediaState;
use mochi_ui::glyph;

/// `Title — Artist`, or whichever of the two is known, or the app.
pub fn label(state: &MediaState) -> String {
    match (state.title.trim(), state.artist.trim()) {
        ("", "") => state.app.clone(),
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

/// Where the track is, 0 to 1, when the session can seek and knows the length.
pub fn seek_fraction(state: &MediaState) -> Option<f32> {
    let duration = state.duration_ms.filter(|&d| d > 0 && state.can_seek)?;
    let position = state.position_ms.unwrap_or(0).min(duration);
    Some(position as f32 / duration as f32)
}

/// `m:ss` for a track position.
pub fn clock(ms: u64) -> String {
    let seconds = ms / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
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
        assert_eq!(seek_fraction(&s), None);
        s.can_seek = true;
        assert_eq!(seek_fraction(&s), Some(0.25));
        s.duration_ms = Some(0);
        assert_eq!(seek_fraction(&s), None);
        assert_eq!(clock(125_400), "2:05");
    }
}
