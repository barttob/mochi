//! What a Puff pop-up shows: an icon, the level or state, and a few words.

use mochi_core::events::{PuffKind, PuffNews};
use mochi_glaze::TextSize;
use mochi_ui::node::GroupStyle;
use mochi_ui::{Align, Node, Tone, glyph};

/// The widest a pop-up's content gets, DIPs.
pub const WIDTH: f32 = 320.0;
const GAP: f32 = 12.0;
/// Reserve space for the icon and a three-digit reading.
const PROGRESS_WIDTH: f32 = 200.0;
const TEXT_ALONE: f32 = 264.0;
/// Match the first discharge alert, at 20%.
const LOW_BATTERY: f32 = 0.20;

/// The pop-up's content, the same in the bubble and in the Blob: one row, at most about 320 DIPs wide.
pub fn look(news: &PuffNews) -> Node {
    let level = news.level.map(|level| level.clamp(0.0, 1.0));
    let muted = news.off && news.kind != PuffKind::Battery;
    // A device's level is its battery, always running down while it is worn.
    let draining = (news.kind == PuffKind::Battery && news.off) || news.kind == PuffKind::Devices;
    let tone = if draining && level.is_some_and(|v| v <= LOW_BATTERY) {
        Tone::Warning
    } else if muted {
        Tone::Muted
    } else {
        Tone::Accent
    };
    let tile = |content| Node::Group { style: GroupStyle::Tile(tone), content: Box::new(content) };
    let mut children = Vec::with_capacity(3);
    children.push(tile(Node::icon_sized(icon(news), TextSize::Body, tone)));
    if let Some(level) = level {
        // Lay out the reading first so even large type and long device names leave it intact.
        let reading = Node::text(format!("{}%", (level * 100.0).round())).size(TextSize::Title).bold();
        children.push(reading.tone(if tone == Tone::Accent { Tone::Normal } else { tone }).into());
        let bar = Node::Progress { value: level, width: PROGRESS_WIDTH, tone };
        let name = match (news.kind, muted, news.text.as_str()) {
            (PuffKind::Volume, true, "") => Node::text("Muted"),
            (PuffKind::Volume, true, device) => Node::text(format!("Muted · {device}")),
            (PuffKind::Volume, false, "") => Node::text("Volume"),
            // The level says that it is connected, and the name needs the room.
            (PuffKind::Devices, _, text) => Node::text(text.strip_suffix(" connected").unwrap_or(text)),
            (_, _, text) => Node::text(text),
        };
        if name.text.is_empty() {
            children.push(bar);
        } else {
            let label = name.max_width(PROGRESS_WIDTH).tone(if muted { Tone::Muted } else { Tone::Normal });
            children.push(Node::Column { children: vec![label.into(), bar], gap: Some(5.0), align: Align::Start });
        }
    } else if matches!(news.kind, PuffKind::Microphone | PuffKind::CapsLock) {
        let label = if news.kind == PuffKind::Microphone { "Microphone" } else { "Caps Lock" };
        children.push(Node::text(label).bold().into());
        let state = Node::text(if news.off { "Off" } else { "On" }).size(TextSize::Caption).bold().tone(tone);
        children.push(tile(state.into()));
    } else if news.kind == PuffKind::Devices
        && let Some((name, status @ ("connected" | "disconnected" | "removed"))) = news.text.rsplit_once(' ')
    {
        // Give the state its own line so an ellipsis can never hide the change.
        let status = match status {
            "connected" => "Connected",
            "removed" => "Removed",
            _ => "Disconnected",
        };
        children.push(Node::Column {
            children: vec![
                Node::text(name).bold().max_width(TEXT_ALONE).into(),
                Node::text(status).size(TextSize::Caption).tone(tone).into(),
            ],
            gap: Some(0.0),
            align: Align::Start,
        });
    } else if !news.text.is_empty() {
        children.push(Node::text(&news.text).bold().max_width(TEXT_ALONE).into());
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
        // What reports a battery is worn or carried; Windows may name it in any language.
        PuffKind::Devices if news.level.is_some() && !news.text.to_lowercase().contains("speaker") => glyph::HEADPHONES,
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

/// Examples for every kind, including mute, low battery and disconnects.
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
        news(PuffKind::Battery, Some(0.15), true, "Battery low"),
        news(PuffKind::Devices, None, true, "Headphones (WH-1000XM4) disconnected"),
        news(PuffKind::Devices, Some(0.7), false, "Headphones (WH-1000XM4) connected"),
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
        }
    }

    #[test]
    fn long_names_cannot_hide_a_disconnect_or_a_muted_level() {
        let name = "Audio interface ".repeat(20);
        let device = PuffNews { kind: PuffKind::Devices, level: None, off: true, text: format!("{name} disconnected") };
        let volume = PuffNews { text: name, level: Some(1.0), ..samples()[1].clone() };
        for (news, expected) in [(device, "Disconnected"), (volume, "100%")] {
            let laid = layout(&look(&news), WIDTH, &Theme::default(), &FixedMeasure);
            assert!(laid.ops.iter().any(|op| matches!(op, DrawOp::Text { text, rect, font, .. }
                if text == expected && rect.w >= FixedMeasure.text(text, font).0)));
        }
        assert!(look(&samples()[1]).texts().iter().any(|t| t.starts_with("Muted")));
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
    fn connected_headphones_show_their_battery() {
        let connected = |level, text: &str| PuffNews {
            kind: PuffKind::Devices,
            level: Some(level),
            off: false,
            text: format!("{text} connected"),
        };
        let news = connected(0.7, "Słuchawki (Buds 2a)");
        assert_eq!(look(&news).texts(), ["70%", "Słuchawki (Buds 2a)"]);
        assert_eq!(icon(&news), glyph::HEADPHONES);
        assert_eq!(icon(&connected(0.7, "Speaker (JBL Flip)")), glyph::SPEAKERS);
        let laid = layout(&look(&connected(0.15, "Buds")), WIDTH, &Theme::default(), &FixedMeasure);
        let warning = Theme::default().palette.warning;
        assert!(laid.ops.iter().any(|op| matches!(op, DrawOp::Text { colour, .. } if *colour == warning)));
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
        assert_eq!(colours(&samples()[0]), [p.accent, p.text, p.text]);
        let low = PuffNews { kind: PuffKind::Battery, level: Some(0.2), off: true, text: "Battery low".into() };
        assert_eq!(colours(&low), [p.warning, p.warning, p.text]);
        assert_eq!(colours(&PuffNews { off: false, ..low }), [p.accent, p.text, p.text]);
    }
}
