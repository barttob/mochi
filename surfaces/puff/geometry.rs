//! Where the bubble goes on the main screen: a corner or edge of its work area, or the end of the main Bar.

use mochi_core::config::{Edge, PuffPosition};
use mochi_core::geometry::Rect;

/// Space between the bubble and the edges of the work area, DIPs.
pub const MARGIN: f32 = 12.0;

/// The main Bar, as far as the bubble's place goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MainBar {
    pub edge: Edge,
    /// How far the Bar reaches into the work area from its edge, DIPs: its thickness and margin when it does not
    /// keep its space for itself, else 0.
    pub covers: f32,
}

/// Where the bubble sits along one axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Start,
    Centre,
    End,
}

/// The bubble's horizontal and vertical side. `bar` and `blob` use the end of the main Bar's edge (top-right
/// without a Bar).
pub fn sides(position: PuffPosition, bar: Option<&MainBar>) -> (Side, Side) {
    use Side::{Centre, End, Start};
    match position {
        PuffPosition::Blob | PuffPosition::Bar => match bar.map_or(Edge::Top, |bar| bar.edge) {
            Edge::Top => (End, Start),
            Edge::Bottom | Edge::Right => (End, End),
            Edge::Left => (Start, End),
        },
        PuffPosition::TopLeft => (Start, Start),
        PuffPosition::Top => (Centre, Start),
        PuffPosition::TopRight => (End, Start),
        PuffPosition::BottomLeft => (Start, End),
        PuffPosition::Bottom => (Centre, End),
        PuffPosition::BottomRight => (End, End),
    }
}

/// The bubble's rectangle for a `size` in pixels, inside `work` (pixels) at `scale`, `MARGIN` off its edges and
/// clear of a Bar that does not keep its space.
pub fn place(position: PuffPosition, bar: Option<&MainBar>, work: Rect, scale: f32, size: (i32, i32)) -> Rect {
    let mut area = work;
    if let Some(bar) = bar {
        let covers = ((bar.covers * scale).round() as i32).clamp(0, work.width.min(work.height));
        match bar.edge {
            Edge::Top => {
                area.y += covers;
                area.height -= covers;
            }
            Edge::Bottom => area.height -= covers,
            Edge::Left => {
                area.x += covers;
                area.width -= covers;
            }
            Edge::Right => area.width -= covers,
        }
    }
    let margin = (MARGIN * scale).round() as i32;
    let along = |side: Side, start: i32, length: i32, size: i32| match side {
        Side::Start => start + margin,
        Side::Centre => start + (length - size) / 2,
        Side::End => start + length - margin - size,
    };
    let (h, v) = sides(position, bar);
    Rect::new(along(h, area.x, area.width, size.0), along(v, area.y, area.height, size.1), size.0, size.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const POSITIONS: [PuffPosition; 8] = [
        PuffPosition::Blob,
        PuffPosition::Bar,
        PuffPosition::TopLeft,
        PuffPosition::Top,
        PuffPosition::TopRight,
        PuffPosition::BottomLeft,
        PuffPosition::Bottom,
        PuffPosition::BottomRight,
    ];
    const EDGES: [Edge; 4] = [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right];

    /// A 1920×1080 screen whose work area leaves 48 pixels at the bottom, at `scale`.
    fn work(scale: f32) -> Rect {
        let s = |v: f32| (v * scale).round() as i32;
        Rect::new(s(100.0), 0, s(1920.0), s(1032.0))
    }

    fn size(scale: f32) -> (i32, i32) {
        ((300.0 * scale).ceil() as i32, (46.0 * scale).ceil() as i32)
    }

    #[test]
    fn stays_inside_the_work_area_off_its_edges() {
        for scale in [1.0, 1.5] {
            let (work, size, margin) = (work(scale), size(scale), (MARGIN * scale).round() as i32);
            for position in POSITIONS {
                for edge in EDGES {
                    let bar = MainBar { edge, covers: 0.0 };
                    let r = place(position, Some(&bar), work, scale, size);
                    let at = format!("{position:?} {edge:?} {scale}");
                    assert_eq!((r.width, r.height), size, "{at}");
                    assert!(r.x >= work.x + margin && r.right() <= work.right() - margin, "{at}");
                    assert!(r.y >= work.y + margin && r.bottom() <= work.bottom() - margin, "{at}");
                    let (h, v) = sides(position, Some(&bar));
                    match h {
                        Side::Start => assert_eq!(r.x, work.x + margin, "{at}"),
                        Side::End => assert_eq!(r.right(), work.right() - margin, "{at}"),
                        Side::Centre => assert!((r.x - work.x - (work.right() - r.right())).abs() <= 1, "{at}"),
                    }
                    match v {
                        Side::Start => assert_eq!(r.y, work.y + margin, "{at}"),
                        Side::End => assert_eq!(r.bottom(), work.bottom() - margin, "{at}"),
                        Side::Centre => unreachable!("nothing is centred vertically"),
                    }
                }
            }
        }
    }

    #[test]
    fn the_bar_position_takes_the_end_of_the_bars_edge() {
        use Side::{End, Start};
        let bar = |edge| Some(MainBar { edge, covers: 0.0 });
        for position in [PuffPosition::Bar, PuffPosition::Blob] {
            assert_eq!(sides(position, bar(Edge::Top).as_ref()), (End, Start));
            assert_eq!(sides(position, bar(Edge::Bottom).as_ref()), (End, End));
            assert_eq!(sides(position, bar(Edge::Left).as_ref()), (Start, End));
            assert_eq!(sides(position, bar(Edge::Right).as_ref()), (End, End));
            assert_eq!(sides(position, None), (End, Start));
        }
        // Places on the screen ignore the Bar's edge.
        assert_eq!(sides(PuffPosition::Bottom, bar(Edge::Top).as_ref()), (Side::Centre, End));
    }

    #[test]
    fn keeps_clear_of_a_bar_that_does_not_keep_its_space() {
        for scale in [1.0, 1.5] {
            let (work, size) = (work(scale), size(scale));
            let gap = ((36.0 + MARGIN) * scale).round() as i32;
            let top = MainBar { edge: Edge::Top, covers: 36.0 };
            assert_eq!(place(PuffPosition::Bar, Some(&top), work, scale, size).y, work.y + gap);
            assert_eq!(place(PuffPosition::TopLeft, Some(&top), work, scale, size).y, work.y + gap);
            let left = MainBar { edge: Edge::Left, covers: 36.0 };
            assert_eq!(place(PuffPosition::Bar, Some(&left), work, scale, size).x, work.x + gap);
            let bottom = MainBar { edge: Edge::Bottom, covers: 36.0 };
            assert_eq!(place(PuffPosition::Bottom, Some(&bottom), work, scale, size).bottom(), work.bottom() - gap);
            let right = MainBar { edge: Edge::Right, covers: 36.0 };
            assert_eq!(place(PuffPosition::Bar, Some(&right), work, scale, size).right(), work.right() - gap);
        }
    }
}
