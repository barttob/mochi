//! A note's text as lines for the open look, and the line that says most about it in the list.

use mochi_core::events::Note;

/// Breaks text into lines of at most `room` characters, between words where there are any.
pub fn wrap(text: &str, room: usize) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut row = String::new();
        let mut width = 0;
        for word in line.trim_end().replace('\t', "    ").split_inclusive(' ') {
            let mut word: Vec<char> = word.chars().collect();
            let length = word.iter().rposition(|c| *c != ' ').map_or(0, |last| last + 1);
            if width > 0 && width + length > room {
                out.push(std::mem::take(&mut row).trim_end().to_string());
                width = 0;
            }
            while word.iter().rposition(|c| *c != ' ').is_some_and(|last| last >= room) {
                let rest = word.split_off(room);
                out.push(word.into_iter().collect());
                word = rest;
            }
            width += word.len();
            row.extend(word);
        }
        out.push(row.trim_end().to_string());
    }
    out
}

/// The first line with words that is not just the title again.
pub fn preview(note: &Note) -> Option<&str> {
    let words = |line: &str| line.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let title = words(&note.title);
    note.text.lines().map(str::trim).find(|line| {
        let words = words(line);
        !words.is_empty() && words != title
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_break_between_words() {
        assert_eq!(wrap("one two three\n\n  four", 8), ["one two", "three", "", "  four"]);
        assert_eq!(wrap("abcdefghij kl", 4), ["abcd", "efgh", "ij", "kl"]);
        assert_eq!(wrap("exactly8 x", 8), ["exactly8", "x"], "the space at the end takes no room");
        assert_eq!(wrap("żółw żaba", 4), ["żółw", "żaba"]);
        assert!(wrap("", 8).is_empty());
    }

    #[test]
    fn previews_skip_the_title() {
        let note = |text: &str| Note {
            id: 1,
            title: "Plan_ B".into(),
            path: String::new(),
            text: text.into(),
            cut: false,
            editable: true,
        };
        assert_eq!(preview(&note("# Plan: B\n\n---\ncall Ana")), Some("call Ana"));
        assert_eq!(preview(&note("Plan: B")), None);
        assert_eq!(preview(&note("")), None);
    }
}
