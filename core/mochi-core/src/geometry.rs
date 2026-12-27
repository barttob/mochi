//! Integer pixel rectangles used to place windows and previews.

/// A rectangle in physical pixels; `x` and `y` may be negative on screens left of or above the main one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self { x, y, width, height }
    }

    pub const fn right(&self) -> i32 {
        self.x + self.width
    }

    pub const fn bottom(&self) -> i32 {
        self.y + self.height
    }

    pub const fn contains(&self, other: &Self) -> bool {
        self.x <= other.x && self.y <= other.y && self.right() >= other.right() && self.bottom() >= other.bottom()
    }

    /// The smallest rectangle around both.
    pub fn union(&self, other: &Self) -> Self {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        Self::new(x, y, self.right().max(other.right()) - x, self.bottom().max(other.bottom()) - y)
    }

    /// `by` more on every side.
    pub const fn grown(&self, by: i32) -> Self {
        Self::new(self.x - by, self.y - by, self.width + 2 * by, self.height + 2 * by)
    }

    /// Whether the two share any area; touching edges do not.
    pub const fn overlaps(&self, other: &Self) -> bool {
        self.x < other.right() && other.x < self.right() && self.y < other.bottom() && other.y < self.bottom()
    }
}

/// The Blob's horizontal anchor, in a Bar or at a screen edge. Physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    /// Bounds for the Blob, excluding reserved top and bottom strips when detached.
    pub screen: Rect,
    /// The Bar's window, or an equivalent horizontal strip when the Bar is vertical.
    pub bar: Rect,
    /// The gap itself, as tall as a pill.
    pub gap: Rect,
    /// `Top` or `Bottom`: the Blob grows away from this edge.
    pub edge: crate::config::Edge,
    /// Physical pixels per DIP on that screen.
    pub scale: f32,
}

#[cfg(test)]
mod tests {
    use super::Rect;

    #[test]
    fn a_strip_overlaps_only_a_work_area_that_covers_it() {
        let strip = Rect::new(0, 0, 3440, 36);
        assert!(strip.overlaps(&Rect::new(0, 0, 3440, 1440)), "nothing is kept free");
        assert!(!strip.overlaps(&Rect::new(0, 36, 3440, 1404)), "they only touch");
        assert!(!strip.overlaps(&Rect::new(-1440, -634, 1440, 2560)), "another screen");
    }
}
