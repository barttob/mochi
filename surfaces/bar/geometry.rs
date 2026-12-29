//! Bar geometry: where a Bar sits on its screen, where its pills go, where a popover or peek opens, keyboard stops
//! and where a dragged item lands. Pure and tested.

use mochi_core::config::Edge;
use mochi_core::geometry::{Rect, Slot};

/// Padding inside a pill along the Bar, DIPs.
pub const PILL_PAD: f32 = 10.0;
/// Space between a pill and the Bar's long sides, DIPs.
pub const PILL_INSET: f32 = 4.0;
/// Space before the first and after the last pill, DIPs.
pub const END_PAD: f32 = 6.0;
/// How far the pointer moves along the Bar, DIPs, from where it pressed an item before the item is dragged.
pub const DRAG_START: f32 = 6.0;

/// The strip a Bar takes from `area` (a screen or its work area): `depth` pixels along `edge`.
pub fn strip(area: Rect, edge: Edge, depth: i32) -> Rect {
    match edge {
        Edge::Top => Rect::new(area.x, area.y, area.width, depth),
        Edge::Bottom => Rect::new(area.x, area.bottom() - depth, area.width, depth),
        Edge::Left => Rect::new(area.x, area.y, depth, area.height),
        Edge::Right => Rect::new(area.right() - depth, area.y, depth, area.height),
    }
}

/// A side Bar's Blob uses the same dimensions as a centred horizontal gap, without reserving screen space.
pub(crate) fn detached_blob(screen: Rect, work: Rect, scale: f32, edge: Edge, thickness: f32, width: f32) -> Slot {
    // Stay centred on the physical screen, but don't put the notch or its input strip behind the taskbar.
    let screen = Rect::new(screen.x, work.y, screen.width, work.height);
    let bar = strip(screen, edge, (thickness * scale).round() as i32);
    let inset = (PILL_INSET * scale).round() as i32;
    let width = (width * scale).round() as i32;
    let gap = Rect::new(screen.x + screen.width / 2 - width / 2, bar.y + inset, width, bar.height - 2 * inset);
    Slot { screen, bar, gap, edge, scale }
}

/// The Bar window inside its strip, flush with the inner side. Horizontal Bars are centred between
/// the end margins, capped at `max_width` pixels when nonzero.
pub fn bar_rect(strip: Rect, edge: Edge, margin: i32, max_width: i32) -> Rect {
    let m = margin;
    match edge {
        Edge::Top | Edge::Bottom => {
            let available = strip.width - 2 * m;
            let width = if max_width > 0 { available.min(max_width) } else { available };
            let y = if edge == Edge::Top { strip.y + m } else { strip.y };
            Rect::new(strip.x + (strip.width - width) / 2, y, width, strip.height - m)
        }
        Edge::Left => Rect::new(strip.x + m, strip.y + m, strip.width - m, strip.height - 2 * m),
        Edge::Right => Rect::new(strip.x, strip.y + m, strip.width - m, strip.height - 2 * m),
    }
}

/// Where the pills of a Bar `length` long go: its start and length. They take `max_width` at most when it is nonzero,
/// in the middle; the rail behind them goes on to the ends.
pub fn content(length: f32, max_width: f32) -> (f32, f32) {
    let taken = if max_width > 0.0 { length.min(max_width) } else { length };
    ((length - taken) / 2.0, taken)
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

/// The part of the work area on the inner side of the Bar, with a gap on every side.
pub(crate) fn popover_room(anchor: Rect, edge: Edge, screen: Rect, gap: i32) -> Rect {
    let (mut x, mut y) = (screen.x + gap, screen.y + gap);
    let (mut right, mut bottom) = (screen.right() - gap, screen.bottom() - gap);
    match edge {
        Edge::Top => y = y.max(anchor.bottom() + gap).min(bottom - 1),
        Edge::Bottom => bottom = bottom.min(anchor.y - gap).max(y + 1),
        Edge::Left => x = x.max(anchor.right() + gap).min(right - 1),
        Edge::Right => right = right.min(anchor.x - gap).max(x + 1),
    }
    Rect::new(x, y, (right - x).max(1), (bottom - y).max(1))
}

/// How wide a pill's content is laid out on a Bar at the side of the screen whose pills are `inner` DIPs wide. A
/// narrow Bar shows it smaller instead, so that its icons are not cut.
pub fn upright_room(inner: f32) -> f32 {
    (inner - 2.0).max(26.0)
}

/// Where a popover `size` pixels big opens for a pill at `anchor` (screen pixels) on a Bar along `edge`: just
/// inside the screen, `gap` pixels off the Bar, centred on the pill where there is room.
pub fn popover_rect(anchor: Rect, size: (i32, i32), edge: Edge, screen: Rect, gap: i32) -> Rect {
    let room = popover_room(anchor, edge, screen, gap);
    let (w, h) = (size.0.min(room.width), size.1.min(room.height));
    let x = (anchor.x + (anchor.width - w) / 2).clamp(room.x, room.right() - w);
    let y = (anchor.y + (anchor.height - h) / 2).clamp(room.y, room.bottom() - h);
    match edge {
        Edge::Top => Rect::new(x, room.y, w, h),
        Edge::Bottom => Rect::new(x, room.bottom() - h, w, h),
        Edge::Left => Rect::new(room.x, y, w, h),
        Edge::Right => Rect::new(room.right() - w, y, w, h),
    }
}

/// The window of a popover for a pill at `anchor`: around the pill it grows out of and every place a popover up to
/// `widest` pixels wide can take, with `margin` for a spring that goes too far. It stays while the popover changes
/// size, so that only the panel in it moves.
pub(crate) fn popover_frame(anchor: Rect, widest: i32, edge: Edge, screen: Rect, gap: i32, margin: i32) -> Rect {
    popover_rect(anchor, (widest, screen.height), edge, screen, gap).union(&anchor).grown(margin)
}

/// Where a peek `size` pixels big opens beside `owner` (a popover, screen pixels) for an item at `anchor`: to its
/// right when there is room on `screen`, else to its left, level with the item and kept on the screen.
pub fn beside(anchor: Rect, owner: Rect, size: (i32, i32), screen: Rect, gap: i32) -> Rect {
    let w = size.0.min((screen.width - 2 * gap).max(1));
    let h = size.1.min((screen.height - 2 * gap).max(1));
    let y = (anchor.y + (anchor.height - h) / 2).min(screen.bottom() - gap - h).max(screen.y + gap);
    let right = screen.right() - owner.right() - 2 * gap;
    let left = owner.x - screen.x - 2 * gap;
    let x = if right >= w || right > left { owner.right() + gap } else { owner.x - gap - w };
    Rect::new(x.min(screen.right() - gap - w).max(screen.x + gap), y, w, h)
}

/// Where keyboard focus stops on a Bar, in order: `(pill, None)` for a pill, or `(pill, Some(n))` for each item of
/// a pill with items. `pills` holds each pill's item count, or None for a pill focus passes over.
pub fn focus_stops(pills: &[Option<usize>]) -> Vec<(usize, Option<usize>)> {
    let mut stops = Vec::with_capacity(pills.len());
    for (pill, items) in pills.iter().enumerate() {
        match items {
            None => {}
            Some(0) => stops.push((pill, None)),
            Some(n) => stops.extend((0..*n).map(|i| (pill, Some(i)))),
        }
    }
    stops
}

/// Translate along the Bar only, keeping the grabbed point under the pointer until the item reaches an edge.
pub(super) fn drag_offset(start: f32, length: f32, grab: f32, pointer: f32, extent: f32) -> f32 {
    (pointer - grab).clamp(0.0, (extent - length).max(0.0)) - start
}

/// The position (0 is first) an item lands at when it is dragged from position `from` to `at` along the Bar, among
/// items spanning `spans` (start and length along the Bar, in order): after every other item whose middle it
/// passed.
pub fn drop_index(spans: &[(f32, f32)], from: usize, at: f32) -> usize {
    spans.iter().enumerate().filter(|&(i, &(start, length))| i != from && start + length / 2.0 < at).count()
}

/// Where along the Bar to mark the place an item dragged from position `from` lands at position `to` (see
/// `drop_index`): between the two items it goes between, or at the end of the row. None when it stays put.
pub fn drop_marker(spans: &[(f32, f32)], from: usize, to: usize) -> Option<f32> {
    let end = |i: usize| spans.get(i).map(|&(start, length)| start + length);
    let start = |i: usize| spans.get(i).map(|&(start, _)| start);
    let (before, after) = match to.cmp(&from) {
        std::cmp::Ordering::Equal => return None,
        // It goes in front of the item now at `to`.
        std::cmp::Ordering::Less => (to.checked_sub(1).and_then(end), start(to)),
        // It goes behind the item now at `to`.
        std::cmp::Ordering::Greater => (end(to), start(to + 1)),
    };
    match (before, after) {
        (Some(a), Some(b)) => Some((a + b) / 2.0),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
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
    fn a_popovers_window_holds_its_pill_and_the_panel_at_every_size() {
        let left_screen = Rect::new(-1440, -634, 1440, 2560);
        for (screen, edge, anchor) in [
            (SCREEN, Edge::Top, Rect::new(3300, 4, 130, 28)),
            (SCREEN, Edge::Bottom, Rect::new(6, 1408, 40, 28)),
            (left_screen, Edge::Left, Rect::new(-1436, 200, 40, 90)),
            (left_screen, Edge::Right, Rect::new(-44, 1880, 40, 30)),
        ] {
            let frame = popover_frame(anchor, 408, edge, screen, 8, 24);
            assert!(frame.contains(&anchor.grown(24)), "{edge:?}: {frame:?}");
            for size in [(120, 60), (408, 900), (300, 4000)] {
                let panel = popover_rect(anchor, size, edge, screen, 8);
                assert!(frame.contains(&panel.grown(24)), "{edge:?} {size:?}: {panel:?} in {frame:?}");
            }
        }
    }

    #[test]
    fn detached_blob_centres_on_the_screen_at_either_edge() {
        let screen = Rect::new(-1440, -634, 1440, 2560);
        for scale in [1.0, 1.5, 2.0] {
            for edge in [Edge::Top, Edge::Bottom] {
                let slot = detached_blob(screen, screen, scale, edge, 36.0, 160.0);
                assert_eq!(slot.gap.x + slot.gap.width / 2, -720);
                assert_eq!(slot.gap.height, (28.0 * scale) as i32);
                if edge == Edge::Top {
                    assert_eq!(slot.bar.y, screen.y);
                    assert_eq!(slot.gap.y, screen.y + (4.0 * scale) as i32);
                } else {
                    assert_eq!(slot.bar.bottom(), screen.bottom());
                    assert_eq!(slot.gap.bottom(), screen.bottom() - (4.0 * scale) as i32);
                }
            }
        }
    }

    #[test]
    fn detached_notch_avoids_reserved_edges_without_shifting_sideways() {
        let work = Rect::new(44, 30, 3396, 1370);
        let top = detached_blob(SCREEN, work, 1.0, Edge::Top, 36.0, 160.0);
        let bottom = detached_blob(SCREEN, work, 1.0, Edge::Bottom, 36.0, 160.0);
        assert_eq!(top.screen.y, 30);
        assert_eq!(top.bar.bottom(), 66);
        assert_eq!(bottom.screen.bottom(), 1400);
        assert_eq!(bottom.bar.y, 1364);
        assert_eq!(top.gap.x, 1640);
        assert_eq!(bottom.gap.x, 1640);
    }

    #[test]
    fn floating_bars_keep_their_margin() {
        let top = strip(SCREEN, Edge::Top, 44);
        assert_eq!(bar_rect(top, Edge::Top, 8, 0), Rect::new(8, 8, 3424, 36));
        let bottom = strip(SCREEN, Edge::Bottom, 44);
        assert_eq!(bar_rect(bottom, Edge::Bottom, 8, 3440), Rect::new(8, 1396, 3424, 36));
        assert_eq!(bar_rect(top, Edge::Top, 0, 0), top);
    }

    #[test]
    fn width_limit_centres_the_bar_without_changing_its_height() {
        let screen = Rect::new(-3440, -100, 3440, 1440);
        for scale in [1.0, 1.5, 2.0] {
            let px = |dip: f32| (dip * scale) as i32;
            for edge in [Edge::Top, Edge::Bottom] {
                let area = strip(screen, edge, px(48.0 + 8.0));
                let bar = bar_rect(area, edge, px(8.0), px(1440.0));
                let y = if edge == Edge::Top { screen.y + px(8.0) } else { area.y };
                assert_eq!(bar, Rect::new(-1720 - px(720.0), y, px(1440.0), px(48.0)));
            }
        }
        let side = strip(screen, Edge::Right, 48);
        assert_eq!(bar_rect(side, Edge::Right, 0, 960), side);
    }

    #[test]
    fn a_width_limit_keeps_the_pills_in_the_middle_of_a_longer_rail() {
        assert_eq!(content(3440.0, 0.0), (0.0, 3440.0));
        assert_eq!(content(3440.0, 1920.0), (760.0, 1920.0));
        assert_eq!(content(1280.0, 1920.0), (0.0, 1280.0), "a screen narrower than the limit");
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
    fn peeks_open_beside_a_popover_level_with_the_item() {
        let popover = Rect::new(1000, 40, 300, 400);
        let item = Rect::new(1010, 200, 280, 40);
        assert_eq!(beside(item, popover, (200, 100), SCREEN, 8), Rect::new(1308, 170, 200, 100));
        // No room on the right: to the left.
        let popover = Rect::new(3130, 40, 300, 400);
        let r = beside(Rect::new(3140, 60, 280, 40), popover, (200, 100), SCREEN, 8);
        assert_eq!((r.right(), r.y), (3122, 30));
        // Near the bottom it stays on the screen.
        let r = beside(Rect::new(1010, 1420, 280, 20), Rect::new(1000, 1000, 300, 440), (200, 100), SCREEN, 8);
        assert_eq!(r.bottom(), 1432);
    }

    #[test]
    fn large_popovers_leave_the_bar_and_neighbouring_screens_clear() {
        let work = Rect::new(-1000, -240, 1000, 720);
        let full = (1600, 1400);
        let top = Rect::new(-970, -240, 60, 60);
        let bottom = Rect::new(-50, 420, 50, 60);
        assert_eq!(popover_rect(top, full, Edge::Top, work, 12), Rect::new(-988, -168, 976, 636));
        assert_eq!(popover_rect(bottom, full, Edge::Bottom, work, 12), Rect::new(-988, -228, 976, 636));
        assert_eq!(popover_rect(top, full, Edge::Left, work, 12), Rect::new(-898, -228, 886, 696));
        assert_eq!(popover_rect(bottom, full, Edge::Right, work, 12), Rect::new(-988, -228, 926, 696));
    }

    #[test]
    fn a_peek_stays_on_its_monitor_when_neither_side_fits() {
        let work = Rect::new(-800, -200, 800, 600);
        let owner = Rect::new(-550, -190, 400, 560);
        let item = Rect::new(-530, 320, 360, 40);
        assert_eq!(beside(item, owner, (320, 140), work, 10), Rect::new(-790, 250, 320, 140));
        assert_eq!(beside(item, owner, (920, 700), work, 10), Rect::new(-790, -190, 780, 580));
    }

    #[test]
    fn focus_stops_on_each_item_then_moves_on() {
        let stops = focus_stops(&[Some(0), None, Some(3), Some(0)]);
        assert_eq!(stops, [(0, None), (2, Some(0)), (2, Some(1)), (2, Some(2)), (3, None)]);
        assert!(focus_stops(&[None]).is_empty());
    }

    #[test]
    fn dragged_items_land_past_the_middles_they_cross() {
        // Three 30-DIP items from 100.
        let spans = [(100.0, 30.0), (130.0, 30.0), (160.0, 30.0)];
        assert_eq!(drop_index(&spans, 0, 110.0), 0, "barely moved");
        assert_eq!(drop_index(&spans, 0, 150.0), 1, "past the second's middle");
        assert_eq!(drop_index(&spans, 0, 400.0), 2, "past the end");
        assert_eq!(drop_index(&spans, 2, 50.0), 0, "before the start");
        assert_eq!(drop_index(&spans, 2, 140.0), 1);
        assert_eq!(drop_index(&spans, 1, 150.0), 1, "over itself");
    }

    #[test]
    fn the_marker_shows_where_the_item_goes() {
        let spans = [(100.0, 30.0), (132.0, 30.0), (164.0, 30.0)];
        assert_eq!(drop_marker(&spans, 1, 1), None);
        assert_eq!(drop_marker(&spans, 2, 0), Some(100.0), "in front of the first");
        assert_eq!(drop_marker(&spans, 2, 1), Some(131.0), "between the first and second");
        assert_eq!(drop_marker(&spans, 0, 1), Some(163.0), "behind the second");
        assert_eq!(drop_marker(&spans, 0, 2), Some(194.0), "after the last");
    }
}
