//! Turns mochi.toml's `[glaze]` and Windows' own colours into the `Theme` every element draws with.

use mochi_core::config::{BlobSurface, Config, GlazeConfig, Surface, parse_hex};
use mochi_glaze::{Material, Palette, Rgba, Scheme, Theme};
use mochi_windows::system;

/// The colours Windows offers, read on the interface thread (dark mode, accent) or a helper thread (wallpaper).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemColours {
    pub dark: bool,
    pub accent: Rgba,
    /// The wallpaper's main colour and one to go with it, once known.
    pub wallpaper: Option<[Rgba; 2]>,
}

pub fn theme(glaze: &GlazeConfig, system: &SystemColours, animations: bool) -> Theme {
    let accent = system.accent;
    let scheme = if system.dark { Scheme::Dark } else { Scheme::Light };
    let name = glaze.colour.get_ref().as_str();
    let own = |name: &str| parse_hex(name).map(|[r, g, b]| Rgba::rgb(r, g, b));
    let wash = match name {
        "accent" => Some([accent; 2]),
        "wallpaper" => Some(system.wallpaper.unwrap_or([accent; 2])),
        _ => None,
    };
    let mut palette = match name {
        "dark" => Palette::new(Scheme::Dark, accent),
        "light" => Palette::new(Scheme::Light, accent),
        "accent" | "wallpaper" => Palette::toned(scheme, wash.map_or(accent, |[main, _]| main)),
        hex => match own(hex) {
            Some(colour) => Palette::tinted(colour, colour),
            None => Palette::new(scheme, accent),
        },
    };
    if let Some(accent) = own(glaze.accent.get_ref()) {
        palette = palette.with_accent(accent);
    }
    let wash = match glaze.glow.get_ref().as_str() {
        "auto" => wash,
        // `none` is no colour either.
        glow => own(glow).map(|colour| [colour; 2]),
    };
    let border = palette.border_colour(glaze.border_colour.get_ref());
    palette.border = border.with_alpha((glaze.border_opacity.get_ref() * 255.0 / 100.0).round() as u8);
    Theme {
        palette,
        wash,
        blur: *glaze.blur.get_ref(),
        tint_opacity: *glaze.tint_opacity.get_ref(),
        border_width: *glaze.border_width.get_ref(),
        material: match glaze.surface {
            Surface::Glass => Material::Glass,
            Surface::Solid => Material::Solid,
            Surface::Transparent => Material::Transparent,
        },
        radius: *glaze.radius.get_ref(),
        gap: *glaze.gap.get_ref(),
        font: glaze.font.clone(),
        heading_font: glaze.heading_font.clone(),
        font_size: *glaze.font_size.get_ref(),
        motion: glaze.motion && animations,
        ..Theme::default()
    }
}

/// `theme` with what Windows says now about animations and touch.
pub fn current(glaze: &GlazeConfig, colours: &SystemColours) -> Theme {
    Theme { touch: system::touch_screen(), ..theme(glaze, colours, system::animations_enabled()) }
}

/// The Blob's theme: plain black or the shell's own, then `[glaze.blob]` over it.
pub fn blob(theme: &Theme, config: &Config) -> Theme {
    let base = match config.blob.surface {
        BlobSurface::Black => theme.on_black(),
        BlobSurface::Glaze => theme.clone(),
    };
    base.with_effects(&config.glaze.blob)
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
            let known = SystemColours { wallpaper: Some([Rgba::rgb(40, 60, 30), Rgba::rgb(90, 40, 20)]), ..system };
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
    fn only_desktop_colours_light_the_panels() {
        let light = |text: &str, system: &SystemColours| theme(&glaze(text), system, true).wash;
        let colours = [Rgba::rgb(40, 60, 90), Rgba::rgb(200, 150, 20)];
        let known = SystemColours { dark: true, wallpaper: Some(colours), ..LIGHT_SYSTEM };
        assert_eq!(light("", &known), Some(colours), "the wallpaper, by default");
        assert_eq!(light("[glaze]\ncolour = 'accent'", &known), Some([known.accent; 2]));
        for plain in ["system", "dark", "light", "#102030"] {
            assert_eq!(light(&format!("[glaze]\ncolour = '{plain}'"), &known), None);
        }
        let config = Config::default();
        assert_eq!(blob(&theme(&config.glaze, &known, true), &config).wash, Some(colours), "the black Blob too");
    }

    #[test]
    fn accent_and_glow_can_differ_from_the_surface() {
        let dark = SystemColours { dark: true, wallpaper: Some([Rgba::rgb(40, 60, 90); 2]), ..LIGHT_SYSTEM };
        let of = |text: &str| theme(&glaze(&format!("[glaze]\n{text}")), &dark, true);
        let t = of("colour = '#111a14'\naccent = '#b4d66f'\nglow = '#6f9a4a'\nborder_colour = 'accent'");
        let green = Rgba::rgb(0xb4, 0xd6, 0x6f);
        assert_eq!((t.palette.accent, t.palette.focus, t.palette.border.with_alpha(255)), (green, green, green));
        assert_eq!(t.wash, Some([Rgba::rgb(0x6f, 0x9a, 0x4a); 2]));

        let (plain, changed) = (of(""), of("accent = '#ff4d36'\nglow = 'none'"));
        assert_eq!(changed.palette.surface, plain.palette.surface, "the wallpaper's panels stay");
        assert_eq!((changed.palette.accent, changed.wash), (Rgba::rgb(0xff, 0x4d, 0x36), None));

        let dim = of("colour = '#111a14'\naccent = '#141c18'").palette;
        assert!(dim.accent.contrast(dim.surface) >= 4.5 && dim.on_accent.contrast(dim.accent) >= 4.5);
    }

    #[test]
    fn every_flavour_has_colours_of_its_own_that_can_be_read() {
        for name in mochi_core::flavour::BUILT_IN.into_iter().filter(|name| *name != "mochi") {
            let config = mochi_core::flavour::built_in(name).unwrap().alone().unwrap();
            let p = theme(&config.glaze, &LIGHT_SYSTEM, true).palette;
            let wanted = parse_hex(config.glaze.accent.get_ref()).map(|[r, g, b]| Rgba::rgb(r, g, b));
            assert_eq!(Some(p.accent), wanted, "{name}: its accent needs no correction");
            assert!(p.on_accent.contrast(p.accent) >= 4.5, "{name}");
            for colour in [p.text, p.text_muted, p.warning, p.success, p.danger] {
                assert!(colour.contrast(p.surface) >= 4.5, "{name}: {colour:?}");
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
    fn glass_and_border_opacity_are_independent() {
        let g = glaze(
            "[glaze]\nblur = 0\ntint_opacity = 50\nborder_width = 2.5\nborder_opacity = 100\nborder_colour = '#123abc'",
        );
        let t = theme(&g, &LIGHT_SYSTEM, true);
        assert_eq!((t.blur, t.glass_tint().a, t.border_width), (0.0, 128, 2.5));
        assert_eq!(t.palette.border, Rgba::rgb(0x12, 0x3a, 0xbc));
        let g = glaze("[glaze]\nblur = 60\ntint_opacity = 100\nborder_opacity = 0\nborder_colour = 'accent'");
        let t = theme(&g, &LIGHT_SYSTEM, true);
        assert_eq!((t.blur, t.glass_tint().a), (60.0, 255));
        assert_eq!(t.palette.border, t.palette.accent.with_alpha(0));
    }

    #[test]
    fn individual_effects_inherit_from_global_not_neighbouring_surfaces() {
        let text = r##"
[glaze]
blur = 9
border_width = 2
border_colour = "#ac5f75"
border_opacity = 40
[glaze.bar.main]
blur = 0
border_width = 0
[glaze.bit.clock]
border_colour = "auto"
[glaze.blob]
border_opacity = 100
[glaze.pop]
tint_opacity = 0
[glaze.puff]
border_colour = "accent"
[profile.docked]
screens = 2
[profile.docked.glaze.bit.clock]
blur = 38
"##;
        let (config, _) = Config::with_profiles(text, &["docked"]).unwrap();
        let g = &config.glaze;
        let global = theme(g, &LIGHT_SYSTEM, false);
        let rail = global.with_effects(&g.bar["main"]);
        let clock = global.with_effects(&g.bit["clock"]);
        assert_eq!((rail.blur, rail.border_width), (0.0, 0.0));
        assert_eq!((clock.blur, clock.border_width), (38.0, 2.0));
        assert_eq!(clock.palette.border, Rgba::rgb(0, 0, 0).with_alpha(102));
        assert_eq!(global.with_effects(&g.blob).palette.border, Rgba::rgb(0xac, 0x5f, 0x75));
        assert_eq!(global.with_effects(&g.pop).glass_tint().a, 0);
        assert_eq!(global.with_effects(&g.puff).palette.border, global.palette.accent.with_alpha(102));
        assert_eq!((global.blur, global.border_width, global.palette.border.a), (9.0, 2.0, 102));
    }

    #[test]
    fn the_blob_is_black_unless_told_otherwise() {
        let of = |text: &str| {
            let config = Config::parse(text).unwrap();
            let shell = theme(&config.glaze, &LIGHT_SYSTEM, true);
            (blob(&shell, &config), shell)
        };
        let glass = "[glaze]\ntint_opacity = 10\nborder_width = 2\nborder_colour = 'accent'\n";
        let (black, _) = of(glass);
        assert_eq!((black.glass_tint(), black.border_width), (Rgba::rgb(0, 0, 0), 0.0));
        assert_eq!(black.palette.scheme, Scheme::Dark, "white text on it, in light mode too");
        assert!(black.palette.accent.contrast(Rgba::rgb(0, 0, 0)) >= 4.5);
        let (same, shell) = of(&format!("{glass}[blob]\nsurface = 'glaze'\n"));
        assert_eq!(same, shell);
        let (smoked, _) = of("[glaze.blob]\ntint_opacity = 50\nborder_width = 1\n");
        assert_eq!((smoked.glass_tint(), smoked.border_width), (Rgba::rgb(0, 0, 0).with_alpha(128), 1.0));
    }

    #[test]
    fn shape_and_text_values_carry_over() {
        let t = theme(&glaze("[glaze]\nradius = 4\ngap = 2\nfont_size = 15\nsurface = \"solid\""), &LIGHT_SYSTEM, true);
        assert_eq!((t.radius, t.gap, t.font_size, t.material), (4.0, 2.0, 15.0, Material::Solid));
    }
}
