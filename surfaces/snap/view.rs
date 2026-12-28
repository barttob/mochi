//! How zones look: a see-through box in the theme's colours with the zone's name in the middle.

use mochi_core::config::SnapConfig;
use mochi_core::geometry::Rect;
use mochi_core::snap::LAYOUTS;
use mochi_glaze::{Rgba, TextSize, Theme};
use mochi_ui::{DrawOp, Font, RectF};

/// The height of a zone's name line, DIPs.
pub const NAME: f32 = 40.0;

/// A zone's colour: the dragged window and what is under it stay visible.
pub fn colour(active: bool, theme: &Theme) -> Rgba {
    if active { theme.palette.accent.with_alpha(120) } else { theme.palette.surface.with_alpha(150) }
}

/// Draws a zone's name in a line as wide as the zone, given in DIPs.
pub fn name(name: &str, theme: &Theme) -> impl Fn(f32) -> Vec<DrawOp> {
    let op = |rect| DrawOp::Text {
        rect,
        text: name.to_string(),
        font: Font { family: theme.font.clone(), size: theme.text_size(TextSize::Title), bold: true },
        colour: theme.palette.text,
        centre: true,
    };
    move |width: f32| vec![op(RectF::new(0.0, 0.0, width, NAME))]
}

/// Each built-in layout as it shows on a screen of `width` × `height` DIPs with its second zone active, for
/// `mochi render snap` and tests.
pub fn samples(width: f32, height: f32, theme: &Theme) -> Vec<(&'static str, Vec<DrawOp>)> {
    let work = Rect::new(0, 0, width as i32, height as i32);
    let look = |layout: &'static str| {
        let config = SnapConfig { layout: toml_text(layout), ..SnapConfig::default() };
        let settings = config.settings();
        let mut ops = Vec::new();
        for (i, zone) in settings.zones.on(work).iter().enumerate() {
            let r = zone.rect(work, i32::from(settings.gap));
            let rect = RectF::new(r.x as f32, r.y as f32, r.width as f32, r.height as f32);
            ops.push(DrawOp::Fill { rect, radius: theme.radius, colour: colour(i == 1, theme) });
            let y = rect.y + (rect.h - NAME) / 2.0;
            ops.extend(name(&zone.name, theme)(rect.w).into_iter().map(|op| op.offset(rect.x, y)));
        }
        (layout, ops)
    };
    LAYOUTS.into_iter().map(look).collect()
}

fn toml_text(text: &str) -> toml::Spanned<String> {
    toml::Spanned::new(0..0, text.to_string())
}
