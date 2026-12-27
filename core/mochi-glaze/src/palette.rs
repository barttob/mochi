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
    /// Something is done or well.
    pub success: Rgba,
    /// Something ends or gets lost, such as closing a window or shutting down.
    pub danger: Rgba,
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

/// The same hue as bright as it goes, and pale enough to look like light rather than paint. Black stays black.
fn vivid(colour: Rgba) -> Rgba {
    const BRIGHT: f32 = 242.0;
    const PALEST: f32 = 128.0;
    let max = colour.r.max(colour.g).max(colour.b);
    if max == 0 {
        return colour;
    }
    let lift = |v: u8| (f32::from(v) * BRIGHT / f32::from(max)).round() as u8;
    let bright = Rgba { r: lift(colour.r), g: lift(colour.g), b: lift(colour.b), a: colour.a };
    let min = f32::from(bright.r.min(bright.g).min(bright.b));
    bright.mix(WHITE, ((PALEST - min) / (255.0 - min)).max(0.0))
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

    /// Nearly black (or white) surfaces with a hint of `hue`, and controls in a clear version of it. The light that
    /// `Theme::wash` lays over them carries the rest of the colour.
    pub fn toned(scheme: Scheme, hue: Rgba) -> Self {
        let base = match scheme {
            Scheme::Dark => Rgba::rgb(9, 9, 11).mix(hue, 0.09),
            Scheme::Light => Rgba::rgb(247, 247, 249).mix(hue, 0.07),
        };
        Self::tinted(base, vivid(hue))
    }

    /// Colours over a base colour (an accent, a wallpaper's, or the user's own): the scheme and text colour are
    /// whichever reads best on it.
    pub fn tinted(base: Rgba, accent: Rgba) -> Self {
        let base = base.with_alpha(255);
        let text = foreground(base);
        let (scheme, overlay, [warning, success, danger]) = if text == WHITE {
            (Scheme::Dark, WHITE, [Rgba::rgb(252, 185, 0), Rgba::rgb(108, 203, 95), Rgba::rgb(255, 120, 117)])
        } else {
            (Scheme::Light, BLACK, [Rgba::rgb(157, 93, 0), Rgba::rgb(15, 123, 15), Rgba::rgb(196, 43, 28)])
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
            success: readable(success, base),
            danger: readable(danger, base),
        }
    }

    /// The same surfaces with controls in `accent`, lighter or darker where it could not be read on them.
    pub fn with_accent(self, accent: Rgba) -> Self {
        let accent = self.on_surface(accent);
        Self { accent, on_accent: foreground(accent), focus: accent, ..self }
    }
}

/// The colour that best represents an image: the average of its most common vivid hue, or of all pixels when the
/// image is nearly grey. `pixels` is typically a 32×32 thumbnail.
pub fn dominant(pixels: &[Rgba]) -> Option<Rgba> {
    dominants(pixels).map(|[first, _]| first)
}

/// `dominant`, and the most common vivid hue well apart from it; the same colour twice when there is none.
pub fn dominants(pixels: &[Rgba]) -> Option<[Rgba; 2]> {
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
    let heaviest = |far: &dyn Fn(usize) -> bool| {
        (0..bins.len()).filter(|&i| far(i)).max_by(|&a, &b| bins[a].0.total_cmp(&bins[b].0))
    };
    // A vivid hue must cover a fair share of the picture to stand for it.
    let fair = |i: usize, share: f32| {
        let (weight, sum) = bins[i];
        (weight > pixels.len() as f32 * share).then(|| average(sum, weight))
    };
    let first = heaviest(&|_| true)?;
    let Some(colour) = fair(first, 0.05) else {
        let grey = average(all, pixels.len() as f32);
        return Some([grey, grey]);
    };
    let apart = |i: usize| i.abs_diff(first).min(bins.len() - i.abs_diff(first)) >= 2;
    let second = heaviest(&apart).and_then(|i| fair(i, 0.02));
    Some([colour, second.unwrap_or(colour)])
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
            for colour in [p.text, p.text_muted, p.accent, p.focus, p.warning, p.success, p.danger] {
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
    fn a_second_hue_counts_only_when_apart_and_common_enough() {
        let red = vec![Rgba::rgb(200, 40, 40); 300];
        let with = |other: Rgba, n: usize| dominants(&[red.clone(), vec![other; n]].concat()).unwrap();
        let (blue, orange) = (Rgba::rgb(40, 40, 200), Rgba::rgb(200, 160, 40));
        assert_eq!(with(blue, 100), [red[0], blue]);
        assert_eq!(with(orange, 100), [red[0]; 2], "a neighbouring hue is the same light");
        assert_eq!(with(blue, 3), [red[0]; 2], "a speck does not colour the shell");
    }

    #[test]
    fn toned_surfaces_are_nearly_black_or_white_and_their_accent_is_bright() {
        for hue in [Rgba::rgb(48, 70, 120), Rgba::rgb(20, 60, 30), Rgba::rgb(230, 190, 40), Rgba::rgb(0, 0, 0)] {
            let dark = Palette::toned(Scheme::Dark, hue);
            assert_eq!(dark.scheme, Scheme::Dark);
            assert!(dark.surface.luminance() < 0.02, "{:?}", dark.surface);
            assert!(dark.accent.contrast(dark.surface) >= 4.5 && dark.on_accent.contrast(dark.accent) >= 4.5);
            let light = Palette::toned(Scheme::Light, hue);
            assert_eq!(light.scheme, Scheme::Light);
            assert!(light.surface.luminance() > 0.7 && light.accent.contrast(light.surface) >= 4.5);
        }
        let blue = Palette::toned(Scheme::Dark, Rgba::rgb(48, 70, 120)).accent;
        assert!(blue.b > 230 && blue.b > blue.r + 60, "still blue: {blue:?}");
    }

    #[test]
    fn dominant_of_a_grey_image_is_its_average() {
        let mut pixels = vec![Rgba::rgb(100, 100, 100); 50];
        pixels.extend(vec![Rgba::rgb(200, 200, 200); 50]);
        assert_eq!(dominant(&pixels), Some(Rgba::rgb(150, 150, 150)));
        assert_eq!(dominant(&[]), None);
    }
}
