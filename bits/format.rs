//! Formatting shared by Bits: byte sizes, transfer rates and percentages.

/// Bytes with a binary unit and at most one decimal: `512 B`, `1.2 KB`, `3.4 GB`.
pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if n < 1024 {
        return format!("{n} B");
    }
    let mut value = n as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1023.95 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if value >= 100.0 { format!("{value:.0} {}", UNITS[unit]) } else { format!("{value:.1} {}", UNITS[unit]) }
}

/// Bytes per second: `1.2 MB/s`.
pub fn rate(bytes_per_second: u64) -> String {
    format!("{}/s", bytes(bytes_per_second))
}

/// Text made safe for a query value: every byte except letters, digits and `-._~` becomes `%XX` (UTF-8).
pub fn percent_encode(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.extend(['%', HEX[usize::from(byte >> 4)] as char, HEX[usize::from(byte & 15)] as char]);
        }
    }
    out
}

/// A whole percentage, clamped to 0..=100: `12%`.
pub fn percent(value: f32) -> String {
    format!("{}%", round_percent(value))
}

/// The percentage as shown, so callers can tell whether a shown value changed.
pub fn round_percent(value: f32) -> u8 {
    value.clamp(0.0, 100.0).round() as u8
}

/// Bytes as gigabytes with one decimal, without unit: `7.8`.
pub fn gigabytes(n: u64) -> String {
    format!("{:.1}", n as f64 / (1024.0 * 1024.0 * 1024.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_sizes() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(1023), "1023 B");
        assert_eq!(bytes(1024), "1.0 KB");
        assert_eq!(bytes(1_258_291), "1.2 MB");
        assert_eq!(bytes(200 * 1024 * 1024), "200 MB");
        assert_eq!(bytes(1024 * 1024 - 1), "1.0 MB");
        assert_eq!(rate(1_258_291), "1.2 MB/s");
        assert_eq!(gigabytes(8 * 1024 * 1024 * 1024), "8.0");
    }

    #[test]
    fn rounds_percentages() {
        assert_eq!(percent(12.4), "12%");
        assert_eq!(percent(12.5), "13%");
        assert_eq!(percent(-3.0), "0%");
        assert_eq!(percent(140.0), "100%");
    }
}
