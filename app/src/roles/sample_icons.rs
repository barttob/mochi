//! Made-up icons for the apps in sample data, which have none of their own: `mochi render` puts them where the shell
//! would show an app's icon.

use mochi_glaze::{Rgba, Theme};
use mochi_ui::{DrawOp, Font, Mark, RectF, glyph};

const CODE: char = '\u{E943}';
const GAME: char = '\u{E7FC}';
const CHAT: char = '\u{E8BD}';
const MAIL: char = '\u{E715}';
const WIFI: char = '\u{E701}';

/// What an app's name or its window's title has in it, the icon's colour and its glyph. The first match counts.
const APPS: [(&str, Rgba, char); 14] = [
    ("Visual Studio Code", Rgba::rgb(43, 125, 214), CODE),
    ("Terminal", Rgba::rgb(74, 80, 98), glyph::TERMINAL),
    ("Firefox", Rgba::rgb(236, 112, 58), glyph::GLOBE),
    ("Figma", Rgba::rgb(158, 92, 226), glyph::COLOUR),
    ("Notepad", Rgba::rgb(58, 158, 190), glyph::NOTE),
    ("Spotify", Rgba::rgb(38, 166, 98), glyph::MUSIC),
    ("Steam", Rgba::rgb(52, 86, 138), GAME),
    ("Discord", Rgba::rgb(100, 108, 236), CHAT),
    ("Photos", Rgba::rgb(206, 84, 142), glyph::PICTURE),
    ("Outlook", Rgba::rgb(40, 112, 200), MAIL),
    ("File Explorer", Rgba::rgb(222, 160, 44), glyph::FOLDER),
    ("OneDrive", Rgba::rgb(56, 146, 220), glyph::CLOUD),
    ("Network", Rgba::rgb(84, 96, 122), WIFI),
    ("Safely Remove", Rgba::rgb(84, 96, 122), glyph::USB),
];
/// The apps in Box's sample folder, which shows no names.
const OFFICE: [Rgba; 3] = [Rgba::rgb(43, 108, 206), Rgba::rgb(34, 140, 84), Rgba::rgb(206, 88, 50)];
const MOCHI: Rgba = Rgba::rgb(72, 100, 190);

/// `ops` with an icon in place of each plain app glyph whose app is known: from the `places` it is in, which are
/// controls or windows with their names, else from the words after it.
pub fn dress(ops: Vec<DrawOp>, places: &[(RectF, &str)], theme: &Theme) -> Vec<DrawOp> {
    let plain = glyph::APP.to_string();
    let mut in_folder = 0;
    let mut out = Vec::with_capacity(ops.len());
    for (i, op) in ops.iter().enumerate() {
        let DrawOp::Text { rect, text, .. } = op else {
            out.push(op.clone());
            continue;
        };
        if *text != plain {
            out.push(op.clone());
            continue;
        }
        let (x, y) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
        let labels = places.iter().filter(|(place, _)| place.contains(x, y)).map(|(_, name)| *name);
        let words = ops[i + 1..].iter().filter_map(|op| match op {
            DrawOp::Text { text, font, .. } if font.family != theme.icon_font => Some(text.as_str()),
            _ => None,
        });
        let names: Vec<&str> = labels.chain(words.take(2)).collect();
        let folder = names.first() == Some(&"Office");
        let app = names.iter().find_map(|name| APPS.iter().find(|(app, ..)| name.contains(app)));
        let app = app.filter(|_| !folder);
        let white = Rgba::rgb(255, 255, 255);
        let tile = |colour| DrawOp::Fill { rect: *rect, radius: rect.w * 0.26, colour };
        let picture = |glyph: char| DrawOp::Text {
            rect: *rect,
            text: glyph.to_string(),
            font: Font { family: theme.icon_font.clone(), size: rect.w * 0.58, bold: false },
            colour: white,
            centre: true,
        };
        if let Some((_, colour, glyph)) = app {
            out.extend([tile(*colour), picture(*glyph)]);
        } else if folder {
            out.push(tile(OFFICE[in_folder % OFFICE.len()]));
            in_folder += 1;
        } else if names.iter().any(|name| name.contains("Mochi Shell")) {
            let inner: RectF = rect.inset(rect.w * 0.16);
            out.extend([tile(MOCHI), DrawOp::Mark { rect: inner, mark: Mark::Mochi, colour: white }]);
        } else {
            out.push(op.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use mochi_core::geometry::Rect;
    use mochi_glaze::Scheme;
    use mochi_windows::paint::TextMeasurer;

    use super::*;
    use crate::roles::render::{flip_looks, sample_theme};

    #[test]
    fn every_window_in_flip_has_the_icon_of_its_own_app() {
        let theme = sample_theme(Scheme::Dark);
        let measure = TextMeasurer::new().unwrap();
        let expected = [CODE, glyph::GLOBE, glyph::TERMINAL, MAIL, glyph::FOLDER, glyph::MUSIC, glyph::NOTE];
        let looks = flip_looks(&theme, &measure, Rect::new(0, 0, 1920, 1032), 1.0);
        for (name, look, apps) in looks.into_iter().filter(|(name, ..)| ["icons", "list", "grid"].contains(name)) {
            let tiles = look.tiles.clone();
            let places: Vec<_> = apps.iter().map(|(rect, app)| (*rect, app.as_str())).collect();
            let ops = dress(look.ops, &places, &theme);
            assert_eq!(tiles.len(), expected.len(), "{name}");
            for (tile, glyph) in tiles.iter().zip(expected) {
                // The made-up icons are the only white glyphs; a minimised window in the grid has two.
                let drawn: Vec<&str> = ops
                    .iter()
                    .filter_map(|op| match op {
                        DrawOp::Text { rect, text, font, colour, .. }
                            if font.family == theme.icon_font
                                && *colour == Rgba::rgb(255, 255, 255)
                                && tile.rect.contains(rect.x + rect.w / 2.0, rect.y + rect.h / 2.0) =>
                        {
                            Some(text.as_str())
                        }
                        _ => None,
                    })
                    .collect();
                let own = glyph.to_string();
                assert!(drawn.contains(&own.as_str()), "{name}: window {} has {drawn:?}", tile.index);
                let others = expected.iter().filter(|other| **other != glyph).map(char::to_string);
                assert!(others.into_iter().all(|other| !drawn.contains(&other.as_str())), "{name}: {drawn:?}");
            }
        }
    }
}
