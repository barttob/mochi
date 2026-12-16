//! Which clipboard entries the open look shows, and how an entry reads in one row.

use mochi_core::events::ClipEntry;
use mochi_core::time::LocalTime;

/// Most rows the open look shows: as many as fit the open Blob without scrolling.
pub const MAX_ROWS: usize = 12;

/// The entries matching `search` (case-insensitive, anywhere in the text; secrets only while not searching),
/// pinned first, then newest, at most `MAX_ROWS`; and how many more match. `entries` comes newest first.
pub fn shown<'a>(entries: &'a [ClipEntry], search: &str) -> (Vec<&'a ClipEntry>, usize) {
    let search = search.trim().to_lowercase();
    let mut shown: Vec<&ClipEntry> = entries
        .iter()
        .filter(|e| search.is_empty() || (!e.secret && e.text.to_lowercase().contains(&search)))
        .collect();
    shown.sort_by_key(|e| !e.pinned);
    let more = shown.len().saturating_sub(MAX_ROWS);
    shown.truncate(MAX_ROWS);
    (shown, more)
}

/// The first line of `text` that is not blank, trimmed.
pub fn first_line(text: &str) -> &str {
    text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("")
}

/// `HH:mm`.
pub fn time(at: &LocalTime) -> String {
    format!("{:02}:{:02}", at.hour, at.minute)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: u64, text: &str, pinned: bool) -> ClipEntry {
        ClipEntry { id, text: text.into(), secret: false, pinned, copied: LocalTime::default() }
    }

    fn ids(entries: &[ClipEntry], search: &str) -> Vec<u64> {
        shown(entries, search).0.iter().map(|e| e.id).collect()
    }

    #[test]
    fn pinned_first_then_newest_and_case_insensitive() {
        let secret = ClipEntry { secret: true, ..entry(5, "", false) };
        let entries =
            [secret, entry(4, "Hello World", false), entry(3, "pinned hello", true), entry(2, "other", false)];
        assert_eq!(ids(&entries, ""), [3, 5, 4, 2]);
        assert_eq!(ids(&entries, " HELLO "), [3, 4]);
        assert_eq!(ids(&entries, "nothing"), Vec::<u64>::new());
        let many: Vec<_> = (0..40).map(|i| entry(i, "x", false)).collect();
        let (rows, more) = shown(&many, "");
        assert_eq!((rows.len(), more), (12, 28));
        assert_eq!(shown(&many[..12], "").1, 0);
    }

    #[test]
    fn rows_read_short() {
        assert_eq!(first_line("\n  \n  first line \nsecond"), "first line");
        assert_eq!(first_line(" "), "");
        let at = LocalTime { hour: 7, minute: 5, ..LocalTime::default() };
        assert_eq!(time(&at), "07:05");
    }
}
