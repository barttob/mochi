//! Where Box's window goes on a screen: at `[box] position` of the work area, never larger than it.

use mochi_core::config::BoxPosition;
use mochi_core::geometry::Rect;

/// Room kept between the window and the work area's sides, DIPs.
const MARGIN: f32 = 12.0;

/// The size Box gets on a work area at `scale`, DIPs: `wanted`, or less where that does not fit.
pub fn size(work: Rect, scale: f32, wanted: (f32, f32)) -> (f32, f32) {
    let fit = |wanted: f32, room: i32| wanted.min(room as f32 / scale - 2.0 * MARGIN).max(1.0);
    (fit(wanted.0, work.width), fit(wanted.1, work.height))
}

/// The window's rectangle, pixels, for a `size` in DIPs.
pub fn place(work: Rect, scale: f32, position: BoxPosition, size: (f32, f32)) -> Rect {
    use BoxPosition::*;
    let w = ((size.0 * scale).round() as i32).clamp(1, work.width.max(1));
    let h = ((size.1 * scale).round() as i32).clamp(1, work.height.max(1));
    let margin = (MARGIN * scale).round() as i32;
    let x = match position {
        TopLeft | BottomLeft => work.x + margin,
        Centre | Top | Bottom => work.x + (work.width - w) / 2,
        TopRight | BottomRight => work.right() - w - margin,
    };
    let y = match position {
        TopLeft | Top | TopRight => work.y + margin,
        Centre => work.y + (work.height - h) / 2,
        BottomLeft | Bottom | BottomRight => work.bottom() - h - margin,
    };
    Rect::new(x, y, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_position_stays_on_the_work_area() {
        for work in [Rect::new(-1440, -300, 1440, 2560), Rect::new(0, 36, 1280, 684)] {
            for scale in [1.0, 1.5, 2.0] {
                let size = size(work, scale, (1200.0, 1000.0));
                for name in BoxPosition::NAMES {
                    let rect = place(work, scale, BoxPosition::parse(name).unwrap(), size);
                    let inside = rect.x >= work.x
                        && rect.y >= work.y
                        && rect.right() <= work.right()
                        && rect.bottom() <= work.bottom();
                    assert!(inside, "{name} at {scale}: {rect:?} outside {work:?}");
                }
            }
        }
        let work = Rect::new(0, 0, 1920, 1032);
        assert_eq!(place(work, 1.0, BoxPosition::Centre, (720.0, 560.0)), Rect::new(600, 236, 720, 560));
        assert_eq!(place(work, 1.0, BoxPosition::BottomLeft, (720.0, 560.0)), Rect::new(12, 460, 720, 560));
    }
}
