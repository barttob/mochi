//! What a Puff pop-up shows: an icon, the level or state, and a few words.

use mochi_core::events::{PuffKind, PuffNews};
use mochi_glaze::TextSize;
use mochi_ui::{Node, Tone, glyph};

/// The widest a pop-up's content gets, DIPs.
pub const WIDTH: f32 = 320.0;
const GAP: f32 = 8.0;
const PROGRESS_WIDTH: f32 = 120.0;
/// Widest the words get beside a level, and alone.
const TEXT_BESIDE_LEVEL: f32 = 110.0;
const TEXT_ALONE: f32 = 270.0;
/// A battery below this, not charging, shows its icon as a warning.
const LOW_BATTERY: f32 = 0.15;

/// The pop-up's content, the same in the bubble and in the Blob: one row, at most about 320 DIPs wide.
pub fn look(news: &PuffNews) -> Node {
    let tone = if news.off { Tone::Muted } else { Tone::Normal };
    let level = news.level.map(|level| level.clamp(0.0, 1.0));
    let icon_tone = match level {
        Some(level) if news.kind == PuffKind::Battery && news.off && level < LOW_BATTERY => Tone::Warning,
        _ => tone,
    };
    let mut children = vec![Node::icon_sized(icon(news), TextSize::Subtitle, icon_tone)];
    if let Some(level) = level {
        children.push(Node::Progress { value: level, width: PROGRESS_WIDTH });
        children.push(Node::text(format!("{}%", (level * 100.0).round())).tone(tone).into());
    }
    if !news.text.is_empty() {
        let cap = if level.is_some() { TEXT_BESIDE_LEVEL } else { TEXT_ALONE };
        children.push(Node::text(news.text.clone()).tone(tone).max_width(cap).into());
    }
    Node::Row { children, gap: Some(GAP) }
}

/// The icon for a kind of news and its state.
pub fn icon(news: &PuffNews) -> char {
    match news.kind {
        PuffKind::Volume if news.off || news.level == Some(0.0) => glyph::VOLUME_MUTE,
        PuffKind::Volume => glyph::VOLUME,
        PuffKind::Microphone if news.off => glyph::MICROPHONE_OFF,
        PuffKind::Microphone => glyph::MICROPHONE,
        PuffKind::Brightness => glyph::BRIGHTNESS,
        PuffKind::CapsLock => glyph::KEYBOARD,
        PuffKind::Battery if news.off => glyph::BATTERY,
        PuffKind::Battery => glyph::BATTERY_CHARGING,
        PuffKind::Devices if names_drive(&news.text) => glyph::USB,
        PuffKind::Devices if names_headphones(&news.text) => glyph::HEADPHONES,
        PuffKind::Devices => glyph::SPEAKERS,
    }
}

/// Whether device news names a drive by its letter, as in `USB drive (E:) connected`; else it is an audio output.
fn names_drive(text: &str) -> bool {
    text.as_bytes().windows(4).any(|w| w[0] == b'(' && w[1].is_ascii_alphabetic() && w[2] == b':' && w[3] == b')')
}

fn names_headphones(text: &str) -> bool {
    let text = text.to_lowercase();
    ["headphone", "headset", "earbud", "buds", "airpods"].iter().any(|word| text.contains(word))
}

/// One typical news per kind, and a muted volume, for `mochi render` and tests.
pub fn samples() -> Vec<PuffNews> {
    let news = |kind, level, off, text: &str| PuffNews { kind, level, off, text: text.into() };
    vec![
        news(PuffKind::Volume, Some(0.64), false, "Speakers (Realtek(R) Audio)"),
        news(PuffKind::Volume, Some(0.64), true, "Speakers (Realtek(R) Audio)"),
        news(PuffKind::Microphone, None, true, "Microphone off"),
        news(PuffKind::Brightness, Some(0.8), false, "Brightness"),
        news(PuffKind::CapsLock, None, false, "Caps Lock on"),
        news(PuffKind::Battery, Some(0.42), false, "Charging"),
        news(PuffKind::Devices, None, false, "USB drive (E:) connected"),
    ]
}

#[cfg(test)]
mod tests {
    use mochi_glaze::Theme;
    use mochi_ui::{DrawOp, Font, Measure, layout};

    use super::*;

    /// Every character is half the font size wide, as in mochi-ui's layout tests; lines are 1.3 times the size.
    struct FixedMeasure;

    impl Measure for FixedMeasure {
        fn text(&self, text: &str, font: &Font) -> (f32, f32) {
            (text.chars().count() as f32 * font.size * 0.5, font.size * 1.3)
        }
    }

    #[test]
    fn every_sample_fits_one_row_of_320_dips() {
        let theme = Theme::default();
        let long = PuffNews { text: "x".repeat(200), ..samples()[0].clone() };
        let alone = PuffNews { level: None, ..long.clone() };
        for news in samples().iter().chain([&long, &alone]) {
            // Laid out wider than allowed, so nothing is cut by the space it is given.
            let laid = layout(&look(news), 1000.0, &theme, &FixedMeasure);
            assert!(laid.width <= WIDTH, "{:?} is {} wide", news.kind, laid.width);
            assert!(laid.height <= 32.0, "{:?} is {} tall", news.kind, laid.height);
            let texts = laid.ops.iter().filter(|op| matches!(op, DrawOp::Text { .. })).count();
            let expected = 1 + usize::from(news.level.is_some()) + usize::from(!news.text.is_empty());
            assert_eq!(texts, expected, "{:?}", news.kind);
        }
    }

    #[test]
    fn icons_follow_the_state() {
        let all = samples();
        assert_eq!(icon(&all[0]), glyph::VOLUME);
        assert_eq!(icon(&all[1]), glyph::VOLUME_MUTE);
        assert_eq!(icon(&all[2]), glyph::MICROPHONE_OFF);
        assert_eq!(icon(&all[5]), glyph::BATTERY_CHARGING);
        assert_eq!(icon(&all[6]), glyph::USB);
        let device =
            |text: &str| icon(&PuffNews { kind: PuffKind::Devices, level: None, off: true, text: text.into() });
        assert_eq!(device("Headphones (WH-1000XM4) disconnected"), glyph::HEADPHONES);
        assert_eq!(device("Speakers (Realtek(R) Audio) connected"), glyph::SPEAKERS);
        assert_eq!(device("Backup (F:) removed"), glyph::USB);
    }

    #[test]
    fn off_news_is_muted_and_a_low_battery_warns() {
        let theme = Theme::default();
        let colours = |news: &PuffNews| -> Vec<_> {
            layout(&look(news), WIDTH, &theme, &FixedMeasure)
                .ops
                .into_iter()
                .filter_map(|op| if let DrawOp::Text { colour, .. } = op { Some(colour) } else { None })
                .collect()
        };
        let p = &theme.palette;
        assert!(colours(&samples()[1]).iter().all(|&c| c == p.text_muted));
        assert!(colours(&samples()[0]).iter().all(|&c| c == p.text));
        let low = PuffNews { kind: PuffKind::Battery, level: Some(0.1), off: true, text: "Battery low".into() };
        assert_eq!(colours(&low)[0], p.warning);
    }
}
