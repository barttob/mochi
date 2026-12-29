//! Glaze: the named colour, shape, surface, text and motion values every Mochi element reads, so one change
//! restyles the shell.

mod palette;
pub mod templates;

pub use palette::{Palette, Scheme, dominant, dominants};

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

/// A spring Windows runs on its own. `period_ms` is what Windows calls its period, which is not an oscillation but the
/// inverse of the angular frequency: 56 ms gets there after about 200 ms. `damping_ratio` 1.0 means no overshoot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub damping_ratio: f32,
    pub period_ms: f32,
}

impl Spring {
    /// For what slides a few DIPs into its place as it fades in: Pop, Box, peeks and Puff's bubble.
    pub const SLIDE: Self = Self { damping_ratio: 0.62, period_ms: 55.0 };
}

/// The springs a shape grows and shrinks with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    /// Bouncy: growing feels alive.
    pub open: Spring,
    /// Calm: shrinking settles without wobble.
    pub close: Spring,
}

impl Motion {
    /// The Blob's and the popovers': growing goes about 3% too far and comes back, shrinking is quicker and never does.
    pub const BLOB: Self = Self {
        open: Spring { damping_ratio: 0.75, period_ms: 56.0 },
        close: Spring { damping_ratio: 1.0, period_ms: 36.0 },
    };

    /// The spring from one size, width and height, to another.
    pub fn between(self, from: (f32, f32), to: (f32, f32)) -> Spring {
        if to.0 * to.1 >= from.0 * from.1 { self.open } else { self.close }
    }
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
    /// The one thing a panel is about, such as the time on the home tab.
    Display,
    /// An emoji that is a panel's picture, such as the sky.
    Emblem,
}

/// Everything an element needs to know about the current look.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub palette: Palette,
    /// Two colours of light on every panel, from its top left and its bottom right; None leaves panels plain.
    pub wash: Option<[Rgba; 2]>,
    pub material: Material,
    /// Standard deviation of the additional glass blur in DIPs.
    pub blur: f32,
    /// Surface tint over the glass backdrop, in percent.
    pub tint_opacity: f32,
    /// Decorative borders only; keyboard focus always stays visible.
    pub border_width: f32,
    /// Corner radius of pills and popovers, DIPs.
    pub radius: f32,
    /// Space between a Bar's pills, DIPs; 0 joins them.
    pub gap: f32,
    pub font: String,
    pub heading_font: String,
    /// Font for icons: Segoe Fluent Icons on Windows 11.
    pub icon_font: String,
    /// Body text size, DIPs.
    pub font_size: f32,
    /// False when animations are off, in mochi.toml or in Windows.
    pub motion: bool,
    /// The PC has a touch screen, where nothing hovers: buttons that wait for the pointer always show.
    pub touch: bool,
}

impl Theme {
    /// Resolve a surface independently from the global theme, including explicit zero values.
    pub fn with_effects(&self, effects: &mochi_core::config::EffectOverrides) -> Self {
        let mut theme = self.clone();
        if let Some(blur) = &effects.blur {
            theme.blur = *blur.get_ref();
        }
        if let Some(tint) = &effects.tint_opacity {
            theme.tint_opacity = *tint.get_ref();
        }
        if let Some(width) = &effects.border_width {
            theme.border_width = *width.get_ref();
        }
        if let Some(colour) = &effects.border_colour {
            theme.palette.border = self.palette.border_colour(colour.get_ref());
        }
        if let Some(opacity) = &effects.border_opacity {
            theme.palette.border.a = (opacity.get_ref() * 255.0 / 100.0).round() as u8;
        }
        theme
    }

    /// The same accent, text and motion on plain black without a border, as the Blob is by default.
    pub fn on_black(&self) -> Self {
        let mut palette = Palette::tinted(Rgba::rgb(0, 0, 0), self.palette.accent);
        palette.border.a = self.palette.border.a;
        Self { palette, material: Material::Glass, tint_opacity: 100.0, border_width: 0.0, ..self.clone() }
    }

    pub fn glass_tint(&self) -> Rgba {
        self.palette.surface.with_alpha((self.tint_opacity * 255.0 / 100.0).round() as u8)
    }

    pub fn text_size(&self, size: TextSize) -> f32 {
        let factor = match size {
            TextSize::Caption => 0.85,
            TextSize::Body => 1.0,
            TextSize::Subtitle => 1.15,
            TextSize::Title => 1.55,
            TextSize::Display => 2.6,
            TextSize::Emblem => 3.4,
        };
        (self.font_size * factor).round()
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            palette: Palette::new(Scheme::Dark, Rgba::rgb(0x4c, 0xc2, 0xff)),
            wash: None,
            material: Material::Glass,
            blur: 18.0,
            tint_opacity: 84.0,
            border_width: 0.0,
            radius: 16.0,
            gap: 6.0,
            font: mochi_core::config::FONT.into(),
            heading_font: mochi_core::config::HEADING_FONT.into(),
            icon_font: "Segoe Fluent Icons".into(),
            font_size: 13.0,
            motion: true,
            touch: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_growing_bounces() {
        let motion = Motion::BLOB;
        assert_eq!(motion.between((160.0, 28.0), (400.0, 600.0)), motion.open);
        assert_eq!(motion.between((400.0, 600.0), (400.0, 300.0)), motion.close, "a shorter tab");
        assert_eq!(motion.between((300.0, 400.0), (400.0, 200.0)), motion.close, "wider, but smaller");
        assert!(motion.open.damping_ratio < 1.0 && motion.close.damping_ratio >= 1.0);
    }
}
