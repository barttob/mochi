//! Icon glyphs in Segoe Fluent Icons (Windows 11), by meaning.

pub const POWER: char = '\u{E7E8}';
pub const HOME: char = '\u{E80F}';
pub const LOCK: char = '\u{E72E}';
pub const SLEEP: char = '\u{E708}';
pub const RESTART: char = '\u{E777}';
pub const SIGN_OUT: char = '\u{F3B1}';
pub const HIBERNATE: char = '\u{E823}';
pub const PLAY: char = '\u{E768}';
pub const PAUSE: char = '\u{E769}';
pub const NEXT: char = '\u{E893}';
pub const PREVIOUS: char = '\u{E892}';
pub const MUSIC: char = '\u{EC4F}';
pub const PROCESSOR: char = '\u{E950}';
pub const MEMORY: char = '\u{EEA0}';
pub const GRAPHICS: char = '\u{F211}';
pub const THERMOMETER: char = '\u{E9CA}';
pub const DRIVE: char = '\u{EDA2}';
pub const DOWNLOAD: char = '\u{E896}';
pub const UPLOAD: char = '\u{E898}';
pub const NETWORK: char = '\u{E968}';
pub const BATTERY: char = '\u{E83F}';
pub const CALENDAR: char = '\u{E787}';
pub const CLOCK: char = '\u{E823}';
pub const STOPWATCH: char = '\u{E916}';
pub const APP: char = '\u{E737}';
pub const CLOSE: char = '\u{E8BB}';
pub const MINIMISE: char = '\u{E921}';
pub const MAXIMISE: char = '\u{E922}';
pub const RESTORE: char = '\u{E923}';
pub const PIN: char = '\u{E718}';
pub const UNPIN: char = '\u{E77A}';
pub const REFRESH: char = '\u{E72C}';
pub const SETTINGS: char = '\u{E713}';
pub const WARNING: char = '\u{E7BA}';
pub const CHEVRON_LEFT: char = '\u{E76B}';
pub const CHEVRON_RIGHT: char = '\u{E76C}';
pub const MORE: char = '\u{E712}';
pub const GLOBE: char = '\u{E774}';
pub const TERMINAL: char = '\u{E756}';
pub const INFO: char = '\u{E946}';
pub const CLIPBOARD: char = '\u{E77F}';
pub const PASTE: char = '\u{E77F}';
pub const COPY: char = '\u{E8C8}';
pub const ADD: char = '\u{E710}';
pub const SUBTRACT: char = '\u{E738}';
pub const CHECK: char = '\u{E73E}';
pub const UNDO: char = '\u{E7A7}';
pub const REDO: char = '\u{E7A6}';
pub const FILE: char = '\u{E8A5}';
pub const FOLDER: char = '\u{E8B7}';
pub const LINK: char = '\u{E71B}';
pub const TEXT: char = '\u{E8D2}';
pub const PICTURE: char = '\u{EB9F}';
pub const POCKET: char = '\u{E7B8}';
pub const VOLUME: char = '\u{E767}';
pub const VOLUME_MUTE: char = '\u{E74F}';
pub const MICROPHONE: char = '\u{E720}';
pub const MICROPHONE_OFF: char = '\u{EC54}';
pub const BRIGHTNESS: char = '\u{E706}';
pub const KEYBOARD: char = '\u{E765}';
pub const BATTERY_CHARGING: char = '\u{E83E}';
pub const HEADPHONES: char = '\u{E7F6}';
pub const SPEAKERS: char = '\u{E7F5}';
pub const USB: char = '\u{E88E}';
pub const CHEVRON_DOWN: char = '\u{E70D}';
pub const CHEVRON_UP: char = '\u{E70E}';
pub const ARROW_UP: char = '\u{E74A}';
pub const ARROW_DOWN: char = '\u{E74B}';
pub const HIDE: char = '\u{ED1A}';
pub const TRAY: char = '\u{E7F4}';
pub const SEARCH: char = '\u{E721}';
pub const ALL_APPS: char = '\u{E71D}';
pub const ZONES: char = '\u{F0E2}';
pub const BOOKMARK: char = '\u{E734}';
pub const HISTORY: char = '\u{E81C}';
pub const PERSON: char = '\u{E77B}';
pub const CALCULATOR: char = '\u{E8EF}';
pub const COLOUR: char = '\u{E790}';
pub const LIGHTNING: char = '\u{E945}';
pub const BELL: char = '\u{EA8F}';
pub const BELL_OFF: char = '\u{E7ED}';
pub const CLOUD: char = '\u{E753}';
pub const CHECKLIST: char = '\u{E9D5}';
pub const CHECKED: char = '\u{E73A}';
pub const UNCHECKED: char = '\u{E739}';
pub const NOTE: char = '\u{E70B}';
pub const EDIT: char = '\u{E70F}';
pub const DELETE: char = '\u{E74D}';
pub const CAMERA: char = '\u{E722}';
pub const REGION: char = '\u{F407}';
pub const SCREEN: char = '\u{E7F4}';
pub const VIDEO: char = '\u{E714}';
pub const WALLPAPER: char = '\u{E91B}';
pub const WEBCAM: char = '\u{E8B8}';

/// Reads an icon written in mochi.toml: a hex code point (`E705`) or a single character.
pub fn parse(text: &str) -> Option<char> {
    let mut chars = text.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return Some(c);
    }
    let hex = text.trim_start_matches("U+").trim_start_matches("0x");
    u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_code_points_and_characters() {
        assert_eq!(super::parse("E705"), Some('\u{E705}'));
        assert_eq!(super::parse("U+E705"), Some('\u{E705}'));
        assert_eq!(super::parse("★"), Some('★'));
        assert_eq!(super::parse("nope"), None);
    }
}
