//! The render role: draws Bits and the Blob's looks with sample data into PNG files, for visual checks and tests.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use mochi_bits::options::Options;
use mochi_bits::{Bit, BitContext, KINDS, Kind};
use mochi_blob::geometry::{self, Boxed};
use mochi_blob::logic::{Mode, Sourced};
use mochi_blob::view;
use mochi_core::time::LocaleNames;
use mochi_glaze::{Palette, Rgba, Scheme, Theme};
use mochi_ui::{DrawOp, Laid, Measure, RectF, layout};
use mochi_windows::paint::{TextMeasurer, render_png};

use crate::args::RenderOptions;

/// Padding around a pill and a popover's content, as on the Bar.
const PILL_PAD: f32 = 10.0;
const POPOVER_PAD: f32 = 14.0;
const MAX_WIDTH: f32 = 420.0;
/// The Blob as it sits in the default Bar's gap: a pill 28 DIPs tall and 160 wide, in its 560 by 560 window.
const BLOB_BASE: f32 = 28.0;
const BLOB_REST_WIDTH: f32 = 160.0;
const BLOB_ROOM: (f32, f32) = (560.0, 524.0);

pub fn run(options: RenderOptions) -> crate::Result {
    let out = PathBuf::from(&options.out);
    std::fs::create_dir_all(&out)?;
    let theme = sample_theme(if options.light { Scheme::Light } else { Scheme::Dark });
    let measure = TextMeasurer::new()?;
    let scale = options.scale_percent as f32 / 100.0;
    if options.bit.as_deref() == Some("blob") {
        for path in render_blob(&theme, &measure, scale, &out)? {
            println!("{}", path.display());
        }
        return Ok(ExitCode::SUCCESS);
    }
    let kinds: Vec<&Kind> = match &options.bit {
        Some(name) => vec![
            mochi_bits::resolve::kind(name)
                .ok_or_else(|| format!("there is no Bit kind '{name}' (or 'blob' for the Blob's looks)"))?,
        ],
        None => KINDS.iter().collect(),
    };
    for kind in kinds {
        match render(kind, options.open, &theme, &measure, scale, &out)? {
            Some(path) => println!("{}", path.display()),
            None => println!("{}: no open look", kind.name),
        }
    }
    Ok(ExitCode::SUCCESS)
}

pub fn sample_theme(scheme: Scheme) -> Theme {
    Theme { palette: Palette::new(scheme, Rgba::rgb(0x4c, 0xc2, 0xff)), ..Theme::default() }
}

/// A Bit of `kind` with `options` and its sample events applied.
fn sample_bit(kind: &Kind, mut options: Options) -> Option<Box<dyn Bit>> {
    let locale = LocaleNames::english();
    // Every kind works with no options except custom, which needs to know where its text comes from; the
    // calendar's sample event comes from a link, which it accepts only when configured.
    match kind.name {
        "custom" => {
            options.insert("source".into(), "echo sample".into());
        }
        "calendar" => {
            options.insert("links".into(), vec!["https://example.com/calendar.ics"].into());
        }
        _ => {}
    }
    let mut bit = (kind.create)(&options, &BitContext { id: kind.name, locale: &locale }).ok()?;
    for event in (kind.sample)() {
        bit.update(&event);
    }
    Some(bit)
}

/// The Bit's closed (or open) look laid out with the sample events applied; None when it has no open look.
pub fn sample_look(kind: &Kind, open: bool, theme: &Theme, measure: &dyn Measure) -> Option<Laid> {
    let bit = sample_bit(kind, Options::new())?;
    let node = if open { bit.open()? } else { bit.closed() };
    Some(layout(&node, MAX_WIDTH, theme, measure))
}

/// The Blob's four looks with sample Bits: a song and a live Custom Bit side by side, a text peek, and the media
/// tab open. Each with its box and its laid-out content.
pub fn blob_looks(theme: &Theme, measure: &dyn Measure) -> Vec<(&'static str, Mode, Boxed, Laid)> {
    let media = sample_bit(&mochi_bits::media::KIND, Options::new()).expect("media");
    let mut live = Options::new();
    live.insert("live".into(), true.into());
    let custom = sample_bit(&mochi_bits::custom::KIND, live).expect("custom");
    let clock = sample_bit(&mochi_bits::clock::KIND, Options::new()).expect("clock");
    let sourced = |id: &str, bit: &dyn Bit| Sourced { id: Some(id.into()), activity: bit.live().expect("live") };
    let activities = [sourced("media", media.as_ref()), sourced("custom", custom.as_ref())];
    let tabs = [("media".to_string(), media.title()), ("clock".to_string(), clock.title())];
    let looks = [
        ("rest", Mode::Rest, view::line()),
        ("live", Mode::Live, view::live(&activities)),
        ("peek", Mode::Peek, view::peek(&Sourced { id: None, activity: view::text_peek("Download finished") })),
        ("open", Mode::Open, view::open(&tabs, 0, media.open().expect("an open look"))),
    ];
    looks
        .into_iter()
        .map(|(name, mode, node)| {
            let laid = layout(&node, geometry::content_room(mode, BLOB_ROOM), theme, measure);
            let boxed = geometry::boxed(mode, (laid.width, laid.height), BLOB_BASE, BLOB_REST_WIDTH, BLOB_ROOM);
            (name, mode, boxed, laid)
        })
        .collect()
}

fn render_blob(theme: &Theme, measure: &dyn Measure, scale: f32, out: &Path) -> crate::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for (name, _, boxed, laid) in blob_looks(theme, measure) {
        let bounds = RectF::new(0.0, 0.0, boxed.width, boxed.height);
        let mut ops =
            vec![DrawOp::Fill { rect: bounds, radius: boxed.radius, colour: theme.palette.surface.with_alpha(255) }];
        ops.extend(laid.ops.into_iter().map(|op| op.offset(boxed.offset.0, boxed.offset.1)));
        let path = out.join(format!("blob-{name}@{}.png", (scale * 100.0).round()));
        render_png(&ops, boxed.width, boxed.height, scale, None, &path)?;
        paths.push(path);
    }
    Ok(paths)
}

fn render(
    kind: &Kind,
    open: bool,
    theme: &Theme,
    measure: &dyn Measure,
    scale: f32,
    out: &Path,
) -> crate::Result<Option<PathBuf>> {
    let Some(laid) = sample_look(kind, open, theme, measure) else { return Ok(None) };
    let pad = if open { POPOVER_PAD } else { PILL_PAD };
    let (w, h) = (laid.width + 2.0 * pad, laid.height + if open { 2.0 * pad } else { 8.0 });
    let bounds = RectF::new(0.0, 0.0, w, h);
    let radius = if open { theme.radius } else { theme.radius.min(h / 2.0) };
    let mut ops = vec![DrawOp::Fill { rect: bounds, radius, colour: theme.palette.surface.with_alpha(255) }];
    let dy = if open { pad } else { ((h - laid.height) / 2.0).round() };
    ops.extend(laid.ops.into_iter().map(|op| op.offset(pad, dy)));
    let suffix = if open { "-open" } else { "" };
    let path = out.join(format!("{}{suffix}@{}.png", kind.name, (scale * 100.0).round()));
    render_png(&ops, w, h, scale, None, &path)?;
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The default Bar is 36 DIPs thick and pills keep 4 DIPs from its sides.
    const PILL_CONTENT_HEIGHT: f32 = 36.0 - 2.0 * 4.0;

    #[test]
    fn every_closed_look_fits_a_default_bar() {
        let measure = TextMeasurer::new().unwrap();
        for scheme in [Scheme::Dark, Scheme::Light] {
            let theme = sample_theme(scheme);
            for kind in KINDS {
                let laid = sample_look(kind, false, &theme, &measure).expect("every Bit has a closed look");
                assert!(laid.height <= PILL_CONTENT_HEIGHT, "{}: {} DIPs tall", kind.name, laid.height);
                assert!(laid.width > 0.0 && laid.width <= MAX_WIDTH, "{}: {} DIPs wide", kind.name, laid.width);
                assert!(!laid.ops.is_empty(), "{} draws nothing", kind.name);
            }
        }
    }

    #[test]
    fn open_looks_have_reachable_controls() {
        let measure = TextMeasurer::new().unwrap();
        let theme = sample_theme(Scheme::Dark);
        for kind in KINDS {
            if let Some(laid) = sample_look(kind, true, &theme, &measure) {
                for hit in &laid.hits {
                    let inside = hit.rect.x >= 0.0
                        && hit.rect.y >= 0.0
                        && hit.rect.right() <= laid.width + 0.5
                        && hit.rect.bottom() <= laid.height + 0.5;
                    assert!(inside, "{}: control '{}' sticks out at {:?}", kind.name, hit.label, hit.rect);
                }
            }
        }
    }

    #[test]
    fn blob_looks_fit_and_keep_their_controls_inside() {
        let measure = TextMeasurer::new().unwrap();
        for scheme in [Scheme::Dark, Scheme::Light] {
            let theme = sample_theme(scheme);
            for (name, mode, boxed, laid) in blob_looks(&theme, &measure) {
                if matches!(mode, Mode::Rest | Mode::Live) {
                    assert_eq!(boxed.height, BLOB_BASE, "{name}: rest and live stay as tall as the gap");
                }
                assert!(boxed.width <= BLOB_ROOM.0 && boxed.height <= BLOB_ROOM.1, "{name}: {boxed:?}");
                let (dx, dy) = boxed.offset;
                assert!(dx >= 0.0 && dy >= 0.0, "{name}: content starts outside at {:?}", boxed.offset);
                assert!(dx + laid.width <= boxed.width + 0.5, "{name}: {} DIPs too wide", laid.width);
                assert!(dy + laid.height <= boxed.height + 0.5, "{name}: {} DIPs too tall", laid.height);
                for hit in &laid.hits {
                    let r = hit.rect.offset(dx, dy);
                    let inside = r.x >= 0.0 && r.y >= 0.0 && r.right() <= boxed.width && r.bottom() <= boxed.height;
                    assert!(inside, "{name}: control '{}' sticks out at {r:?}", hit.label);
                }
            }
        }
    }

    #[test]
    fn renders_the_blob_to_png() {
        let dir = std::env::temp_dir().join(format!("mochi-render-blob-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let measure = TextMeasurer::new().unwrap();
        for scale in [1.0, 1.5, 2.0] {
            for path in render_blob(&sample_theme(Scheme::Dark), &measure, scale, &dir).unwrap() {
                let bytes = std::fs::read(&path).unwrap();
                assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() > 200, "{}", path.display());
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn renders_every_bit_to_png() {
        let dir = std::env::temp_dir().join(format!("mochi-render-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let measure = TextMeasurer::new().unwrap();
        let theme = sample_theme(Scheme::Dark);
        for kind in KINDS {
            for (open, scale) in [(false, 1.0), (false, 2.0), (true, 1.5)] {
                if let Some(path) = render(kind, open, &theme, &measure, scale, &dir).unwrap() {
                    let bytes = std::fs::read(&path).unwrap();
                    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "{}", path.display());
                    assert!(bytes.len() > 200, "{} is suspiciously small", path.display());
                }
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
