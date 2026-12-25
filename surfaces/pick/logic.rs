//! Which part of a screen a drag covers, and what to darken around it. All in physical pixels from the screen's corner.

use mochi_core::geometry::Rect;

/// Shorter drags are slips of the hand.
const LEAST: i32 = 5;

/// The part between two points, kept on a screen of `width` × `height`.
pub fn between(a: (i32, i32), b: (i32, i32), width: i32, height: i32) -> Rect {
    let on = |(x, y): (i32, i32)| (x.clamp(0, width), y.clamp(0, height));
    let (a, b) = (on(a), on(b));
    Rect::new(a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs())
}

/// Whether someone meant to choose this part.
pub fn is_meant(part: Rect) -> bool {
    part.width >= LEAST && part.height >= LEAST
}

/// Everything around `part` on a screen of `width` × `height`: above, below, and beside it.
pub fn around(part: Rect, width: i32, height: i32) -> [Rect; 4] {
    [
        Rect::new(0, 0, width, part.y),
        Rect::new(0, part.bottom(), width, height - part.bottom()),
        Rect::new(0, part.y, part.x, part.height),
        Rect::new(part.right(), part.y, width - part.right(), part.height),
    ]
}

/// A frame `line` thick just outside `part`.
pub fn frame(part: Rect, line: i32) -> [Rect; 4] {
    let (x, y, width) = (part.x - line, part.y - line, part.width + 2 * line);
    [
        Rect::new(x, y, width, line),
        Rect::new(x, part.bottom(), width, line),
        Rect::new(x, part.y, line, part.height),
        Rect::new(part.right(), part.y, line, part.height),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_goes_any_way_and_stays_on_its_screen() {
        assert_eq!(between((30, 40), (10, 15), 100, 100), Rect::new(10, 15, 20, 25));
        assert_eq!(between((50, 50), (900, -20), 100, 80), Rect::new(50, 0, 50, 50));
        assert!(!is_meant(between((50, 50), (52, 90), 100, 100)));
        assert!(is_meant(between((50, 50), (60, 60), 100, 100)));
    }

    #[test]
    fn what_is_darkened_and_the_part_make_the_whole_screen() {
        let part = Rect::new(10, 20, 30, 40);
        let area = |r: &Rect| r.width * r.height;
        let around = around(part, 200, 100);
        assert_eq!(around.iter().map(area).sum::<i32>() + area(&part), 200 * 100);
        assert!(around.iter().all(|r| r.width >= 0 && r.height >= 0));
        let frame = frame(part, 2);
        assert_eq!(frame.iter().map(area).sum::<i32>(), 34 * 44 - 30 * 40, "a ring without overlaps");
    }
}
