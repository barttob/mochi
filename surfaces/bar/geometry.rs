//! Bar geometry: where a Bar sits on its screen, where its pills go, and where a popover opens. Pure and tested.

use mochi_core::config::Edge;
use mochi_core::geometry::Rect;

/// Padding inside a pill along the Bar, DIPs.
pub const PILL_PAD: f32 = 10.0;
/// Space between a pill and the Bar's long sides, DIPs.
pub const PILL_INSET: f32 = 4.0;
/// Space before the first and after the last pill, DIPs.
pub const END_PAD: f32 = 6.0;

/// The strip a Bar takes from `area` (a screen or its work area): `depth` pixels along `edge`.
pub fn strip(area: Rect, edge: Edge, depth: i32) -> Rect {
    match edge {
        Edge::Top => Rect::new(area.x, area.y, area.width, depth),
        Edge::Bottom => Rect::new(area.x, area.bottom() - depth, area.width, depth),
        Edge::Left => Rect::new(area.x, area.y, depth, area.height),
        Edge::Right => Rect::new(area.right() - depth, area.y, depth, area.height),
    }
}

/// The Bar window inside its strip: `margin` pixels from the screen edge and from both ends, flush with the
/// strip's inner side.
pub fn bar_rect(strip: Rect, edge: Edge, margin: i32) -> Rect {
    let m = margin;
    match edge {
        Edge::Top => Rect::new(strip.x + m, strip.y + m, strip.width - 2 * m, strip.height - m),
        Edge::Bottom => Rect::new(strip.x + m, strip.y, strip.width - 2 * m, strip.height - m),
        Edge::Left => Rect::new(strip.x + m, strip.y + m, strip.width - m, strip.height - 2 * m),
        Edge::Right => Rect::new(strip.x, strip.y + m, strip.width - m, strip.height - 2 * m),
    }
}

/// Start and length of each pill along a Bar `length` long. Left pills run from the start, right pills end at
/// the end, and centre pills sit in the middle, pushed aside rather than overlapping the other zones.
pub fn place_pills(zones: [&[f32]; 3], length: f32, gap: f32) -> Vec<(f32, f32)> {
    let total = |pills: &[f32]| pills.iter().sum::<f32>() + gap * pills.len().saturating_sub(1) as f32;
    let [left, centre, right] = zones;
    let mut out = Vec::with_capacity(left.len() + centre.len() + right.len());
    let run = |start: f32, pills: &[f32], out: &mut Vec<(f32, f32)>| {
        let mut x = start;
        for &len in pills {
            out.push((x, len));
            x += len + gap;
        }
    };
    run(END_PAD, left, &mut out);
    let left_end = if left.is_empty() { 0.0 } else { END_PAD + total(left) + gap };
    let right_start = if right.is_empty() { length } else { length - END_PAD - total(right) - gap };
    let centre_len = total(centre);
    let centred = ((length - centre_len) / 2.0).max(left_end).min(right_start - centre_len).max(left_end);
    run(centred, centre, &mut out);
    run(length - END_PAD - total(right), right, &mut out);
    out
}

/// Where a popover `size` pixels big opens for a pill at `anchor` (screen pixels) on a Bar along `edge`: just
/// inside the screen, `gap` pixels off the Bar, centred on the pill where there is room.
pub fn popover_rect(anchor: Rect, size: (i32, i32), edge: Edge, screen: Rect, gap: i32) -> Rect {
    let (w, h) = size;
    let clamp = |v: i32, lo: i32, hi: i32| v.min(hi).max(lo);
    let centred_x = clamp(anchor.x + (anchor.width - w) / 2, screen.x + gap, screen.right() - gap - w);
    let centred_y = clamp(anchor.y + (anchor.height - h) / 2, screen.y + gap, screen.bottom() - gap - h);
    match edge {
        Edge::Top => Rect::new(centred_x, anchor.bottom() + gap, w, h),
        Edge::Bottom => Rect::new(centred_x, anchor.y - gap - h, w, h),
        Edge::Left => Rect::new(anchor.right() + gap, centred_y, w, h),
        Edge::Right => Rect::new(anchor.x - gap - w, centred_y, w, h),
    }
}

/// The focus index after moving `step` places among `count` items, wrapping around.
pub fn step_focus(current: Option<usize>, step: i32, count: usize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let count = count as i32;
    let next = match current {
        Some(i) => (i as i32 + step).rem_euclid(count),
        None if step < 0 => count - 1,
        None => 0,
    };
    Some(next as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect::new(0, 0, 3440, 1440);

    #[test]
    fn strips_hug_their_edge() {
        assert_eq!(strip(SCREEN, Edge::Top, 36), Rect::new(0, 0, 3440, 36));
        assert_eq!(strip(SCREEN, Edge::Bottom, 36), Rect::new(0, 1404, 3440, 36));
        assert_eq!(strip(SCREEN, Edge::Right, 48), Rect::new(3392, 0, 48, 1440));
        let left = Rect::new(-1440, -634, 1440, 2560);
        assert_eq!(strip(left, Edge::Left, 48), Rect::new(-1440, -634, 48, 2560));
    }

    #[test]
    fn floating_bars_keep_their_margin() {
        let top = strip(SCREEN, Edge::Top, 44);
        assert_eq!(bar_rect(top, Edge::Top, 8), Rect::new(8, 8, 3424, 36));
        let bottom = strip(SCREEN, Edge::Bottom, 44);
        assert_eq!(bar_rect(bottom, Edge::Bottom, 8), Rect::new(8, 1396, 3424, 36));
        assert_eq!(bar_rect(top, Edge::Top, 0), top);
    }

    #[test]
    fn zones_fill_from_their_ends_and_the_middle() {
        let placed = place_pills([&[100.0, 50.0], &[200.0], &[80.0]], 1000.0, 6.0);
        assert_eq!(placed[0], (END_PAD, 100.0));
        assert_eq!(placed[1], (END_PAD + 106.0, 50.0));
        assert_eq!(placed[2], (400.0, 200.0));
        assert_eq!(placed[3], (1000.0 - END_PAD - 80.0, 80.0));
    }

    #[test]
    fn centre_zone_moves_aside_for_a_long_left_zone() {
        let placed = place_pills([&[500.0], &[200.0], &[]], 1000.0, 6.0);
        assert_eq!(placed[1].0, END_PAD + 500.0 + 6.0);
    }

    #[test]
    fn popovers_open_off_the_bar_and_stay_on_screen() {
        let pill = Rect::new(3300, 4, 120, 28);
        let r = popover_rect(pill, (300, 200), Edge::Top, SCREEN, 8);
        assert_eq!((r.y, r.right()), (40, 3440 - 8));
        let r = popover_rect(Rect::new(1000, 1408, 100, 28), (300, 200), Edge::Bottom, SCREEN, 8);
        assert_eq!((r.x, r.bottom()), (900, 1400));
        let r = popover_rect(Rect::new(4, 700, 40, 40), (300, 200), Edge::Left, SCREEN, 8);
        assert_eq!((r.x, r.y), (52, 620));
    }

    #[test]
    fn focus_wraps() {
        assert_eq!(step_focus(None, 1, 3), Some(0));
        assert_eq!(step_focus(None, -1, 3), Some(2));
        assert_eq!(step_focus(Some(2), 1, 3), Some(0));
        assert_eq!(step_focus(Some(0), -1, 3), Some(2));
        assert_eq!(step_focus(Some(0), 1, 0), None);
    }
}
