//! Blob geometry: its window around a Bar's gap, where its shape is anchored, and the box each look takes. Pure and
//! tested.

use mochi_core::config::{BlobStyle, Edge};
use mochi_core::geometry::{Rect, Slot};
use mochi_ui::RectF;
use mochi_windows::composition::Shape;

use crate::logic::Mode;

/// Widest and tallest the Blob gets, DIPs: its window is this big and a margin more, and empty where the shape is not.
pub const MAX_WIDTH: f32 = 560.0;
pub const MAX_HEIGHT: f32 = 680.0;
/// Corner radius of the Blob when it is taller than a pill, DIPs.
pub const OPEN_RADIUS: f32 = 24.0;
/// Corner radius of a notch no taller than the Bar, DIPs.
const NOTCH_RADIUS: f32 = 10.0;
/// Size of the concave corners that join a notch to the screen edge, DIPs.
const EAR: f32 = 10.0;
/// Room in the window around the largest shape, for its ears and shadow, DIPs.
pub const MARGIN: f32 = 24.0;
/// How much wider the pointer makes a closed Blob, DIPs.
const SWELL: f32 = 16.0;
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
/// for a peek that needs it, and a rounded panel when open. As low as `base` a pill has round ends, and a `notch`
/// small corners. Never bigger than `room`.
pub fn boxed(mode: Mode, size: (f32, f32), base: f32, rest_width: f32, room: (f32, f32), notch: bool) -> Boxed {
    let (cw, ch) = size;
    let low = if notch { NOTCH_RADIUS.min(base / 2.0) } else { base / 2.0 };
    let (width, height, radius) = match mode {
        Mode::Rest | Mode::Live => (rest_width.max(cw + 2.0 * ROW_PAD.0), base, low),
        Mode::Peek => {
            let height = base.max(ch + 2.0 * ROW_PAD.1);
            let radius = if height > base { OPEN_RADIUS.min(height / 2.0) } else { low };
            (rest_width.max(cw + 2.0 * ROW_PAD.0), height, radius)
        }
        Mode::Open => (OPEN_MIN_WIDTH.max(cw + 2.0 * OPEN_PAD), base.max(ch + 2.0 * OPEN_PAD), OPEN_RADIUS),
    };
    let (width, height) = (width.min(room.0), height.min(room.1));
    let top = if mode == Mode::Open { OPEN_PAD } else { ((height - ch) / 2.0).round() };
    Boxed { width, height, radius, offset: (((width - cw) / 2.0).round(), top) }
}

impl Boxed {
    /// The box while the pointer is on a closed Blob: a little wider, its content still in the middle.
    pub fn swollen(self, room: (f32, f32)) -> Self {
        let by = SWELL.min(room.0 - self.width).max(0.0);
        Self { width: self.width + by, offset: (self.offset.0 + (by / 2.0).round(), self.offset.1), ..self }
    }
}

/// How wide the open Blob's content is laid out at least, DIPs.
pub fn open_width(content: f32) -> f32 {
    content.max(OPEN_MIN_WIDTH - 2.0 * OPEN_PAD)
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
    /// The Bar's top and bottom in the window.
    pub bar: (i32, i32),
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
    let (w, h) = (((MAX_WIDTH + 2.0 * MARGIN) * s).round() as i32, ((MAX_HEIGHT + MARGIN) * s).round() as i32);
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
    let anchor = ((centre - x) as f32, anchor_y);
    let bar = (slot.bar.y - y, slot.bar.bottom() - y);
    Placement { window, anchor, from_bottom, overlap, bar, base: base as f32, scale: s }
}

impl Placement {
    /// Whether the Blob hangs from the screen edge.
    pub fn is_notch(&self) -> bool {
        self.overlap > 0.0
    }

    /// The size of the ears that join a notch to the screen edge, pixels; 0 for a pill.
    pub fn ear(&self) -> f32 {
        if self.is_notch() { (EAR * self.scale).round() } else { 0.0 }
    }

    /// Where the ears beside a visible `boxed` are, window pixels.
    pub fn ears(&self, boxed: Rect) -> Option<[Rect; 2]> {
        let size = self.ear() as i32;
        let y = if self.from_bottom { boxed.bottom() - size } else { boxed.y };
        (size > 0 && boxed.height > 0)
            .then(|| [boxed.x - size, boxed.right()].map(|x| Rect::new(x, y, size, size.min(boxed.height))))
    }

    /// Where a closed Blob with the visible `boxed` takes the pointer, window pixels: from one side of the Bar to the
    /// other, so that a pill is also hit at the very edge of the screen, and on its ears. Nowhere while hidden.
    pub fn closed_reach(&self, boxed: Rect) -> Vec<Rect> {
        if boxed.height == 0 {
            return Vec::new();
        }
        let bar = Rect::new(boxed.x, self.bar.0, boxed.width, self.bar.1 - self.bar.0);
        std::iter::once(boxed.union(&bar)).chain(self.ears(boxed).into_iter().flatten()).collect()
    }

    /// `boxed` and the margin its shadow falls in, kept in the window.
    pub fn with_shadow(&self, boxed: Rect) -> Rect {
        let margin = (MARGIN * self.scale).round() as i32;
        let (x, y) = ((boxed.x - margin).max(0), (boxed.y - margin).max(0));
        let right = (boxed.right() + margin).min(self.window.width);
        Rect::new(x, y, right - x, (boxed.bottom() + margin).min(self.window.height) - y)
    }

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
        let width = self.window.width as f32 - 2.0 * self.ear();
        let height = if self.from_bottom {
            self.anchor.1 - self.overlap
        } else {
            self.window.height as f32 - self.anchor.1 - self.overlap
        };
        ((width / s).floor().min(MAX_WIDTH), (height / s - MARGIN).floor().min(MAX_HEIGHT))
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
        let rest = boxed(Mode::Rest, (44.0, 4.0), 28.0, 160.0, room, false);
        assert_eq!((rest.width, rest.height, rest.radius, rest.offset), (160.0, 28.0, 14.0, (58.0, 12.0)));
        let live = boxed(Mode::Live, (390.0, 20.0), 28.0, 160.0, room, false);
        assert_eq!((live.width, live.height), (418.0, 28.0), "two activities widen it, never taller");
        let peek = boxed(Mode::Peek, (200.0, 40.0), 28.0, 160.0, room, false);
        assert_eq!((peek.height, peek.radius), (56.0, OPEN_RADIUS), "a tall peek rounds like a panel");
        let open = boxed(Mode::Open, (100.0, 300.0), 28.0, 160.0, room, false);
        assert_eq!((open.width, open.height, open.offset), (OPEN_MIN_WIDTH, 332.0, (130.0, OPEN_PAD)));
        let huge = boxed(Mode::Open, (900.0, 900.0), 28.0, 160.0, room, false);
        assert_eq!((huge.width, huge.height), room);
        assert_eq!(content_room(Mode::Open, room), 528.0);
        let notch = boxed(Mode::Rest, (44.0, 4.0), 36.0, 160.0, room, true);
        assert_eq!((notch.height, notch.radius), (36.0, NOTCH_RADIUS), "a notch is not a pill cut in half");
    }

    #[test]
    fn a_pointed_at_blob_widens_around_its_content() {
        let room = (560.0, 520.0);
        let rest = boxed(Mode::Rest, (44.0, 4.0), 28.0, 160.0, room, false);
        let wide = rest.swollen(room);
        assert_eq!((wide.width, wide.height, wide.offset), (176.0, 28.0, (66.0, 12.0)));
        let full = boxed(Mode::Live, (560.0, 20.0), 28.0, 160.0, room, false);
        assert_eq!(full.swollen(room), full, "never past its room");
    }

    #[test]
    fn a_notch_has_ears_beside_it_and_a_pill_has_none() {
        for (edge, y) in [(Edge::Top, 0), (Edge::Bottom, -15)] {
            let p = place(&slot(edge, 1720, 1.5), BlobStyle::Notch);
            let rest = p.visible(240.0, p.base);
            let y = if edge == Edge::Top { y } else { p.window.height + y };
            let [left, right] = p.ears(rest).unwrap();
            assert_eq!((left, right), (Rect::new(rest.x - 15, y, 15, 15), Rect::new(rest.right(), y, 15, 15)));
            assert!(p.ears(p.visible(240.0, 0.0)).is_none(), "a hidden notch has none");
            // The widest one still fits with its ears.
            let (w, h) = p.room();
            let [left, right] = p.ears(p.visible(w * 1.5, h * 1.5)).unwrap();
            assert!(left.x >= 0 && right.right() <= p.window.width);
        }
        let pill = place(&slot(Edge::Top, 1720, 1.5), BlobStyle::Pill);
        assert!(pill.ears(pill.visible(240.0, pill.base)).is_none());
    }

    #[test]
    fn a_closed_blob_takes_the_pointer_across_the_whole_bar() {
        for (edge, scale) in [(Edge::Top, 1.0), (Edge::Top, 1.5), (Edge::Bottom, 1.0), (Edge::Bottom, 2.0)] {
            let slot = slot(edge, 1720, scale);
            let pill = place(&slot, BlobStyle::Pill);
            let rest = pill.visible(400.0, pill.base);
            let bar = Rect::new(rest.x, slot.bar.y - pill.window.y, 400, slot.bar.height);
            assert_eq!(pill.closed_reach(rest), [bar], "{edge:?} at {scale}");
            assert!(pill.closed_reach(pill.visible(400.0, 0.0)).is_empty(), "a hidden one takes nothing");
            // A tall peek reaches further than the Bar on the inner side only.
            let peek = pill.visible(400.0, 80.0 * scale);
            assert_eq!(pill.closed_reach(peek), [peek.union(&bar)]);

            let notch = place(&slot, BlobStyle::Notch);
            let rest = notch.visible(400.0, notch.base);
            let [left, right] = notch.ears(rest).unwrap();
            assert_eq!(notch.closed_reach(rest), [rest, left, right], "a notch fills the Bar already");
        }
    }

    #[test]
    fn a_tall_tab_stays_reachable_on_a_short_scaled_screen() {
        let mut slot = slot(Edge::Top, 900, 2.0);
        slot.screen.height = 768;
        let placement = place(&slot, BlobStyle::Pill);
        assert_eq!(placement.window.bottom(), slot.screen.bottom());
        let panel = boxed(Mode::Open, (400.0, 900.0), 28.0, 160.0, placement.room(), false);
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
