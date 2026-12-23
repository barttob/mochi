//! Palettes: the handful of colours every element uses, derived from light, dark, an accent or a wallpaper.

use crate::Rgba;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme {
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub scheme: Scheme,
    /// Base surface colour. Glass uses the theme's configured tint opacity.
    pub surface: Rgba,
    /// Laid over `surface` for hovered and pressed elements.
    pub raised: Rgba,
    pub text: Rgba,
    pub text_muted: Rgba,
    pub accent: Rgba,
    /// Text on an `accent` fill.
    pub on_accent: Rgba,
    pub border: Rgba,
    /// Keyboard focus ring.
    pub focus: Rgba,
    pub warning: Rgba,
}

const WHITE: Rgba = Rgba::rgb(255, 255, 255);
const INK: Rgba = Rgba::rgb(20, 20, 24);
const BLACK: Rgba = Rgba::rgb(0, 0, 0);

/// Keep the hue where possible, moving only low-contrast colours toward the more legible endpoint.
pub(crate) fn readable(colour: Rgba, background: Rgba) -> Rgba {
    if colour.contrast(background) >= 4.5 {
        return colour;
    }
    let target = if background.contrast(WHITE) >= background.contrast(BLACK) { WHITE } else { BLACK };
    (1..20).map(|step| colour.mix(target, step as f32 / 20.0)).find(|c| c.contrast(background) >= 4.5).unwrap_or(target)
}

fn foreground(base: Rgba) -> Rgba {
    if INK.contrast(base) >= 4.5 {
        INK
    } else if WHITE.contrast(base) >= 4.5 {
        WHITE
    } else {
        BLACK
    }
}

impl Palette {
    /// Resolve a validated colour without changing opacity. `auto` follows the surface, even
    /// when the global border is a custom colour.
    pub fn border_colour(&self, name: &str) -> Rgba {
        let colour = match name {
            "accent" => self.accent,
            "white" => WHITE,
            "black" => BLACK,
            _ => match mochi_core::config::parse_hex(name) {
                Some([r, g, b]) => Rgba::rgb(r, g, b),
                None if self.scheme == Scheme::Dark => WHITE,
                None => BLACK,
            },
        };
        colour.with_alpha(self.border.a)
    }

    /// `colour` for text and marks on this surface: as it is where it can be read, else lighter or darker.
    pub fn on_surface(&self, colour: Rgba) -> Rgba {
        readable(colour.with_alpha(255), self.surface.with_alpha(255))
    }

    fn neutral(scheme: Scheme) -> Rgba {
        match scheme {
            Scheme::Dark => Rgba::rgb(32, 32, 36),
            Scheme::Light => Rgba::rgb(243, 243, 246),
        }
    }

    /// Windows-like dark or light colours with the given accent.
    pub fn new(scheme: Scheme, accent: Rgba) -> Self {
        Self::tinted(Self::neutral(scheme), accent)
    }

    /// A hint of the desktop colour on large surfaces, with the full hue reserved for controls.
    pub fn toned(scheme: Scheme, accent: Rgba) -> Self {
        Self::tinted(Self::neutral(scheme).mix(accent, 0.06), accent)
    }

    /// Colours over a base colour (an accent, a wallpaper's, or the user's own): the scheme and text colour are
    /// whichever reads best on it.
    pub fn tinted(base: Rgba, accent: Rgba) -> Self {
        let base = base.with_alpha(255);
        let text = foreground(base);
        let (scheme, overlay, warning) = if text == WHITE {
            (Scheme::Dark, WHITE, Rgba::rgb(252, 185, 0))
        } else {
            (Scheme::Light, BLACK, Rgba::rgb(157, 93, 0))
        };
        // Wallpaper and flavour colours are both the surface and the starting hue for controls.
        let accent = readable(accent.with_alpha(255), base);
        Self {
            scheme,
            surface: base.with_alpha(205),
            raised: overlay.with_alpha(28),
            text,
            text_muted: readable(text.mix(base, 0.36), base),
            accent,
            on_accent: foreground(accent),
            border: overlay.with_alpha(46),
            focus: accent,
            warning: readable(warning, base),
        }
    }
}

/// The colour that best represents an image: the average of its most common vivid hue, or of all pixels when the
/// image is nearly grey. `pixels` is typically a 32×32 thumbnail.
pub fn dominant(pixels: &[Rgba]) -> Option<Rgba> {
    if pixels.is_empty() {
        return None;
    }
    let mut bins = [(0.0f32, [0.0f32; 3]); 12];
    let mut all = [0.0f32; 3];
    for p in pixels {
        let rgb = [f32::from(p.r), f32::from(p.g), f32::from(p.b)];
        for (sum, c) in all.iter_mut().zip(rgb) {
            *sum += c;
        }
        let (hue, saturation, value) = hsv(rgb);
        let weight = saturation * value;
        if weight < 0.08 {
            continue;
        }
        let bin = &mut bins[((hue / 30.0) as usize).min(11)];
        bin.0 += weight;
        for (sum, c) in bin.1.iter_mut().zip(rgb) {
            *sum += c * weight;
        }
    }
    let average = |sum: [f32; 3], n: f32| {
        Rgba::rgb((sum[0] / n).round() as u8, (sum[1] / n).round() as u8, (sum[2] / n).round() as u8)
    };
    let (weight, sum) = bins.into_iter().max_by(|a, b| a.0.total_cmp(&b.0))?;
    // A vivid hue must cover a fair share of the picture to stand for it.
    if weight > pixels.len() as f32 * 0.05 {
        Some(average(sum, weight))
    } else {
        Some(average(all, pixels.len() as f32))
    }
}

fn hsv([r, g, b]: [f32; 3]) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let hue = if delta == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    let saturation = if max == 0.0 { 0.0 } else { delta / max };
    (hue, saturation, max / 255.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_reads_on_every_base() {
        let bases = [
            Rgba::rgb(0, 0, 0),
            Rgba::rgb(255, 255, 255),
            Rgba::rgb(0, 120, 212),
            Rgba::rgb(255, 200, 0),
            Rgba::rgb(128, 128, 128),
            Rgba::rgb(30, 30, 46),
            Rgba::rgb(137, 180, 250),
        ];
        for base in bases {
            let p = Palette::tinted(base, base);
            let text = p.text.with_alpha(255);
            assert!(text.contrast(base) >= 4.5, "{base:?}: {}", text.contrast(base));
            assert!(p.on_accent.contrast(p.accent) >= 4.5, "{base:?}");
        }
    }

    #[test]
    fn schemes_follow_the_base() {
        assert_eq!(Palette::new(Scheme::Dark, Rgba::rgb(0, 120, 212)).scheme, Scheme::Dark);
        assert_eq!(Palette::new(Scheme::Light, Rgba::rgb(0, 120, 212)).scheme, Scheme::Light);
        assert_eq!(Palette::tinted(Rgba::rgb(250, 240, 200), Rgba::rgb(0, 0, 0)).scheme, Scheme::Light);
    }

    #[test]
    fn controls_and_captions_stay_visible_when_accent_matches_surface() {
        for grey in 0..=255 {
            let base = Rgba::rgb(grey, grey, grey);
            let p = Palette::tinted(base, base);
            for colour in [p.text, p.text_muted, p.accent, p.focus, p.warning] {
                assert!(colour.contrast(base) >= 4.5, "{colour:?} on {base:?}");
            }
            assert!(p.on_accent.contrast(p.accent) >= 4.5);
        }
    }

    #[test]
    fn dominant_picks_the_common_vivid_hue() {
        let mut pixels = vec![Rgba::rgb(20, 20, 20); 600];
        pixels.extend(vec![Rgba::rgb(200, 40, 40); 300]);
        pixels.extend(vec![Rgba::rgb(40, 40, 200); 100]);
        assert_eq!(dominant(&pixels), Some(Rgba::rgb(200, 40, 40)));
    }

    #[test]
    fn dominant_of_a_grey_image_is_its_average() {
        let mut pixels = vec![Rgba::rgb(100, 100, 100); 50];
        pixels.extend(vec![Rgba::rgb(200, 200, 200); 50]);
        assert_eq!(dominant(&pixels), Some(Rgba::rgb(150, 150, 150)));
        assert_eq!(dominant(&[]), None);
    }
}
