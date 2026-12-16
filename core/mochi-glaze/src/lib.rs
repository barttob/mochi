//! Glaze: the named colour, shape and motion values every Mochi element reads, so one change restyles the shell.

/// A colour with straight (not premultiplied) alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

/// A size in device-independent pixels (1/96 inch); multiply by the screen scale for physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DipSize {
    pub width: f32,
    pub height: f32,
}

/// A spring Windows runs on its own: `period_ms` is one oscillation, `damping_ratio` 1.0 means no overshoot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub damping_ratio: f32,
    pub period_ms: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    pub open: Spring,
    pub close: Spring,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlobShape {
    /// Size while nothing is happening; drawn as a pill.
    pub rest: DipSize,
    /// Size when opened by click or shortcut.
    pub open: DipSize,
    /// Corner radius of the open Blob, in DIPs.
    pub open_radius: f32,
    /// Gap between the screen's top edge and the Blob, in DIPs.
    pub top_gap: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glaze {
    /// Laid over the blurred backdrop so the Blob reads on any wallpaper.
    pub tint: Rgba,
    pub blob: BlobShape,
    pub motion: Motion,
}

impl Glaze {
    /// The default look.
    pub const MOCHI: Self = Self {
        tint: Rgba { r: 18, g: 18, b: 22, a: 150 },
        blob: BlobShape {
            rest: DipSize { width: 200.0, height: 36.0 },
            open: DipSize { width: 440.0, height: 180.0 },
            open_radius: 28.0,
            top_gap: 8.0,
        },
        motion: Motion {
            open: Spring { damping_ratio: 0.62, period_ms: 55.0 },
            close: Spring { damping_ratio: 0.9, period_ms: 45.0 },
        },
    };
}
