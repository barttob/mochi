//! Timers and focus sessions typed into Pop: `timer 10 min`, `10m timer`, `focus 45`, `focus`.

use crate::time::{FOCUS_LENGTHS, parse_length};

/// What to start, with its length in seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Timer(i64),
    /// None: as long as focus sessions usually are.
    Focus(Option<i64>),
}

/// Reads a query that asks for a timer or a focus session: the word first or last, and a length.
pub fn parse(text: &str) -> Option<Start> {
    let text = text.trim().to_ascii_lowercase();
    if text == "focus" {
        return Some(Start::Focus(None));
    }
    // Only as a word of its own: `timers` and `autofocus` are something else.
    let length = |word: &str| {
        let after = text.strip_prefix(word).filter(|rest| rest.starts_with(char::is_whitespace));
        let before = || text.strip_suffix(word).filter(|rest| rest.ends_with(char::is_whitespace));
        let rest = after.or_else(before)?.trim();
        parse_length(rest.strip_prefix("for ").unwrap_or(rest))
    };
    let focus = || length("focus").filter(|seconds| FOCUS_LENGTHS.contains(seconds));
    length("timer").map(Start::Timer).or_else(|| focus().map(|seconds| Start::Focus(Some(seconds))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_timers_and_focus_sessions() {
        for (text, start) in [
            ("timer 10 min", Start::Timer(600)),
            ("Timer 25", Start::Timer(1500)),
            ("10m timer", Start::Timer(600)),
            ("timer for 1 h 30 min", Start::Timer(5400)),
            ("focus", Start::Focus(None)),
            (" focus 45 ", Start::Focus(Some(2700))),
            ("1h focus", Start::Focus(Some(3600))),
        ] {
            assert_eq!(parse(text), Some(start), "{text}");
        }
        for other in
            ["timer", "timer ", "timers 10", "timer10", "egg timer", "focus stop", "focus 30s", "focus 5h", "10 min"]
        {
            assert_eq!(parse(other), None, "{other}");
        }
    }
}
