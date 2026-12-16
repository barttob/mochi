//! The render role: draws Bits with their sample data into PNG files, for visual checks and tests.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use mochi_bits::{BitContext, KINDS, Kind};
use mochi_core::time::LocaleNames;
use mochi_glaze::{Palette, Rgba, Scheme, Theme};
use mochi_ui::{DrawOp, Laid, Measure, RectF, layout};
use mochi_windows::paint::{TextMeasurer, render_png};

use crate::args::RenderOptions;

/// Padding around a pill and a popover's content, as on the Bar.
const PILL_PAD: f32 = 10.0;
const POPOVER_PAD: f32 = 14.0;
const MAX_WIDTH: f32 = 420.0;

pub fn run(options: RenderOptions) -> crate::Result {
    let kinds: Vec<&Kind> = match &options.bit {
        Some(name) => vec![mochi_bits::resolve::kind(name).ok_or_else(|| format!("there is no Bit kind '{name}'"))?],
        None => KINDS.iter().collect(),
    };
    let out = PathBuf::from(&options.out);
    std::fs::create_dir_all(&out)?;
    let theme = sample_theme(if options.light { Scheme::Light } else { Scheme::Dark });
    let measure = TextMeasurer::new()?;
    let scale = options.scale_percent as f32 / 100.0;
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

/// The Bit's closed (or open) look laid out with the sample events applied; None when it has no open look.
pub fn sample_look(kind: &Kind, open: bool, theme: &Theme, measure: &dyn Measure) -> Option<Laid> {
    let locale = LocaleNames::english();
    // Every kind works with no options except custom, which needs to know where its text comes from.
    let mut options = mochi_bits::options::Options::new();
    if kind.name == "custom" {
        options.insert("source".into(), "echo sample".into());
    }
    let mut bit = (kind.create)(&options, &BitContext { id: kind.name, locale: &locale }).ok()?;
    for event in (kind.sample)() {
        bit.update(&event);
    }
    let node = if open { bit.open()? } else { bit.closed() };
    Some(layout(&node, MAX_WIDTH, theme, measure))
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
