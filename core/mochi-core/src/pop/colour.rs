//! Pop's colour answers: a colour typed as `#rgb`, `#rrggbb`, `rgb(…)` or `hsl(…)`, shown in all three forms.

/// Reads `#rgb`, `#rrggbb`, `rgb(1, 2, 3)`, `rgb 1 2 3` and `hsl(210, 50%, 40%)` (case and spacing free).
pub fn parse(text: &str) -> Option<[u8; 3]> {
    let text = text.trim().to_ascii_lowercase();
    if let Some(hex) = text.strip_prefix('#') {
        return parse_hex(hex);
    }
    let (kind, rest) = text.split_at(text.find(|c: char| !c.is_ascii_alphabetic())?);
    let rest = rest.trim();
    let inner = match rest.strip_prefix('(') {
        Some(open) => open.strip_suffix(')')?,
        None => rest,
    };
    let mut parts = inner.split(|c: char| c == ',' || c.is_whitespace()).filter(|p| !p.is_empty());
    let mut next = || parts.next();
    let values = [next()?, next()?, next()?];
    if next().is_some() {
        return None;
    }
    match kind {
        "rgb" => {
            let channel = |p: &str| p.parse::<u8>().ok();
            Some([channel(values[0])?, channel(values[1])?, channel(values[2])?])
        }
        "hsl" => {
            let number = |p: &str| p.trim_end_matches(['%', '°']).parse::<f64>().ok().filter(|n| n.is_finite());
            let (hue, saturation, lightness) = (number(values[0])?, number(values[1])?, number(values[2])?);
            if !(0.0..=100.0).contains(&saturation) || !(0.0..=100.0).contains(&lightness) {
                return None;
            }
            Some(from_hsl(hue.rem_euclid(360.0), saturation / 100.0, lightness / 100.0))
        }
        _ => None,
    }
}

fn parse_hex(hex: &str) -> Option<[u8; 3]> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let digit = |i: usize| u8::from_str_radix(&hex[i..=i], 16).ok();
    match hex.len() {
        3 => Some([digit(0)? * 17, digit(1)? * 17, digit(2)? * 17]),
        6 => {
            let pair = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
            Some([pair(0)?, pair(2)?, pair(4)?])
        }
        _ => None,
    }
}

/// The colour as `#rrggbb` (lower case), `rgb(r, g, b)` and `hsl(h, s%, l%)` (rounded).
pub fn formats(rgb: [u8; 3]) -> [String; 3] {
    let [r, g, b] = rgb;
    let (h, s, l) = to_hsl(rgb);
    [
        format!("#{r:02x}{g:02x}{b:02x}"),
        format!("rgb({r}, {g}, {b})"),
        format!("hsl({}, {}%, {}%)", h.round() as u32 % 360, (s * 100.0).round(), (l * 100.0).round()),
    ]
}

/// Hue in degrees (0..360), saturation and lightness in 0..=1.
fn to_hsl(rgb: [u8; 3]) -> (f64, f64, f64) {
    let [r, g, b] = rgb.map(|c| f64::from(c) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let lightness = (max + min) / 2.0;
    let spread = max - min;
    if spread == 0.0 {
        return (0.0, 0.0, lightness);
    }
    let saturation = spread / (1.0 - (2.0 * lightness - 1.0).abs());
    let hue = if max == r {
        ((g - b) / spread).rem_euclid(6.0)
    } else if max == g {
        (b - r) / spread + 2.0
    } else {
        (r - g) / spread + 4.0
    };
    (hue * 60.0, saturation, lightness)
}

fn from_hsl(hue: f64, saturation: f64, lightness: f64) -> [u8; 3] {
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let sector = hue / 60.0;
    let x = chroma * (1.0 - (sector.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match sector as u32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let m = lightness - chroma / 2.0;
    [r, g, b].map(|c| ((c + m) * 255.0).round().clamp(0.0, 255.0) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_form() {
        assert_eq!(parse("#FF8000"), Some([255, 128, 0]));
        assert_eq!(parse("#f80"), Some([255, 136, 0]));
        assert_eq!(parse("rgb(1, 2, 3)"), Some([1, 2, 3]));
        assert_eq!(parse("RGB 1 2 3"), Some([1, 2, 3]));
        assert_eq!(parse("rgb(10 20 30)"), Some([10, 20, 30]));
        assert_eq!(parse("hsl(210, 50%, 40%)"), Some([51, 102, 153]));
        assert_eq!(parse("hsl 0 100 50"), Some([255, 0, 0]));
    }

    #[test]
    fn other_text_gives_none() {
        for text in
            ["#ff", "#ggg", "#ff80001", "rgb(256, 0, 0)", "rgb(1, 2)", "rgb(1, 2, 3, 4)", "hsl(1, 120%, 4%)", "red", ""]
        {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn shows_three_forms() {
        assert_eq!(
            formats([51, 102, 153]),
            ["#336699".to_string(), "rgb(51, 102, 153)".into(), "hsl(210, 50%, 40%)".into()]
        );
        assert_eq!(formats([255, 255, 255])[2], "hsl(0, 0%, 100%)");
        for rgb in [[12, 200, 99], [255, 0, 128], [0, 0, 0], [7, 7, 250]] {
            assert_eq!(parse(&formats(rgb)[0]), Some(rgb));
        }
    }
}
