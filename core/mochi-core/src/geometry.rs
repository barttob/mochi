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
