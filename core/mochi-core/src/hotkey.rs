//! Shortcuts as written in mochi.toml (`Win+Alt+Z`, `Ctrl+Shift+F12`), turned into modifiers and a virtual key.

use std::fmt;

pub const ALT: u32 = 0x1;
pub const CTRL: u32 = 0x2;
pub const SHIFT: u32 = 0x4;
pub const WIN: u32 = 0x8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hotkey {
    /// `ALT | CTRL | SHIFT | WIN`, the same bits `RegisterHotKey` takes.
    pub modifiers: u32,
    pub vk: u16,
}

impl Hotkey {
    pub fn parse(text: &str) -> Result<Self, String> {
        let parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let (key, mods) = parts.split_last().ok_or("empty shortcut")?;
        let mut modifiers = 0;
        for m in mods {
            modifiers |= match m.to_ascii_lowercase().as_str() {
                "alt" => ALT,
                "ctrl" | "control" => CTRL,
                "shift" => SHIFT,
                "win" | "windows" => WIN,
                other => return Err(format!("'{other}' is not a modifier (use Win, Alt, Ctrl, Shift)")),
            };
        }
        let vk = key_code(key).ok_or_else(|| format!("'{key}' is not a key name"))?;
        if modifiers == 0 && !(0x70..=0x87).contains(&vk) {
            return Err("a shortcut needs Win, Alt, Ctrl or Shift unless it is a function key".into());
        }
        Ok(Self { modifiers, vk })
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (bit, name) in [(WIN, "Win"), (CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift")] {
            if self.modifiers & bit != 0 {
                write!(f, "{name}+")?;
            }
        }
        match NAMED.iter().find(|(_, vk)| *vk == self.vk) {
            Some((name, _)) => f.write_str(name),
            None if (0x70..=0x87).contains(&self.vk) => write!(f, "F{}", self.vk - 0x6F),
            None => write!(f, "{}", char::from(self.vk as u8)),
        }
    }
}

const NAMED: &[(&str, u16)] = &[
    ("Space", 0x20),
    ("Enter", 0x0D),
    ("Tab", 0x09),
    ("Escape", 0x1B),
    ("Backspace", 0x08),
    ("Delete", 0x2E),
    ("Insert", 0x2D),
    ("Home", 0x24),
    ("End", 0x23),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("Left", 0x25),
    ("Up", 0x26),
    ("Right", 0x27),
    ("Down", 0x28),
    ("Comma", 0xBC),
    ("Period", 0xBE),
    ("Minus", 0xBD),
    ("Plus", 0xBB),
    ("Backtick", 0xC0),
];

fn key_code(name: &str) -> Option<u16> {
    if let Some((_, vk)) = NAMED.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
        return Some(*vk);
    }
    if name.eq_ignore_ascii_case("esc") {
        return Some(0x1B);
    }
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next())
        && c.is_ascii_alphanumeric()
    {
        return Some(c.to_ascii_uppercase() as u16);
    }
    let number: u16 = name.strip_prefix(['F', 'f'])?.parse().ok()?;
    (1..=24).contains(&number).then(|| 0x6F + number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_prints() {
        let k = Hotkey::parse("win+alt+z").unwrap();
        assert_eq!(k, Hotkey { modifiers: WIN | ALT, vk: b'Z' as u16 });
        assert_eq!(k.to_string(), "Win+Alt+Z");
        assert_eq!(Hotkey::parse("Ctrl + Shift + F12").unwrap().to_string(), "Ctrl+Shift+F12");
        assert_eq!(Hotkey::parse("F9").unwrap().vk, 0x78);
        assert_eq!(Hotkey::parse("Alt+Space").unwrap().to_string(), "Alt+Space");
    }

    #[test]
    fn explains_mistakes() {
        assert!(Hotkey::parse("Hyper+K").unwrap_err().contains("not a modifier"));
        assert!(Hotkey::parse("Win+Banana").unwrap_err().contains("not a key"));
        assert!(Hotkey::parse("K").unwrap_err().contains("needs Win"));
        assert!(Hotkey::parse("F25").is_err());
        assert!(Hotkey::parse("F65535").is_err());
    }
}
