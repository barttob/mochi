//! Blob geometry: its window around a Bar's gap, where its shape is anchored, and the box each look takes. Pure and
//! tested.

use mochi_core::config::{BlobStyle, Edge};
use mochi_core::geometry::{Rect, Slot};
use mochi_ui::RectF;
use mochi_windows::composition::Shape;

use crate::logic::Mode;

/// Widest and tallest the Blob gets, DIPs: its window is this big, and empty where the shape is not.
pub const MAX_WIDTH: f32 = 560.0;
pub const MAX_HEIGHT: f32 = 560.0;
/// Corner radius of the Blob when it is taller than a pill, DIPs.
pub const OPEN_RADIUS: f32 = 22.0;
/// Height of the strip along the screen edge that reveals a hidden Blob, physical pixels.
const STRIP: i32 = 2;
/// Space around content in one-row looks, across and along, DIPs.
const ROW_PAD: (f32, f32) = (14.0, 8.0);
/// Space around the open Blob's content, DIPs.
const OPEN_PAD: f32 = 16.0;
/// Narrowest the open Blob gets, DIPs.
const OPEN_MIN_WIDTH: f32 = 360.0;

/// The box a look takes and where its content goes in it, DIPs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Boxed {
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    /// The content's top left in the box.
    pub offset: (f32, f32),
}

/// Space left for content in a box no bigger than `room`, DIPs.
pub fn content_room(mode: Mode, room: (f32, f32)) -> f32 {
    match mode {
        Mode::Open => room.0 - 2.0 * OPEN_PAD,
        _ => room.0 - 2.0 * ROW_PAD.0,
    }
}

/// The box for content `size` in `mode`: at rest and live as tall as `base` and at least `rest_width` wide, taller
/// for a peek that needs it, and a rounded panel when open. Never bigger than `room`.
pub fn boxed(mode: Mode, size: (f32, f32), base: f32, rest_width: f32, room: (f32, f32)) -> Boxed {
    let (cw, ch) = size;
    let (width, height, radius) = match mode {
        Mode::Rest | Mode::Live => (rest_width.max(cw + 2.0 * ROW_PAD.0), base, base / 2.0),
        Mode::Peek => {
            let height = base.max(ch + 2.0 * ROW_PAD.1);
            let radius = if height > base { OPEN_RADIUS.min(height / 2.0) } else { height / 2.0 };
            (rest_width.max(cw + 2.0 * ROW_PAD.0), height, radius)
        }
        Mode::Open => (OPEN_MIN_WIDTH.max(cw + 2.0 * OPEN_PAD), base.max(ch + 2.0 * OPEN_PAD), OPEN_RADIUS),
    };
    let (width, height) = (width.min(room.0), height.min(room.1));
    let top = if mode == Mode::Open { OPEN_PAD } else { ((height - ch) / 2.0).round() };
    Boxed { width, height, radius, offset: (((width - cw) / 2.0).round(), top) }
}

/// The part of a tall tab that fits between the open Blob's insets, in content DIPs.
#[derive(Default)]
pub(crate) struct Viewport {
    pub top: f32,
    pub height: f32,
    max: f32,
}

impl Viewport {
    pub fn fit(&mut self, boxed: Boxed, content: f32) {
        self.height = (boxed.height - 2.0 * OPEN_PAD).max(0.0);
        self.max = (content - self.height).max(0.0);
        self.top = self.top.min(self.max);
    }

    pub fn scroll(&mut self, by: f32) -> bool {
        let next = (self.top + by).clamp(0.0, self.max);
        let changed = self.top != next;
        self.top = next;
        changed
    }

    pub fn reveal(&mut self, rect: RectF) {
        self.top = self.top.max(rect.bottom() - self.height).min(rect.y).clamp(0.0, self.max);
    }

    pub fn thumb(&self, x: f32) -> Option<RectF> {
        if self.max == 0.0 {
            return None;
        }
        let height = (self.height * self.height / (self.height + self.max)).max(18.0).min(self.height);
        let y = OPEN_PAD + (self.height - height) * (self.top / self.max);
        Some(RectF::new(x, y, 3.0, height))
    }
}

/// Where the Blob's window and shape go for a gap, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// The window, on screen.
    pub window: Rect,
    /// Where the centre of the shape's anchored side sits in the window.
    pub anchor: (f32, f32),
    /// The shape grows up from the bottom edge instead of down from the top.
    pub from_bottom: bool,
    /// How far the shape reaches past the screen edge, hiding its corners there (notch and hidden styles).
    pub overlap: f32,
    /// Height at rest and while live.
    pub base: f32,
    /// Physical pixels per DIP.
    pub scale: f32,
}

/// Where the Blob goes for `slot`. A pill floats in the gap; a notch hangs from the screen edge down to the Bar's
/// inner side. A hidden Blob shows as a notch.
pub fn place(slot: &Slot, style: BlobStyle) -> Placement {
    let s = slot.scale;
    let from_bottom = slot.edge == Edge::Bottom;
    let (w, h) = ((MAX_WIDTH * s).round() as i32, (MAX_HEIGHT * s).round() as i32);
    let (w, h) = (w.min(slot.screen.width), h.min(slot.screen.height));
    let centre = slot.gap.x + slot.gap.width / 2;
    let x = (centre - w / 2).min(slot.screen.right() - w).max(slot.screen.x);
    let y = if from_bottom { slot.screen.bottom() - h } else { slot.screen.y };
    let window = Rect::new(x, y, w, h);
    let attached = style != BlobStyle::Pill;
    let overlap = if attached { (OPEN_RADIUS * s).round() } else { 0.0 };
    let (edge_y, base) = match (attached, from_bottom) {
        (true, false) => (slot.screen.y, slot.bar.bottom() - slot.screen.y),
        (true, true) => (slot.screen.bottom(), slot.screen.bottom() - slot.bar.y),
        (false, false) => (slot.gap.y, slot.gap.height),
        (false, true) => (slot.gap.bottom(), slot.gap.height),
    };
    let edge_y = (edge_y - y) as f32;
    let anchor_y = if from_bottom { edge_y + overlap } else { edge_y - overlap };
    Placement { window, anchor: ((centre - x) as f32, anchor_y), from_bottom, overlap, base: base as f32, scale: s }
}

impl Placement {
    /// Where a box `width` pixels wide is centred: on the gap, or as close to it as the window allows.
    fn centre(&self, width: f32) -> f32 {
        let half = width / 2.0;
        self.anchor.0.min(self.window.width as f32 - half).max(half)
    }

    /// The shape for a visible box `width` by `height` pixels with corners of `radius`.
    pub fn shape(&self, width: f32, height: f32, radius: f32) -> Shape {
        Shape { centre: self.centre(width), width, height: height + self.overlap, radius }
    }

    /// The visible box `width` by `height` pixels, in window pixels.
    pub fn visible(&self, width: f32, height: f32) -> Rect {
        let x = self.centre(width) - width / 2.0;
        let y = if self.from_bottom { self.anchor.1 - self.overlap - height } else { self.anchor.1 + self.overlap };
        Rect::new(x.round() as i32, y.round() as i32, width.round() as i32, height.round() as i32)
    }

    /// The strip along the screen edge, `width` pixels wide, that reveals a hidden Blob. Window pixels.
    pub fn strip(&self, width: f32) -> Rect {
        let x = (self.anchor.0 - width / 2.0).round() as i32;
        let y = if self.from_bottom { self.window.height - STRIP } else { 0 };
        Rect::new(x, y, width.round() as i32, STRIP)
    }

    /// The largest box that fits in the window, DIPs.
    pub fn room(&self) -> (f32, f32) {
        let s = self.scale;
        let width = self.window.width as f32;
        let height = if self.from_bottom {
            self.anchor.1 - self.overlap
        } else {
            self.window.height as f32 - self.anchor.1 - self.overlap
        };
        ((width / s).floor(), (height / s).floor())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect::new(0, 0, 3440, 1440);

    /// A 36-DIP Bar along `edge` with its gap 160 DIPs wide at `centre`, at `scale`.
    fn slot(edge: Edge, centre: i32, scale: f32) -> Slot {
        let t = (36.0 * scale) as i32;
        let (gw, gh, inset) = ((160.0 * scale) as i32, (28.0 * scale) as i32, (4.0 * scale) as i32);
        let bar = match edge {
            Edge::Bottom => Rect::new(0, SCREEN.bottom() - t, SCREEN.width, t),
            _ => Rect::new(0, 0, SCREEN.width, t),
        };
        let gap = Rect::new(centre - gw / 2, bar.y + inset, gw, gh);
        Slot { screen: SCREEN, bar, gap, edge, scale }
    }

    #[test]
    fn a_pill_sits_in_the_gap() {
        for scale in [1.0, 1.5, 2.0] {
            let slot = slot(Edge::Top, 1720, scale);
            let p = place(&slot, BlobStyle::Pill);
            let rest = p.visible(160.0 * scale, p.base);
            let on_screen = Rect::new(rest.x + p.window.x, rest.y + p.window.y, rest.width, rest.height);
            assert_eq!(on_screen, slot.gap, "scale {scale}");
            assert_eq!(p.overlap, 0.0);
        }
    }

    #[test]
    fn a_notch_hangs_from_the_edge_with_its_top_corners_off_screen() {
        let slot = slot(Edge::Top, 1720, 1.5);
        let p = place(&slot, BlobStyle::Notch);
        assert_eq!(p.base, 54.0, "down to the Bar's inner side");
        let rest = p.visible(240.0, p.base);
        assert_eq!((rest.y, rest.height), (0, 54));
        let shape = p.shape(240.0, p.base, OPEN_RADIUS * 1.5);
        assert!(p.anchor.1 + p.overlap == 0.0 && shape.radius <= p.overlap, "corners above the screen");
    }

    #[test]
    fn a_bottom_blob_grows_up() {
        let slot = slot(Edge::Bottom, 1720, 1.0);
        let p = place(&slot, BlobStyle::Notch);
        assert!(p.from_bottom);
        assert_eq!(p.window.bottom(), SCREEN.bottom());
        let open = p.visible(400.0, 300.0);
        assert_eq!(open.bottom(), p.window.height, "touches the bottom edge");
        assert_eq!(p.strip(160.0).bottom(), p.window.height);
        let pill = place(&slot, BlobStyle::Pill);
        assert_eq!(pill.visible(160.0, pill.base).bottom() + pill.window.y, slot.gap.bottom());
    }

    #[test]
    fn the_window_stays_on_screen_and_follows_a_gap_near_the_end() {
        let slot = slot(Edge::Top, 100, 1.0);
        let p = place(&slot, BlobStyle::Pill);
        assert_eq!(p.window.x, 0);
        assert_eq!(p.visible(160.0, p.base).x + p.window.x, slot.gap.x, "at rest it sits in the gap");
        let open = p.visible(480.0, 300.0);
        assert_eq!(open.x, 0, "open, it slides along to stay on screen");
        assert_eq!(p.shape(480.0, 300.0, 22.0).centre, 240.0);
        let slot = self::slot(Edge::Top, 3400, 2.0);
        assert_eq!(place(&slot, BlobStyle::Pill).window.right(), SCREEN.right());
    }

    #[test]
    fn boxes_for_each_state() {
        let room = (560.0, 520.0);
        let rest = boxed(Mode::Rest, (44.0, 4.0), 28.0, 160.0, room);
        assert_eq!((rest.width, rest.height, rest.radius, rest.offset), (160.0, 28.0, 14.0, (58.0, 12.0)));
        let live = boxed(Mode::Live, (390.0, 20.0), 28.0, 160.0, room);
        assert_eq!((live.width, live.height), (418.0, 28.0), "two activities widen it, never taller");
        let peek = boxed(Mode::Peek, (200.0, 40.0), 28.0, 160.0, room);
        assert_eq!((peek.height, peek.radius), (56.0, OPEN_RADIUS), "a tall peek rounds like a panel");
        let open = boxed(Mode::Open, (100.0, 300.0), 28.0, 160.0, room);
        assert_eq!((open.width, open.height, open.offset), (OPEN_MIN_WIDTH, 332.0, (130.0, OPEN_PAD)));
        let huge = boxed(Mode::Open, (900.0, 900.0), 28.0, 160.0, room);
        assert_eq!((huge.width, huge.height), room);
        assert_eq!(content_room(Mode::Open, room), 528.0);
    }

    #[test]
    fn a_tall_tab_stays_reachable_on_a_short_scaled_screen() {
        let mut slot = slot(Edge::Top, 900, 2.0);
        slot.screen.height = 768;
        let placement = place(&slot, BlobStyle::Pill);
        assert_eq!(placement.window.bottom(), slot.screen.bottom());
        let panel = boxed(Mode::Open, (400.0, 900.0), 28.0, 160.0, placement.room());
        let mut viewport = Viewport::default();
        viewport.fit(panel, 900.0);
        assert!(viewport.scroll(120.0));
        viewport.reveal(RectF::new(0.0, 870.0, 80.0, 30.0));
        assert_eq!(viewport.top + viewport.height, 900.0);
        assert!(!viewport.scroll(100.0));
        assert_eq!(viewport.thumb(0.0).unwrap().bottom(), panel.height - OPEN_PAD);
        viewport.reveal(RectF::new(0.0, 0.0, 80.0, 30.0));
        assert_eq!(viewport.top, 0.0);
        viewport.scroll(200.0);
        viewport.fit(panel, 100.0);
        assert_eq!(viewport.top, 0.0);
        assert!(viewport.thumb(0.0).is_none());
    }

    #[test]
    fn the_largest_box_fits_the_window() {
        for (edge, style) in [(Edge::Top, BlobStyle::Pill), (Edge::Bottom, BlobStyle::Notch)] {
            let p = place(&slot(edge, 1720, 1.5), style);
            let (w, h) = p.room();
            let r = p.visible(w * 1.5, h * 1.5);
            assert!(r.x >= 0 && r.y >= 0 && r.right() <= p.window.width && r.bottom() <= p.window.height, "{r:?}");
        }
    }
}
