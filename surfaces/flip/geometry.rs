//! Where Flip's window goes on a screen: centred on the work area, never larger than most of it.

use mochi_core::geometry::Rect;

/// The share of the work area's width and height Flip may take.
const SHARE: (f32, f32) = (0.9, 0.8);

/// The most DIPs Flip may take on a work area at `scale`.
pub fn room(work: Rect, scale: f32) -> (f32, f32) {
    (work.width as f32 * SHARE.0 / scale, work.height as f32 * SHARE.1 / scale)
}

/// The window's rectangle, pixels, for content `width` × `height` DIPs, centred on `work` and kept inside it.
pub fn place(work: Rect, scale: f32, width: f32, height: f32) -> Rect {
    let w = ((width * scale).round() as i32).clamp(1, work.width.max(1));
    let h = ((height * scale).round() as i32).clamp(1, work.height.max(1));
    Rect::new(work.x + (work.width - w) / 2, work.y + (work.height - h) / 2, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centres_on_the_work_area_of_any_screen() {
        let work = Rect::new(-1920, 0, 1920, 1032);
        assert_eq!(place(work, 1.0, 600.0, 400.0), Rect::new(-1260, 316, 600, 400));
        let work = Rect::new(2560, -200, 2560, 1380);
        let rect = place(work, 1.5, 400.0, 200.0);
        assert_eq!((rect.width, rect.height), (600, 300));
        assert_eq!(rect.x - work.x, work.right() - rect.right());
        assert_eq!(room(work, 2.0), (2560.0 * 0.9 / 2.0, 1380.0 * 0.8 / 2.0));
    }

    #[test]
    fn stays_inside_small_screens() {
        let work = Rect::new(0, 0, 800, 560);
        let rect = place(work, 2.0, 900.0, 900.0);
        assert_eq!(rect, work);
    }
}
