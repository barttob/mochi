//! Where Pop's window goes on a screen: centred across the work area, its top a little above the middle.

use mochi_core::geometry::Rect;

/// Where the window's top sits, as a share of the work area's height down from its top.
pub const TOP: f32 = 0.22;
/// Room kept between the window and the work area's sides, DIPs.
pub const MARGIN: f32 = 16.0;

/// The widest Pop gets on a work area at `scale`, DIPs: `width`, or less on a narrow screen.
pub fn width(work: Rect, scale: f32, width: f32) -> f32 {
    width.min(work.width as f32 / scale - 2.0 * MARGIN).max(1.0)
}

fn top(work: Rect) -> i32 {
    work.y + (work.height as f32 * TOP).round() as i32
}

/// DIPs below the anchor. Round the anchor in pixels just as placement does.
pub(crate) fn available_height(work: Rect, scale: f32) -> f32 {
    (work.bottom() - top(work)) as f32 / scale
}

/// The window's rectangle, pixels, for content `width` × `height` DIPs: centred across `work`, its top at `TOP`,
/// cut at the work area's bottom.
pub fn place(work: Rect, scale: f32, width: f32, height: f32) -> Rect {
    let w = ((width * scale).round() as i32).clamp(1, work.width.max(1));
    let top = top(work);
    let h = ((height * scale).ceil() as i32).clamp(1, (work.bottom() - top).max(1));
    Rect::new(work.x + (work.width - w) / 2, top, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centres_across_the_work_area_near_the_top() {
        let work = Rect::new(-1920, 0, 1920, 1032);
        let rect = place(work, 1.0, 640.0, 300.0);
        assert_eq!(rect, Rect::new(-1280, 227, 640, 300));
        let rect = place(Rect::new(0, 0, 2560, 1380), 1.5, 640.0, 100.0);
        assert_eq!((rect.x, rect.width, rect.height), (800, 960, 150));
    }

    #[test]
    fn fits_whole_selectable_rows_on_a_short_scaled_screen() {
        let work = Rect::new(0, -680, 1280, 680);
        let available = available_height(work, 2.0);
        let rows = crate::view::rows_that_fit(available, &mochi_glaze::Theme::default());
        assert!(crate::view::height(rows) <= available);
        assert!(crate::view::height(rows + 1) > available);
    }

    #[test]
    fn stays_inside_small_screens() {
        let work = Rect::new(0, 0, 800, 560);
        assert_eq!(width(work, 1.0, 640.0), 640.0);
        assert_eq!(width(work, 1.5, 640.0), 800.0 / 1.5 - 2.0 * MARGIN);
        let rect = place(work, 1.0, 640.0, 900.0);
        assert_eq!(rect.bottom(), work.bottom());
        assert!(rect.x >= 0 && rect.right() <= 800);
    }
}
