//! Lyrics from lrclib.net's answer: synced LRC lines with their start times, or plain lines, and which line is due.

use mochi_core::json::{self, Json};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lyrics {
    /// Lines with the millisecond they start at, earliest first.
    Synced(Vec<(u64, String)>),
    /// Lines without times.
    Plain(Vec<String>),
    /// No lyrics for the track (or none could be fetched).
    Missing,
}

impl Lyrics {
    /// Reads an lrclib.net answer: its `syncedLyrics`, or else its `plainLyrics`. An error (404 included) or an
    /// answer with neither, such as an instrumental, is `Missing`.
    pub fn from_answer(answer: &Result<String, String>) -> Self {
        let Some(record) = answer.as_ref().ok().and_then(|body| json::parse(body)) else { return Self::Missing };
        let text = |key| record.get(key).and_then(Json::as_str).unwrap_or("");
        let synced = parse_lrc(text("syncedLyrics"));
        if !synced.is_empty() {
            return Self::Synced(synced);
        }
        let plain: Vec<String> =
            text("plainLyrics").lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
        if plain.is_empty() { Self::Missing } else { Self::Plain(plain) }
    }
}

/// Reads LRC text: `[mm:ss.xx] words` lines, several time tags on one line, and an `[offset:±ms]` tag (positive
/// shows lines sooner). Other tags (`[ar:…]`) and lines without a time are skipped.
pub fn parse_lrc(text: &str) -> Vec<(u64, String)> {
    let mut offset = 0i64;
    let mut lines = Vec::new();
    for line in text.lines() {
        let mut rest = line.trim();
        let mut times = Vec::new();
        while let Some(tag) = rest.strip_prefix('[') {
            let Some(end) = tag.find(']') else { break };
            let (inside, after) = (&tag[..end], &tag[end + 1..]);
            if let Some(ms) = time_tag(inside) {
                times.push(ms);
            } else if let Some(value) = inside.strip_prefix("offset:") {
                offset = value.trim().parse().unwrap_or(offset);
            } else {
                break;
            }
            rest = after.trim_start();
        }
        let words = rest.trim();
        lines.extend(times.into_iter().map(|ms| (ms, words.to_string())));
    }
    for (ms, _) in &mut lines {
        *ms = ms.saturating_add_signed(offset.saturating_neg());
    }
    lines.sort_by_key(|(ms, _)| *ms);
    lines
}

/// `mm:ss`, `mm:ss.x`, `mm:ss.xx`, `mm:ss.xxx` or `mm:ss:xx`, in milliseconds.
fn time_tag(tag: &str) -> Option<u64> {
    let (minutes, rest) = tag.split_once(':')?;
    let (seconds, fraction) = match rest.split_once(['.', ':']) {
        Some((seconds, fraction)) => (seconds, fraction),
        None => (rest, ""),
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(minutes) || seconds.len() != 2 || !digits(seconds) || fraction.len() > 3 {
        return None;
    }
    if !fraction.is_empty() && !digits(fraction) {
        return None;
    }
    let seconds: u64 = seconds.parse().ok().filter(|&s| s < 60)?;
    let fraction_ms = match fraction.len() {
        0 => 0,
        n => fraction.parse::<u64>().ok()? * 10u64.pow(3 - n as u32),
    };
    minutes.parse::<u64>().ok()?.checked_mul(60_000)?.checked_add(seconds * 1000 + fraction_ms)
}

/// The previous, current and next line at `position_ms`; before the first line only the next one is known.
pub fn around(lines: &[(u64, String)], position_ms: u64) -> [Option<&str>; 3] {
    let line = |index: Option<usize>| index.and_then(|i| lines.get(i)).map(|(_, words)| words.as_str());
    match current_index(lines, position_ms) {
        None => [None, None, line(Some(0))],
        Some(current) => [line(current.checked_sub(1)), line(Some(current)), line(Some(current + 1))],
    }
}

/// Which line is current at `position_ms`, so a tick can tell whether the lyrics moved on.
pub fn current_index(lines: &[(u64, String)], position_ms: u64) -> Option<usize> {
    lines.partition_point(|(start, _)| *start <= position_ms).checked_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(list: &[(u64, &str)]) -> Vec<(u64, String)> {
        list.iter().map(|(ms, words)| (*ms, words.to_string())).collect()
    }

    #[test]
    fn reads_lrc() {
        let text = "[ar:Someone]\n[00:01.5]One\n[00:12.34][01:02.000] Two \n[1:03:40]Three\nno time\n[00:20.00]\n";
        assert_eq!(parse_lrc("[18446744073709551615:00]bad\n[00:01]Good"), lines(&[(1000, "Good")]));
        assert_eq!(
            parse_lrc(text),
            lines(&[(1500, "One"), (12_340, "Two"), (20_000, ""), (62_000, "Two"), (63_400, "Three")])
        );
        assert_eq!(parse_lrc("[offset:+500]\n[00:10.00]A\n[00:00.20]B"), lines(&[(0, "B"), (9500, "A")]));
        for bad in ["[0:6.00]x", "[00:60.00]x", "[aa:10]x", "[00:10.0000]x", "[00:10.x]x", "[00:10x"] {
            assert_eq!(parse_lrc(bad), [], "{bad}");
        }
    }

    #[test]
    fn reads_lrclib_answers() {
        let synced = r#"{"plainLyrics": "One\nTwo", "syncedLyrics": "[00:01.00] One\n[00:02.00] Two"}"#;
        assert_eq!(Lyrics::from_answer(&Ok(synced.into())), Lyrics::Synced(lines(&[(1000, "One"), (2000, "Two")])));
        let plain = r#"{"plainLyrics": "One\n\nTwo", "syncedLyrics": null}"#;
        assert_eq!(Lyrics::from_answer(&Ok(plain.into())), Lyrics::Plain(vec!["One".into(), "Two".into()]));
        let instrumental = r#"{"instrumental": true, "plainLyrics": null, "syncedLyrics": null}"#;
        assert_eq!(Lyrics::from_answer(&Ok(instrumental.into())), Lyrics::Missing);
        assert_eq!(Lyrics::from_answer(&Ok("<html>".into())), Lyrics::Missing);
        assert_eq!(Lyrics::from_answer(&Err("Not found (404).".into())), Lyrics::Missing);
    }

    #[test]
    fn picks_the_lines_around_the_position() {
        let l = lines(&[(1000, "One"), (2000, "Two"), (3000, "Three")]);
        assert_eq!(around(&l, 0), [None, None, Some("One")]);
        assert_eq!(around(&l, 1000), [None, Some("One"), Some("Two")]);
        assert_eq!(around(&l, 2500), [Some("One"), Some("Two"), Some("Three")]);
        assert_eq!(around(&l, 9000), [Some("Two"), Some("Three"), None]);
        assert_eq!((current_index(&l, 999), current_index(&l, 2999)), (None, Some(1)));
        assert_eq!(around(&[], 5000), [None, None, None]);
    }
}
