//! Turns mochi.toml's `[glaze]` and Windows' own colours into the `Theme` every element draws with.

use mochi_core::config::{GlazeConfig, Surface, parse_hex};
use mochi_glaze::{Material, Palette, Rgba, Scheme, Theme};

/// The colours Windows offers, read on the interface thread (dark mode, accent) or a helper thread (wallpaper).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemColours {
    pub dark: bool,
    pub accent: Rgba,
    /// The wallpaper's dominant colour, once known.
    pub wallpaper: Option<Rgba>,
}

pub fn theme(glaze: &GlazeConfig, system: &SystemColours, animations: bool) -> Theme {
    let accent = system.accent;
    let scheme = if system.dark { Scheme::Dark } else { Scheme::Light };
    let palette = match glaze.colour.get_ref().as_str() {
        "dark" => Palette::new(Scheme::Dark, accent),
        "light" => Palette::new(Scheme::Light, accent),
        "accent" => Palette::toned(scheme, accent),
        "wallpaper" => Palette::toned(scheme, system.wallpaper.unwrap_or(accent)),
        hex => match parse_hex(hex) {
            Some([r, g, b]) => Palette::tinted(Rgba::rgb(r, g, b), Rgba::rgb(r, g, b)),
            None => Palette::new(scheme, accent),
        },
    };
    Theme {
        palette,
        material: match glaze.surface {
            Surface::Glass => Material::Glass,
            Surface::Solid => Material::Solid,
            Surface::Transparent => Material::Transparent,
        },
        radius: *glaze.radius.get_ref(),
        gap: *glaze.gap.get_ref(),
        font: glaze.font.clone(),
        font_size: *glaze.font_size.get_ref(),
        motion: glaze.motion && animations,
        ..Theme::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mochi_core::config::Config;

    const LIGHT_SYSTEM: SystemColours = SystemColours { dark: false, accent: Rgba::rgb(0, 120, 212), wallpaper: None };

    fn glaze(text: &str) -> GlazeConfig {
        Config::parse(text).unwrap().glaze
    }

    #[test]
    fn system_follows_windows_dark_mode() {
        assert_eq!(theme(&glaze(""), &LIGHT_SYSTEM, true).palette.scheme, Scheme::Light);
        let dark = SystemColours { dark: true, ..LIGHT_SYSTEM };
        assert_eq!(theme(&glaze(""), &dark, true).palette.scheme, Scheme::Dark);
    }

    #[test]
    fn named_and_hex_colours() {
        assert_eq!(theme(&glaze("[glaze]\ncolour = \"dark\""), &LIGHT_SYSTEM, true).palette.scheme, Scheme::Dark);
        let t = theme(&glaze("[glaze]\ncolour = \"#f5e0dc\""), &LIGHT_SYSTEM, true);
        assert_eq!(t.palette.scheme, Scheme::Light);
        assert_eq!(t.palette.surface.with_alpha(255), Rgba::rgb(0xf5, 0xe0, 0xdc));
        assert!(t.palette.accent.contrast(t.palette.surface) >= 4.5);
    }

    #[test]
    fn wallpaper_falls_back_to_the_accent_until_known() {
        let g = glaze("[glaze]\ncolour = \"wallpaper\"");
        let accent = glaze("[glaze]\ncolour = \"accent\"");
        for dark in [true, false] {
            let system = SystemColours { dark, ..LIGHT_SYSTEM };
            let fallback = theme(&g, &system, true).palette;
            assert_eq!(fallback, theme(&accent, &system, true).palette);
            let known = SystemColours { wallpaper: Some(Rgba::rgb(40, 60, 30)), ..system };
            let wallpaper = theme(&g, &known, true).palette;
            assert_ne!(wallpaper.accent, fallback.accent);
            for p in [fallback, wallpaper] {
                assert_eq!(p.scheme, if dark { Scheme::Dark } else { Scheme::Light });
                assert!(p.surface.r.abs_diff(p.surface.b) < 25);
                assert!(p.accent.contrast(p.surface) >= 4.5);
                assert!(p.on_accent.contrast(p.accent) >= 4.5);
            }
        }
    }

    #[test]
    fn motion_needs_both_switches() {
        assert!(theme(&glaze(""), &LIGHT_SYSTEM, true).motion);
        assert!(!theme(&glaze(""), &LIGHT_SYSTEM, false).motion);
        assert!(!theme(&glaze("[glaze]\nmotion = false"), &LIGHT_SYSTEM, true).motion);
    }

    #[test]
    fn shape_and_text_values_carry_over() {
        let t = theme(&glaze("[glaze]\nradius = 4\ngap = 2\nfont_size = 15\nsurface = \"solid\""), &LIGHT_SYSTEM, true);
        assert_eq!((t.radius, t.gap, t.font_size, t.material), (4.0, 2.0, 15.0, Material::Solid));
    }
}
