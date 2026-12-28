//! Fuzzy matching for Pop: how well a typed query matches a name, as a score where higher is better.
//!
//! Scores fall in bands, so a better kind of match always beats a worse one; inside a band shorter texts win:
//!
//! | Score | Match |
//! | --- | --- |
//! | 1000 | the whole text (`code` → `Code`) |
//! | 900..=990 | the start of the text (`note` → `Notepad`) |
//! | 800..=890 | each query word starts a text word, in order (`vis stu` → `Visual Studio Code`) |
//! | 700..=790 | the starts of words, camelCase humps and digit runs (`vsc` → `Visual Studio Code`, `fz` → `FileZilla`) |
//! | 600..=690 | each query word starts a text word, in another order (`code vis` → `Visual Studio Code`) |
//! | 500..=590 | a part of the text, or each query word in order (`rome` → `Google Chrome`) |
//! | 400..=490 | each query word somewhere in the text, in another order |
//! | 100..=390 | the query's letters in order with gaps (`gcm` → `Google Chrome`), closer together scoring higher |
//!
//! Matching ignores case and common Latin accents (`cafe` matches `Café`).

use std::cell::RefCell;

/// Starts a word: the first letter or digit after white space or punctuation.
const WORD: u8 = 1;
/// Starts a part of a word for acronyms: a word, a capital after a small letter, or a run of digits or letters.
const PART: u8 = 2;

/// Reused between calls so that scoring allocates nothing once the buffers have grown.
#[derive(Default)]
struct Buffers {
    /// The query the fields below `starts` were made from: one is scored against thousands of texts in a row.
    typed: String,
    text: Vec<char>,
    starts: Vec<u8>,
    /// The query folded, its words joined by one space.
    query: Vec<char>,
    /// Each query word's range in `query`.
    words: Vec<(usize, usize)>,
    /// The query without its spaces, for acronyms and gappy matches.
    letters: Vec<char>,
    /// Which of a to z are in `letters`, a bit for each.
    a_to_z: u32,
    /// `letters` has characters beyond ASCII.
    beyond_ascii: bool,
}

/// The bit of an ASCII letter, whatever its case; none for other bytes.
fn letter_bit(byte: u8) -> u32 {
    let letter = (byte | 0x20).wrapping_sub(b'a');
    if letter < 26 { 1 << letter } else { 0 }
}

thread_local! {
    static BUFFERS: RefCell<Buffers> = RefCell::new(Buffers::default());
}

/// How well `query` matches `text`: higher is better, within 0..=1000 (see the bands above); None when it does not
/// match at all or the query is empty.
pub fn score(query: &str, text: &str) -> Option<u32> {
    BUFFERS.with(|buffers| buffers.borrow_mut().score(query, text))
}

/// A character for matching: lower case, with the accent taken off common Latin letters.
pub fn fold(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    let lower = c.to_lowercase().next().unwrap_or(c);
    match lower {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
        'ğ' => 'g',
        'ì'..='ï' | 'ī' | 'ı' => 'i',
        'ł' | 'ľ' => 'l',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ő' => 'o',
        'ř' => 'r',
        'ś' | 'š' | 'ş' => 's',
        'ť' => 't',
        'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        other => other,
    }
}

/// Points for being short inside a band: 90 for no extra characters, down to 0.
fn tie(extra: usize) -> u32 {
    90 - extra.min(90) as u32
}

impl Buffers {
    fn score(&mut self, query: &str, text: &str) -> Option<u32> {
        if self.typed != query {
            self.read_query(query);
        }
        if self.query.is_empty() || !self.may_match(text) {
            return None;
        }
        self.read_text(text);
        let (t, q) = (&self.text, &self.query);
        let extra = t.len().saturating_sub(q.len());
        if t == q {
            return Some(1000);
        }
        if t.starts_with(q) {
            return Some(900 + tie(extra));
        }
        let starts_word = |i: usize, word: &[char]| self.starts[i] & WORD != 0 && t[i..].starts_with(word);
        let mut from = 0;
        let in_order = self.words.iter().all(|&(a, b)| match (from..t.len()).find(|&i| starts_word(i, &q[a..b])) {
            Some(i) => {
                from = i + (b - a);
                true
            }
            None => false,
        });
        if in_order {
            return Some(800 + tie(extra));
        }
        if let Some(skipped) = self.acronym() {
            return Some(700 + tie(skipped * 10 + extra / 2));
        }
        let any_order =
            self.words.len() > 1 && self.words.iter().all(|&(a, b)| (0..t.len()).any(|i| starts_word(i, &q[a..b])));
        if any_order {
            return Some(600 + tie(extra));
        }
        if find(t, q, 0).is_some() {
            return Some(500 + tie(extra));
        }
        if self.words.len() > 1 {
            let mut from = 0;
            let in_order = self.words.iter().all(|&(a, b)| match find(t, &q[a..b], from) {
                Some(i) => {
                    from = i + (b - a);
                    true
                }
                None => false,
            });
            if in_order {
                return Some(500 + tie(extra));
            }
            if self.words.iter().all(|&(a, b)| find(t, &q[a..b], 0).is_some()) {
                return Some(400 + tie(extra));
            }
        }
        self.gappy()
    }

    fn read_query(&mut self, query: &str) {
        self.typed.clear();
        self.typed.push_str(query);
        self.query.clear();
        self.words.clear();
        self.letters.clear();
        for word in query.split_whitespace() {
            if !self.query.is_empty() {
                self.query.push(' ');
            }
            let start = self.query.len();
            self.query.extend(word.chars().map(fold));
            self.words.push((start, self.query.len()));
        }
        self.letters.extend(self.query.iter().filter(|c| **c != ' '));
        let bytes = self.letters.iter().filter_map(|&c| u8::try_from(c).ok()).filter(u8::is_ascii);
        self.a_to_z = bytes.fold(0, |bits, b| bits | letter_bit(b));
        self.beyond_ascii = self.letters.iter().any(|c| !c.is_ascii());
    }

    /// Whether `text` has every letter of the query, which all kinds of match need. Far cheaper than `read_text`,
    /// and most texts end here. Only says no to ASCII text, which folds to ASCII.
    fn may_match(&self, text: &str) -> bool {
        !text.is_ascii()
            || !self.beyond_ascii && self.a_to_z & !text.bytes().fold(0, |bits, b| bits | letter_bit(b)) == 0
    }

    fn read_text(&mut self, text: &str) {
        self.text.clear();
        self.starts.clear();
        let mut previous: Option<char> = None;
        for c in text.chars() {
            let mut flags = 0;
            if c.is_alphanumeric() {
                match previous {
                    Some(p) if p.is_alphanumeric() => {
                        let hump = p.is_lowercase() && c.is_uppercase();
                        let run = p.is_numeric() != c.is_numeric();
                        if hump || run {
                            flags = PART;
                        }
                    }
                    _ => flags = WORD | PART,
                }
            }
            self.text.push(fold(c));
            self.starts.push(flags);
            previous = Some(c);
        }
    }

    /// The query as the first letters of the text's parts, in order: how many parts were skipped.
    fn acronym(&self) -> Option<usize> {
        let q = &self.letters;
        if q.len() < 2 || self.words.len() > 1 {
            return None;
        }
        let (mut matched, mut skipped) = (0, 0);
        for (c, flags) in self.text.iter().zip(&self.starts) {
            if matched == q.len() {
                break;
            }
            if flags & PART != 0 {
                if *c == q[matched] {
                    matched += 1;
                } else {
                    skipped += 1;
                }
            }
        }
        (matched == q.len()).then_some(skipped)
    }

    /// The query's letters in order anywhere in the text, scored by how spread out they are.
    fn gappy(&self) -> Option<u32> {
        let (q, t) = (&self.letters, &self.text);
        let (mut matched, mut first, mut last, mut gaps, mut at_starts) = (0, 0, 0, 0, 0);
        for (i, c) in t.iter().enumerate() {
            if matched == q.len() {
                break;
            }
            if *c == q[matched] {
                if matched == 0 {
                    first = i;
                } else {
                    gaps += i - last - 1;
                }
                if self.starts[i] & PART != 0 {
                    at_starts += 1;
                }
                last = i;
                matched += 1;
            }
        }
        if matched < q.len() {
            return None;
        }
        let penalty = (gaps * 8 + first * 2 + t.len().saturating_sub(q.len())).saturating_sub(at_starts * 10);
        Some(100 + 290 - penalty.min(290) as u32)
    }
}

/// Where `needle` first appears in `haystack` at or after `from`.
fn find(haystack: &[char], needle: &[char], from: usize) -> Option<usize> {
    if needle.is_empty() || from + needle.len() > haystack.len() {
        return None;
    }
    haystack[from..].windows(needle.len()).position(|w| w == needle).map(|i| i + from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn band(query: &str, text: &str) -> u32 {
        score(query, text).unwrap_or_else(|| panic!("{query} should match {text}")) / 100 * 100
    }

    #[test]
    fn kinds_of_match_rank_in_bands() {
        assert_eq!(score("code", "Code"), Some(1000));
        assert_eq!(band("note", "Notepad"), 900);
        assert_eq!(band("vis stu", "Visual Studio Code"), 800);
        assert_eq!(band("chr", "Google Chrome"), 800);
        assert_eq!(band("vsc", "Visual Studio Code"), 700);
        assert_eq!(band("code vis", "Visual Studio Code"), 600);
        assert_eq!(band("rome", "Google Chrome"), 500);
        assert_eq!(band("ome goo", "Google Chrome"), 400);
        assert!((100..400).contains(&score("gcm", "Google Chrome").unwrap()));
        let ranked = [
            score("vscode", "VSCode"),
            score("vscode", "VSCode Insiders"),
            score("vis stu", "Visual Studio Code"),
            score("vsc", "Visual Studio Code"),
            score("studio visual", "Visual Studio Code"),
            score("dio", "Visual Studio Code"),
            score("vsdc", "Visual Studio Code"),
        ];
        assert!(ranked.windows(2).all(|pair| pair[0] > pair[1]), "{ranked:?}");
    }

    #[test]
    fn humps_and_digits_count_as_word_starts() {
        assert_eq!(band("fz", "FileZilla"), 700);
        assert_eq!(band("7z", "7-Zip File Manager"), 700);
        assert_eq!(band("ps7", "PowerShell 7"), 700);
    }

    #[test]
    fn shorter_texts_win_ties() {
        assert!(score("note", "Notepad") > score("note", "Notepad++"));
        assert!(score("term", "Windows Terminal") > score("term", "Windows Terminal Preview"));
    }

    #[test]
    fn case_and_accents_are_ignored() {
        assert_eq!(score("CAFE", "Café"), Some(1000));
        assert_eq!(band("zolw", "Żółw Mail"), 900);
        assert_eq!(band("Kraków", "krakow trams"), 900);
    }

    #[test]
    fn misses_and_empty_queries_give_none() {
        assert_eq!(score("", "Notepad"), None);
        assert_eq!(score("   ", "Notepad"), None);
        assert_eq!(score("xyz", "Google Chrome"), None);
        assert_eq!(score("chromes", "Chrome"), None);
        assert_eq!(score("a", ""), None);
        assert_eq!(score("żółw", "zlw"), None, "a letter is missing");
        assert_eq!(score("日", "Notepad"), None);
    }

    #[test]
    fn scores_stay_within_bounds() {
        for (query, text) in
            [("a", "a b c d e f g h i j k l m n o p q r s t u v w x y z"), ("az", "a".repeat(500).as_str())]
        {
            if let Some(score) = score(query, text) {
                assert!((100..=1000).contains(&score));
            }
        }
    }
}
