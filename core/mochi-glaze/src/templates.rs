//! Colour templates: a palette as terminal colours, a Windows Terminal colour scheme and VS Code colours.

use std::fmt::Write;

use crate::{Palette, Rgba, Scheme};

const WHITE: Rgba = Rgba::rgb(255, 255, 255);
const BLACK: Rgba = Rgba::rgb(0, 0, 0);

/// How far each terminal colour leans toward the accent.
const TINT: f32 = 0.12;

/// Red, green, yellow, blue, magenta, cyan, white, then the bright ones, as they look on a dark background.
const ON_DARK: [Rgba; 14] = [
    Rgba::rgb(0xe5, 0x53, 0x4b),
    Rgba::rgb(0x57, 0xab, 0x5a),
    Rgba::rgb(0xc6, 0x90, 0x26),
    Rgba::rgb(0x53, 0x9b, 0xf5),
    Rgba::rgb(0xb0, 0x83, 0xf0),
    Rgba::rgb(0x39, 0xc5, 0xcf),
    Rgba::rgb(0xcc, 0xcc, 0xcc),
    Rgba::rgb(0xff, 0x7b, 0x72),
    Rgba::rgb(0x7e, 0xe7, 0x87),
    Rgba::rgb(0xf2, 0xcc, 0x60),
    Rgba::rgb(0x79, 0xc0, 0xff),
    Rgba::rgb(0xd2, 0xa8, 0xff),
    Rgba::rgb(0x56, 0xd4, 0xdd),
    Rgba::rgb(0xff, 0xff, 0xff),
];

/// The same colours as they look on a light background.
const ON_LIGHT: [Rgba; 14] = [
    Rgba::rgb(0xcf, 0x22, 0x2e),
    Rgba::rgb(0x11, 0x63, 0x29),
    Rgba::rgb(0x7d, 0x4e, 0x00),
    Rgba::rgb(0x09, 0x69, 0xda),
    Rgba::rgb(0x82, 0x50, 0xdf),
    Rgba::rgb(0x1b, 0x7c, 0x83),
    Rgba::rgb(0x6e, 0x77, 0x81),
    Rgba::rgb(0xa4, 0x0e, 0x26),
    Rgba::rgb(0x1a, 0x7f, 0x37),
    Rgba::rgb(0x63, 0x3c, 0x01),
    Rgba::rgb(0x21, 0x8b, 0xff),
    Rgba::rgb(0xa4, 0x75, 0xf9),
    Rgba::rgb(0x31, 0x92, 0xaa),
    Rgba::rgb(0x8c, 0x95, 0x9f),
];

/// Windows Terminal's names for the 16 colours.
const TERMINAL_NAMES: [&str; 16] = [
    "black",
    "red",
    "green",
    "yellow",
    "blue",
    "purple",
    "cyan",
    "white",
    "brightBlack",
    "brightRed",
    "brightGreen",
    "brightYellow",
    "brightBlue",
    "brightPurple",
    "brightCyan",
    "brightWhite",
];

/// VS Code's names for the 16 colours.
const VSCODE_NAMES: [&str; 16] = [
    "terminal.ansiBlack",
    "terminal.ansiRed",
    "terminal.ansiGreen",
    "terminal.ansiYellow",
    "terminal.ansiBlue",
    "terminal.ansiMagenta",
    "terminal.ansiCyan",
    "terminal.ansiWhite",
    "terminal.ansiBrightBlack",
    "terminal.ansiBrightRed",
    "terminal.ansiBrightGreen",
    "terminal.ansiBrightYellow",
    "terminal.ansiBrightBlue",
    "terminal.ansiBrightMagenta",
    "terminal.ansiBrightCyan",
    "terminal.ansiBrightWhite",
];

/// The 16 terminal colours (black, red, green, yellow, blue, magenta, cyan, white, then the bright ones) for
/// `palette`: hues kept recognisable, tinted a little toward the accent, each of red..white (normal and bright)
/// with contrast >= 4.5 against the background (`palette.surface` made opaque).
pub fn ansi(palette: &Palette) -> [Rgba; 16] {
    let background = palette.surface.with_alpha(255);
    let bases = match palette.scheme {
        Scheme::Dark => &ON_DARK,
        Scheme::Light => &ON_LIGHT,
    };
    let colour = |i: usize| readable(bases[i].mix(palette.accent, TINT), background);
    let black = match palette.scheme {
        Scheme::Dark => background.mix(WHITE, 0.12),
        Scheme::Light => palette.text.with_alpha(255),
    };
    [
        black,
        colour(0),
        colour(1),
        colour(2),
        colour(3),
        colour(4),
        colour(5),
        colour(6),
        palette.text_muted.with_alpha(255),
        colour(7),
        colour(8),
        colour(9),
        colour(10),
        colour(11),
        colour(12),
        colour(13),
    ]
}

/// `colour` moved toward white or black (whichever stands out more on `background`) just far enough to read on
/// it with a contrast of 4.5.
fn readable(colour: Rgba, background: Rgba) -> Rgba {
    let target = if background.contrast(WHITE) >= background.contrast(BLACK) { WHITE } else { BLACK };
    (0..=20u8)
        .map(|step| colour.mix(target, f32::from(step) / 20.0))
        .find(|c| c.contrast(background) >= 4.5)
        // Pure white or black reads on anything at >= 4.58.
        .unwrap_or(target)
}

/// A Windows Terminal JSON fragment file adding one colour scheme named `name`.
pub fn windows_terminal(name: &str, palette: &Palette) -> String {
    let background = palette.surface.with_alpha(255);
    let mut fields = vec![
        ("name", json_string(name)),
        ("background", hex(background)),
        ("foreground", hex(palette.text.with_alpha(255))),
        ("cursorColor", hex(palette.accent)),
        ("selectionBackground", hex(palette.accent.mix(background, 0.4))),
    ];
    fields.extend(TERMINAL_NAMES.into_iter().zip(ansi(palette)).map(|(key, c)| (key, hex(c))));
    let mut out = String::from("{\n  \"schemes\": [\n");
    object(&mut out, "    ", &fields);
    out.push_str("\n  ]\n}\n");
    out
}

/// VS Code settings to paste into settings.json: `workbench.colorCustomizations` for the editor, side bar,
/// activity bar, status bar, title bar, tabs, panel, terminal, focus border, buttons and badges.
pub fn vscode(palette: &Palette) -> String {
    let background = palette.surface.with_alpha(255);
    let deep = background.mix(BLACK, if palette.scheme == Scheme::Dark { 0.18 } else { 0.05 });
    let text = hex(palette.text.with_alpha(255));
    let muted = hex(palette.text_muted.with_alpha(255));
    let accent = hex(palette.accent);
    let on_accent = hex(palette.on_accent);
    let border = hex(palette.border);
    let warning = palette.warning.with_alpha(255);
    let on_warning = if warning.contrast(WHITE) >= warning.contrast(BLACK) { WHITE } else { BLACK };
    let selection = hex(palette.accent.with_alpha(0x55));
    let (background, deep) = (hex(background), hex(deep));
    let mut fields = vec![
        ("foreground", text.clone()),
        ("focusBorder", hex(palette.focus)),
        ("editor.background", background.clone()),
        ("editor.foreground", text.clone()),
        ("editor.lineHighlightBackground", hex(palette.raised)),
        ("editor.selectionBackground", selection.clone()),
        ("editorCursor.foreground", accent.clone()),
        ("editorLineNumber.foreground", muted.clone()),
        ("editorLineNumber.activeForeground", text.clone()),
        ("editorGroupHeader.tabsBackground", deep.clone()),
        ("sideBar.background", deep.clone()),
        ("sideBar.foreground", text.clone()),
        ("sideBar.border", border.clone()),
        ("sideBarSectionHeader.background", deep.clone()),
        ("sideBarTitle.foreground", muted.clone()),
        ("activityBar.background", deep.clone()),
        ("activityBar.foreground", text.clone()),
        ("activityBar.inactiveForeground", muted.clone()),
        ("activityBar.activeBorder", accent.clone()),
        ("activityBar.border", border.clone()),
        ("activityBarBadge.background", accent.clone()),
        ("activityBarBadge.foreground", on_accent.clone()),
        ("statusBar.background", deep.clone()),
        ("statusBar.foreground", text.clone()),
        ("statusBar.border", border.clone()),
        ("statusBar.noFolderBackground", deep.clone()),
        ("statusBar.debuggingBackground", hex(warning)),
        ("statusBar.debuggingForeground", hex(on_warning)),
        ("titleBar.activeBackground", deep.clone()),
        ("titleBar.activeForeground", text.clone()),
        ("titleBar.inactiveBackground", deep.clone()),
        ("titleBar.inactiveForeground", muted.clone()),
        ("titleBar.border", border.clone()),
        ("tab.activeBackground", background.clone()),
        ("tab.activeForeground", text.clone()),
        ("tab.activeBorderTop", accent.clone()),
        ("tab.inactiveBackground", deep.clone()),
        ("tab.inactiveForeground", muted.clone()),
        ("tab.border", deep.clone()),
        ("panel.background", background.clone()),
        ("panel.border", border.clone()),
        ("panelTitle.activeForeground", text.clone()),
        ("panelTitle.activeBorder", accent.clone()),
        ("panelTitle.inactiveForeground", muted),
        ("list.activeSelectionBackground", selection),
        ("list.activeSelectionForeground", text.clone()),
        ("list.hoverBackground", hex(palette.raised)),
        ("input.background", deep),
        ("input.foreground", text.clone()),
        ("input.border", border),
        ("button.background", accent.clone()),
        ("button.foreground", on_accent.clone()),
        ("button.hoverBackground", hex(palette.accent.mix(palette.on_accent, 0.15))),
        ("badge.background", accent.clone()),
        ("badge.foreground", on_accent),
        ("terminal.background", background),
        ("terminal.foreground", text),
        ("terminalCursor.foreground", accent),
    ];
    fields.extend(VSCODE_NAMES.into_iter().zip(ansi(palette)).map(|(key, c)| (key, hex(c))));
    let mut out = String::from("{\n  \"workbench.colorCustomizations\": ");
    object(&mut out, "  ", &fields);
    out.push_str("\n}\n");
    out
}

/// Writes `{ "key": value, … }` whose closing brace sits at `indent`; values are already JSON.
fn object(out: &mut String, indent: &str, fields: &[(&str, String)]) {
    if !out.ends_with(' ') {
        out.push_str(indent);
    }
    out.push_str("{\n");
    for (i, (key, value)) in fields.iter().enumerate() {
        if i > 0 {
            out.push_str(",\n");
        }
        let _ = write!(out, "{indent}  {}: {value}", json_string(key));
    }
    let _ = write!(out, "\n{indent}}}");
}

/// `text` as a quoted JSON string.
fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `"#rrggbb"`, or `"#rrggbbaa"` when the colour is see-through.
fn hex(c: Rgba) -> String {
    if c.a == 255 {
        format!("\"#{:02x}{:02x}{:02x}\"", c.r, c.g, c.b)
    } else {
        format!("\"#{:02x}{:02x}{:02x}{:02x}\"", c.r, c.g, c.b, c.a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The JSON values the templates write: objects, arrays and strings.
    #[derive(Debug, PartialEq)]
    enum Json {
        Object(Vec<(String, Json)>),
        Array(Vec<Json>),
        String(String),
    }

    impl Json {
        fn get(&self, key: &str) -> &Json {
            let Json::Object(fields) = self else { panic!("not an object: {self:?}") };
            &fields.iter().find(|(k, _)| k == key).unwrap_or_else(|| panic!("no {key}")).1
        }

        fn str(&self) -> &str {
            let Json::String(s) = self else { panic!("not a string: {self:?}") };
            s
        }
    }

    /// Parses `text` strictly (no trailing commas, nothing after the value), panicking on anything else.
    fn parse(text: &str) -> Json {
        let mut chars = text.chars().peekable();
        let value = parse_value(&mut chars);
        skip_space(&mut chars);
        assert_eq!(chars.next(), None, "text after the value");
        value
    }

    type Chars<'a> = std::iter::Peekable<std::str::Chars<'a>>;

    fn skip_space(chars: &mut Chars) {
        while chars.next_if(|c| c.is_ascii_whitespace()).is_some() {}
    }

    fn parse_value(chars: &mut Chars) -> Json {
        skip_space(chars);
        match chars.next() {
            Some('{') => {
                let mut fields = Vec::new();
                skip_space(chars);
                if chars.next_if_eq(&'}').is_some() {
                    return Json::Object(fields);
                }
                loop {
                    let Json::String(key) = parse_value(chars) else { panic!("key is not a string") };
                    skip_space(chars);
                    assert_eq!(chars.next(), Some(':'));
                    fields.push((key, parse_value(chars)));
                    skip_space(chars);
                    match chars.next() {
                        Some(',') => {}
                        Some('}') => return Json::Object(fields),
                        other => panic!("unexpected {other:?} in object"),
                    }
                }
            }
            Some('[') => {
                let mut items = Vec::new();
                skip_space(chars);
                if chars.next_if_eq(&']').is_some() {
                    return Json::Array(items);
                }
                loop {
                    items.push(parse_value(chars));
                    skip_space(chars);
                    match chars.next() {
                        Some(',') => {}
                        Some(']') => return Json::Array(items),
                        other => panic!("unexpected {other:?} in array"),
                    }
                }
            }
            Some('"') => {
                let mut s = String::new();
                loop {
                    match chars.next().expect("unterminated string") {
                        '"' => return Json::String(s),
                        '\\' => s.push(match chars.next().expect("unterminated escape") {
                            '"' => '"',
                            '\\' => '\\',
                            '/' => '/',
                            'b' => '\u{8}',
                            'f' => '\u{c}',
                            'n' => '\n',
                            'r' => '\r',
                            't' => '\t',
                            'u' => {
                                let digits: String = chars.by_ref().take(4).collect();
                                char::from_u32(u32::from_str_radix(&digits, 16).unwrap()).unwrap()
                            }
                            other => panic!("bad escape {other:?}"),
                        }),
                        c if u32::from(c) < 0x20 => panic!("raw control character in string"),
                        c => s.push(c),
                    }
                }
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    fn palettes() -> Vec<Palette> {
        let accents = [
            Rgba::rgb(0x4c, 0xc2, 0xff),
            Rgba::rgb(0, 120, 212),
            Rgba::rgb(232, 17, 35),
            Rgba::rgb(16, 124, 16),
            Rgba::rgb(255, 185, 0),
            Rgba::rgb(136, 23, 152),
        ];
        let bases = [
            Rgba::rgb(0, 0, 0),
            Rgba::rgb(255, 255, 255),
            Rgba::rgb(128, 128, 128),
            Rgba::rgb(118, 118, 118),
            Rgba::rgb(200, 30, 30),
            Rgba::rgb(255, 200, 0),
            Rgba::rgb(30, 30, 46),
            Rgba::rgb(137, 180, 250),
            Rgba::rgb(0x1f, 0x3d, 0x2b),
            Rgba::rgb(0xf6, 0xd6, 0xdd),
        ];
        let mut out = Vec::new();
        for accent in accents {
            out.push(Palette::new(Scheme::Dark, accent));
            out.push(Palette::new(Scheme::Light, accent));
            out.extend(bases.iter().map(|&base| Palette::tinted(base, accent)));
        }
        out
    }

    #[test]
    fn colours_read_on_the_background() {
        for palette in palettes() {
            let background = palette.surface.with_alpha(255);
            let colours = ansi(&palette);
            for i in (1..8).chain(9..16) {
                let contrast = colours[i].contrast(background);
                assert!(contrast >= 4.5, "{i} on {background:?}: {contrast}");
                assert_eq!(colours[i].a, 255);
            }
        }
    }

    #[test]
    fn hues_stay_recognisable() {
        for scheme in [Scheme::Dark, Scheme::Light] {
            for accent in [Rgba::rgb(232, 17, 35), Rgba::rgb(16, 124, 16), Rgba::rgb(0, 0, 255), Rgba::rgb(255, 185, 0)]
            {
                let colours = ansi(&Palette::new(scheme, accent));
                for offset in [0, 8] {
                    let [red, green, yellow, blue, magenta, cyan] =
                        [1, 2, 3, 4, 5, 6].map(|i| colours[i + offset]).map(|c| (c.r, c.g, c.b));
                    let context = format!("{scheme:?} {accent:?} {offset}");
                    assert!(red.0 > red.1 && red.0 > red.2, "red {context}");
                    assert!(green.1 > green.0 && green.1 > green.2, "green {context}");
                    assert!(yellow.0 > yellow.2 && yellow.1 > yellow.2, "yellow {context}");
                    assert!(blue.2 > blue.0 && blue.2 > blue.1, "blue {context}");
                    assert!(magenta.0 > magenta.1 && magenta.2 > magenta.1, "magenta {context}");
                    assert!(cyan.1 > cyan.0 && cyan.2 > cyan.0, "cyan {context}");
                }
            }
        }
    }

    #[test]
    fn colours_lean_toward_the_accent() {
        let red = ansi(&Palette::new(Scheme::Dark, Rgba::rgb(232, 17, 35)));
        let blue = ansi(&Palette::new(Scheme::Dark, Rgba::rgb(0, 0, 255)));
        assert!(red[4].r > blue[4].r && red[4].b < blue[4].b);
    }

    #[test]
    fn windows_terminal_scheme_is_json_with_every_colour() {
        let palette = Palette::new(Scheme::Dark, Rgba::rgb(0x4c, 0xc2, 0xff));
        let json = parse(&windows_terminal("Mochi", &palette));
        let Json::Array(schemes) = json.get("schemes") else { panic!("schemes is not an array") };
        let [scheme] = schemes.as_slice() else { panic!("not one scheme") };
        assert_eq!(scheme.get("name").str(), "Mochi");
        assert_eq!(scheme.get("background").str(), "#202024");
        assert_eq!(scheme.get("cursorColor").str(), "#4cc2ff");
        for (key, colour) in TERMINAL_NAMES.into_iter().zip(ansi(&palette)) {
            assert_eq!(scheme.get(key).str(), format!("#{:02x}{:02x}{:02x}", colour.r, colour.g, colour.b));
        }
        for key in ["foreground", "selectionBackground"] {
            assert_eq!(scheme.get(key).str().len(), 7, "{key}");
        }
    }

    #[test]
    fn scheme_names_are_escaped() {
        for name in ["Mochi \"kuro\"", "C:\\themes\\yuzu", "two\nlines\tand \u{1} more", "抹茶 🍵"] {
            let json = parse(&windows_terminal(name, &Palette::new(Scheme::Light, Rgba::rgb(0, 120, 212))));
            let Json::Array(schemes) = json.get("schemes") else { panic!("schemes is not an array") };
            assert_eq!(schemes[0].get("name").str(), name);
        }
    }

    #[test]
    fn vscode_settings_are_json_covering_every_area() {
        for palette in [Palette::new(Scheme::Dark, Rgba::rgb(0, 120, 212)), Palette::new(Scheme::Light, BLACK)] {
            let json = parse(&vscode(&palette));
            let Json::Object(fields) = json.get("workbench.colorCustomizations") else { panic!("not an object") };
            for area in [
                "editor.",
                "sideBar.",
                "activityBar.",
                "statusBar.",
                "titleBar.",
                "tab.",
                "panel.",
                "focusBorder",
                "button.",
                "badge.",
            ] {
                assert!(fields.iter().any(|(k, _)| k.starts_with(area)), "{area}");
            }
            for (key, value) in fields {
                let colour = value.str();
                assert!(
                    colour.starts_with('#')
                        && matches!(colour.len(), 7 | 9)
                        && colour[1..].chars().all(|c| c.is_ascii_hexdigit()),
                    "{key}: {colour}"
                );
            }
            let colours = ansi(&palette);
            for (key, colour) in VSCODE_NAMES.into_iter().zip(colours) {
                let value = &fields.iter().find(|(k, _)| k == key).unwrap().1;
                assert_eq!(value.str(), format!("#{:02x}{:02x}{:02x}", colour.r, colour.g, colour.b));
            }
        }
    }
}
