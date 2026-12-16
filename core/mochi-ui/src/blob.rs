//! Blob geometry: the size and corner radius of the Blob in each state, in physical pixels for one screen.

use mochi_core::geometry::Rect;
use mochi_glaze::BlobShape;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BlobState {
    #[default]
    Rest,
    Open,
}

impl BlobState {
    pub fn toggled(self) -> Self {
        match self {
            Self::Rest => Self::Open,
            Self::Open => Self::Rest,
        }
    }
}

/// Blob size and corner radius in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlobFrame {
    pub width: f32,
    pub height: f32,
    pub radius: f32,
}

/// The Blob's frame in `state` on a screen with the given scale (1.0 = 100%).
pub fn frame(state: BlobState, shape: &BlobShape, scale: f32) -> BlobFrame {
    let size = match state {
        BlobState::Rest => shape.rest,
        BlobState::Open => shape.open,
    };
    let width = (size.width * scale).round();
    let height = (size.height * scale).round();
    let half = height / 2.0;
    let radius = match state {
        BlobState::Rest => half,
        BlobState::Open => (shape.open_radius * scale).round().min(half),
    };
    BlobFrame { width, height, radius }
}

/// The window hosting the Blob: large enough for every state, centred at the top of `monitor`.
pub fn host_rect(monitor: Rect, shape: &BlobShape, scale: f32) -> Rect {
    let rest = frame(BlobState::Rest, shape, scale);
    let open = frame(BlobState::Open, shape, scale);
    let width = rest.width.max(open.width) as i32;
    let height = (rest.height.max(open.height) + (shape.top_gap * scale).round()) as i32;
    Rect::new(monitor.x + (monitor.width - width) / 2, monitor.y, width, height)
}

/// Point inside the host window where the Blob's top centre sits; the Blob grows down and outwards from it.
pub fn anchor(host: Rect, shape: &BlobShape, scale: f32) -> (f32, f32) {
    (host.width as f32 / 2.0, (shape.top_gap * scale).round())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mochi_glaze::Glaze;

    const SHAPE: BlobShape = Glaze::MOCHI.blob;

    #[test]
    fn rest_is_a_pill_at_every_scale() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let f = frame(BlobState::Rest, &SHAPE, scale);
            assert_eq!(f.radius, f.height / 2.0, "scale {scale}");
            assert_eq!(f.width, (SHAPE.rest.width * scale).round());
        }
    }

    #[test]
    fn open_radius_scales_but_never_exceeds_half_height() {
        assert_eq!(frame(BlobState::Open, &SHAPE, 1.5).radius, (SHAPE.open_radius * 1.5).round());
        let squat = BlobShape { open_radius: 500.0, ..SHAPE };
        let f = frame(BlobState::Open, &squat, 2.0);
        assert_eq!(f.radius, f.height / 2.0);
    }

    #[test]
    fn host_is_centred_on_a_screen_left_of_the_main_one() {
        let monitor = Rect::new(-1440, -634, 1440, 2560);
        let host = host_rect(monitor, &SHAPE, 2.0);
        assert_eq!(host.y, -634);
        assert_eq!(host.x - monitor.x, monitor.right() - host.right());
        assert_eq!(host.width, (SHAPE.open.width * 2.0) as i32);
        assert_eq!(host.height, ((SHAPE.open.height + SHAPE.top_gap) * 2.0) as i32);
    }

    #[test]
    fn every_state_fits_in_the_host() {
        let shape = BlobShape { rest: mochi_glaze::DipSize { width: 600.0, height: 30.0 }, ..SHAPE };
        let host = host_rect(Rect::new(0, 0, 3440, 1440), &shape, 1.5);
        let (cx, top) = anchor(host, &shape, 1.5);
        for state in [BlobState::Rest, BlobState::Open] {
            let f = frame(state, &shape, 1.5);
            assert!(cx - f.width / 2.0 >= 0.0 && cx + f.width / 2.0 <= host.width as f32, "{state:?}");
            assert!(top + f.height <= host.height as f32, "{state:?}");
        }
    }
}
