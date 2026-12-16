//! The clipboard history's rules (newest first, repeats move up, pins stay) and its file format, without Windows.

use mochi_core::events::ClipEntry;
use mochi_core::time::LocalTime;

/// What an entry holds: plain text, or a secret's text encrypted for the user (DPAPI).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Content {
    Plain(String),
    Sealed(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub id: u64,
    pub content: Content,
    pub pinned: bool,
    pub copied: LocalTime,
}

/// The history, newest first: every pinned entry and at most `keep` others.
#[derive(Debug)]
pub(crate) struct History {
    items: Vec<Item>,
    keep: usize,
    next_id: u64,
}

impl History {
    /// A history holding what was saved (newest first): without `save` only the pins, without `secrets` no
    /// secrets, and at most `keep` unpinned entries.
    pub fn restore(keep: usize, saved: Vec<Item>, save: bool, secrets: bool) -> Self {
        let items: Vec<Item> = saved
            .into_iter()
            .filter(|item| (save || item.pinned) && (secrets || !matches!(item.content, Content::Sealed(_))))
            .zip(1..)
            .map(|(item, id)| Item { id, ..item })
            .collect();
        let mut history = Self { next_id: items.len() as u64 + 1, items, keep };
        history.trim();
        history
    }

    /// Records a copy at the top. The same text copied again moves its entry up (keeping its id and pin);
    /// `same_secret` tells whether a sealed entry holds the same secret as a sealed `content`. Blank text is not
    /// recorded. Returns whether the history changed.
    pub fn add(&mut self, content: Content, copied: LocalTime, same_secret: impl Fn(&[u8]) -> bool) -> bool {
        if matches!(&content, Content::Plain(text) if text.trim().is_empty()) {
            return false;
        }
        let earlier = self.items.iter().position(|item| match (&item.content, &content) {
            (Content::Plain(old), Content::Plain(new)) => old == new,
            (Content::Sealed(old), Content::Sealed(_)) => same_secret(old),
            _ => false,
        });
        let (id, pinned) = match earlier {
            Some(index) => {
                let old = self.items.remove(index);
                (old.id, old.pinned)
            }
            None => {
                self.next_id += 1;
                (self.next_id - 1, false)
            }
        };
        self.items.insert(0, Item { id, content, pinned, copied });
        self.trim();
        true
    }

    /// Moves an entry to the top, as when Mochi put it back on the clipboard.
    pub fn touch(&mut self, id: u64, copied: LocalTime) -> bool {
        let Some(index) = self.index(id) else { return false };
        let mut item = self.items.remove(index);
        item.copied = copied;
        self.items.insert(0, item);
        true
    }

    /// Pins or unpins an entry; an unpinned entry past `keep` is forgotten.
    pub fn pin(&mut self, id: u64, pinned: bool) -> bool {
        match self.index(id) {
            Some(index) if self.items[index].pinned != pinned => {
                self.items[index].pinned = pinned;
                self.trim();
                true
            }
            _ => false,
        }
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let Some(index) = self.index(id) else { return false };
        self.items.remove(index);
        true
    }

    /// Forgets every entry that is not pinned.
    pub fn clear(&mut self) -> bool {
        let before = self.items.len();
        self.items.retain(|item| item.pinned);
        self.items.len() != before
    }

    pub fn get(&self, id: u64) -> Option<&Item> {
        self.index(id).map(|index| &self.items[index])
    }

    /// The entries as the Bits see them, newest first; secrets without their text.
    pub fn entries(&self) -> Vec<ClipEntry> {
        self.items
            .iter()
            .map(|item| ClipEntry {
                id: item.id,
                text: match &item.content {
                    Content::Plain(text) => text.clone(),
                    Content::Sealed(_) => String::new(),
                },
                secret: matches!(item.content, Content::Sealed(_)),
                pinned: item.pinned,
                copied: item.copied,
            })
            .collect()
    }

    /// The file's content (before encryption): every entry with `save`, else only the pins.
    pub fn saved(&self, save: bool) -> Vec<u8> {
        encode(self.items.iter().filter(|item| save || item.pinned))
    }

    fn index(&self, id: u64) -> Option<usize> {
        self.items.iter().position(|item| item.id == id)
    }

    fn trim(&mut self) {
        let mut unpinned = 0;
        let keep = self.keep;
        self.items.retain(|item| {
            if !item.pinned {
                unpinned += 1;
            }
            item.pinned || unpinned <= keep
        });
    }
}

const MAGIC: &[u8; 5] = b"MCLP\x01";
const PINNED: u8 = 1;
const SECRET: u8 = 2;

/// `MAGIC`, then per entry: flags (u8), local seconds since 1970 (i64), UTC offset in minutes (i16), content length
/// (u32) and content (UTF-8 text, or a secret's DPAPI bytes); numbers little-endian. Ids are not kept.
pub(crate) fn encode<'a>(items: impl Iterator<Item = &'a Item>) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    for item in items {
        let (flags, bytes) = match &item.content {
            Content::Plain(text) => (0, text.as_bytes()),
            Content::Sealed(sealed) => (SECRET, sealed.as_slice()),
        };
        out.push(flags | if item.pinned { PINNED } else { 0 });
        out.extend_from_slice(&item.copied.epoch_seconds().to_le_bytes());
        out.extend_from_slice(&item.copied.utc_offset_minutes.to_le_bytes());
        out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(bytes);
    }
    out
}

/// Reads `encode`'s form, newest first, with ids from 1; None for anything else.
pub(crate) fn decode(bytes: &[u8]) -> Option<Vec<Item>> {
    let mut rest = bytes.strip_prefix(MAGIC.as_slice())?;
    let mut take = |n: usize| {
        let (head, tail) = rest.split_at_checked(n)?;
        rest = tail;
        Some(head)
    };
    let mut items = Vec::new();
    while let Some(flags) = take(1) {
        let flags = flags[0];
        if flags & !(PINNED | SECRET) != 0 {
            return None;
        }
        let seconds = i64::from_le_bytes(take(8)?.try_into().ok()?);
        let offset = i16::from_le_bytes(take(2)?.try_into().ok()?);
        let length = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize;
        let bytes = take(length)?;
        let content = if flags & SECRET != 0 {
            Content::Sealed(bytes.to_vec())
        } else {
            Content::Plain(String::from_utf8(bytes.to_vec()).ok()?)
        };
        let copied = LocalTime { utc_offset_minutes: offset, ..LocalTime::from_epoch_seconds(seconds) };
        items.push(Item { id: items.len() as u64 + 1, content, pinned: flags & PINNED != 0, copied });
    }
    Some(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minute: u8) -> LocalTime {
        LocalTime { year: 2026, month: 12, day: 16, weekday: 3, hour: 9, minute, second: 0, utc_offset_minutes: 60 }
    }

    fn plain(text: &str) -> Content {
        Content::Plain(text.into())
    }

    fn texts(history: &History) -> Vec<String> {
        history.entries().into_iter().map(|e| if e.secret { "•".into() } else { e.text }).collect()
    }

    fn history(keep: usize, copies: &[&str]) -> History {
        let mut history = History::restore(keep, Vec::new(), false, false);
        for (minute, text) in copies.iter().enumerate() {
            history.add(plain(text), at(minute as u8), |_| false);
        }
        history
    }

    #[test]
    fn newest_first_and_repeats_move_up() {
        let mut h = history(10, &["a", "b", "c"]);
        assert_eq!(texts(&h), ["c", "b", "a"]);
        let id_of_a = h.entries()[2].id;
        assert!(h.add(plain("a"), at(30), |_| false));
        assert_eq!(texts(&h), ["a", "c", "b"]);
        assert_eq!((h.entries()[0].id, h.entries()[0].copied), (id_of_a, at(30)));
        assert!(!h.add(plain("  \n"), at(31), |_| false));
        assert_eq!(h.entries().len(), 3);
    }

    #[test]
    fn keeps_at_most_keep_unpinned_and_every_pin() {
        let mut h = history(2, &["a", "b"]);
        let a = h.entries()[1].id;
        assert!(h.pin(a, true));
        assert!(!h.pin(a, true));
        h.add(plain("c"), at(10), |_| false);
        h.add(plain("d"), at(11), |_| false);
        assert_eq!(texts(&h), ["d", "c", "a"]);
        // Copying a pinned entry again keeps it pinned.
        h.add(plain("a"), at(12), |_| false);
        assert_eq!((texts(&h), h.entries()[0].pinned), (vec!["a".into(), "d".into(), "c".into()], true));
        // Unpinning past `keep` forgets the oldest unpinned entry.
        assert!(h.pin(a, false));
        assert_eq!(texts(&h), ["a", "d"]);
    }

    #[test]
    fn pins_survive_clear() {
        let mut h = history(10, &["a", "b", "c"]);
        let b = h.entries()[1].id;
        h.pin(b, true);
        assert!(h.clear());
        assert_eq!(texts(&h), ["b"]);
        assert!(!h.clear());
        assert!(h.remove(b));
        assert!(!h.remove(b));
        assert!(h.entries().is_empty());
    }

    #[test]
    fn touch_moves_to_the_top() {
        let mut h = history(10, &["a", "b"]);
        let a = h.entries()[1].id;
        assert!(h.touch(a, at(40)));
        assert_eq!(texts(&h), ["a", "b"]);
        assert!(!h.touch(999, at(41)));
    }

    #[test]
    fn secrets_are_hidden_and_compared_by_their_owner() {
        let mut h = history(10, &["a"]);
        h.add(Content::Sealed(vec![1, 2]), at(5), |_| false);
        assert_eq!(
            h.entries()[0],
            ClipEntry { id: 2, text: String::new(), secret: true, pinned: false, copied: at(5) }
        );
        // Sealed bytes differ each time; the caller decides whether two hold the same secret.
        h.add(Content::Sealed(vec![3, 4]), at(6), |old| old == [1, 2]);
        assert_eq!(texts(&h), ["•", "a"]);
        assert_eq!(h.get(2).map(|i| &i.content), Some(&Content::Sealed(vec![3, 4])));
    }

    #[test]
    fn file_round_trip() {
        let mut h = history(10, &["first", "zweite ✓"]);
        h.add(Content::Sealed(vec![0, 255, 7]), at(9), |_| false);
        h.pin(1, true);
        let all = decode(&h.saved(true)).unwrap();
        let restored = History::restore(10, all.clone(), true, true);
        assert_eq!(
            restored.entries(),
            h.entries().into_iter().zip(1..).map(|(e, id)| ClipEntry { id, ..e }).collect::<Vec<_>>()
        );
        assert_eq!(all[2].copied, at(0));

        // Without `save` only pins are written; without secrets they are dropped when read back.
        let pins = decode(&h.saved(false)).unwrap();
        assert_eq!(pins.iter().map(|i| &i.content).collect::<Vec<_>>(), [&plain("first")]);
        assert_eq!(texts(&History::restore(10, all.clone(), true, false)), ["zweite ✓", "first"]);
        assert_eq!(texts(&History::restore(10, all.clone(), false, true)), ["first"]);
        assert_eq!(texts(&History::restore(1, all, true, true)), ["•", "first"]);
    }

    #[test]
    fn rejects_damaged_files() {
        let bytes = history(10, &["a"]).saved(true);
        assert!(decode(&bytes[..bytes.len() - 1]).is_none());
        assert!(decode(b"MCLP\x02").is_none());
        let mut flags = bytes.clone();
        flags[MAGIC.len()] = 8;
        assert!(decode(&flags).is_none());
        assert!(decode(MAGIC).unwrap().is_empty());
    }
}
