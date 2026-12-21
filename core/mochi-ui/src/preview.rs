//! Pointer-following copies of laid-out items. The original layout remains the drop target map.

use mochi_glaze::Theme;

use crate::{DrawOp, RectF};

/// Lift an item above the other controls, preserving its content and state decoration. `rect` is in the
/// source draw list's coordinates; `offset` includes any translation from layout to window coordinates.
pub fn item(
    source: &[DrawOp],
    rect: RectF,
    offset: (f32, f32),
    radius: f32,
    theme: &Theme,
) -> impl Iterator<Item = DrawOp> {
    let (dx, dy) = offset;
    let bounds = rect.offset(dx, dy);
    let fill = DrawOp::Fill { rect: bounds, radius, colour: theme.palette.raised };
    let edge = DrawOp::Stroke { rect: bounds.inset(1.0), radius, colour: theme.palette.accent, width: 2.0 };
    let content = source.iter().filter(move |op| {
        let r = match op {
            DrawOp::Fill { rect, .. }
            | DrawOp::Stroke { rect, .. }
            | DrawOp::Text { rect, .. }
            | DrawOp::AppIcon { rect, .. }
            | DrawOp::Thumbnail { rect, .. } => rect,
        };
        // Exclude enclosing backgrounds, even if centred on this item. Allow for layout rounding.
        r.x >= rect.x - 0.5
            && r.y >= rect.y - 0.5
            && r.right() <= rect.right() + 0.5
            && r.bottom() <= rect.bottom() + 0.5
    });
    std::iter::once(fill).chain(content.cloned().map(move |op| op.offset(dx, dy))).chain(std::iter::once(edge))
}
