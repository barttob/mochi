//! Glaze: the named colour, shape, surface, text and motion values every Mochi element reads, so one change
//! restyles the shell.

mod palette;

pub use palette::{Palette, Scheme, dominant};

/// A colour with straight (not premultiplied) alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    /// Relative luminance (WCAG), 0 for black to 1 for white; alpha is ignored.
    pub fn luminance(self) -> f32 {
        let channel = |c: u8| {
            let c = f32::from(c) / 255.0;
            if c <= 0.039_28 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * channel(self.r) + 0.7152 * channel(self.g) + 0.0722 * channel(self.b)
    }

    /// WCAG contrast ratio between two opaque colours, from 1 to 21.
    pub fn contrast(self, other: Self) -> f32 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Mixes towards `other` by `amount` (0 keeps self, 1 gives other); alpha is kept.
    pub fn mix(self, other: Self, amount: f32) -> Self {
        let m = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount).round() as u8;
        Self { r: m(self.r, other.r), g: m(self.g, other.g), b: m(self.b, other.b), a: self.a }
    }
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

/// The phase 0 Blob's look.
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

/// What pills and popovers are made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Material {
    /// The blurred desktop behind, tinted with the palette's surface colour.
    #[default]
    Glass,
    /// The palette's surface colour, opaque.
    Solid,
    /// Nothing: content sits straight on the rail or desktop.
    Transparent,
}

/// Named text sizes; each is a multiple of `Theme::font_size`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextSize {
    Caption,
    #[default]
    Body,
    Subtitle,
    Title,
}

/// Everything an element needs to know about the current look.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub palette: Palette,
    pub material: Material,
    /// Corner radius of pills and popovers, DIPs.
    pub radius: f32,
    /// Space between pills and between elements, DIPs.
    pub gap: f32,
    pub font: String,
    /// Font for icons: Segoe Fluent Icons on Windows 11.
    pub icon_font: String,
    /// Body text size, DIPs.
    pub font_size: f32,
    /// False when animations are off, in mochi.toml or in Windows.
    pub motion: bool,
    pub springs: Motion,
}

impl Theme {
    pub fn text_size(&self, size: TextSize) -> f32 {
        let factor = match size {
            TextSize::Caption => 0.85,
            TextSize::Body => 1.0,
            TextSize::Subtitle => 1.15,
            TextSize::Title => 1.55,
        };
        (self.font_size * factor).round()
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            palette: Palette::new(Scheme::Dark, Rgba::rgb(0x4c, 0xc2, 0xff)),
            material: Material::Glass,
            radius: 10.0,
            gap: 6.0,
            font: "Segoe UI Variable Text".into(),
            icon_font: "Segoe Fluent Icons".into(),
            font_size: 13.0,
            motion: true,
            springs: Glaze::MOCHI.motion,
        }
    }
}
