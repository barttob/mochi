//! What Pop's user picks, so the results they choose often, lately, or for what they typed rank higher.

use std::collections::HashMap;

/// How many results are remembered; the least valuable goes first.
const MOST_KEYS: usize = 400;
/// How many typed queries are remembered per result.
const MOST_QUERIES: usize = 8;
/// Picks count half as much after two weeks.
const HALF_LIFE: f64 = 14.0 * 86_400.0;
/// The most a result's picks add on their own.
const MOST_FROM_PICKS: f64 = 300.0;
/// What a typed query adds when it once led to the result: equal to it, or the start of it.
const SAME_QUERY: f64 = 300.0;
const QUERY_START: f64 = 200.0;

/// One remembered result.
#[derive(Clone, Debug, Default, PartialEq)]
struct Pick {
    count: u32,
    /// Unix seconds of the last pick.
    last: i64,
    /// What was typed before picking it (lower case, trimmed) and how often.
    queries: Vec<(String, u32)>,
}

impl Pick {
    /// Picks weighed by how recent the last one was.
    fn weight(&self, now: i64) -> f64 {
        let age = (now - self.last).max(0) as f64;
        f64::from(self.count) * 0.5f64.powf(age / HALF_LIFE)
    }
}

/// Results Pop's user picked, by result key, with what they typed to find them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picks {
    picks: HashMap<String, Pick>,
}

impl Picks {
    /// Reads `to_text`'s lines; lines it cannot read are skipped.
    pub fn parse(text: &str) -> Self {
        let picks = text.lines().filter_map(read_line).collect();
        Self { picks }
    }

    /// One line per result, `count\tlast_unix\tkey\tquery=n,query=n…`, with tabs, line breaks, commas, `=` and
    /// backslashes escaped. Sorted by key, so equal picks give equal text.
    pub fn to_text(&self) -> String {
        let mut keys: Vec<&String> = self.picks.keys().collect();
        keys.sort();
        let mut text = String::new();
        for key in keys {
            let pick = &self.picks[key];
            let queries: Vec<String> = pick.queries.iter().map(|(query, n)| format!("{}={n}", escape(query))).collect();
            text.push_str(&format!("{}\t{}\t{}\t{}\n", pick.count, pick.last, escape(key), queries.join(",")));
        }
        text
    }

    /// Remembers that `query` led to `key` at `now` (Unix seconds).
    pub fn record(&mut self, key: &str, query: &str, now: i64) {
        let query = query.trim().to_lowercase();
        let pick = self.picks.entry(key.to_string()).or_default();
        pick.count = pick.count.saturating_add(1);
        pick.last = pick.last.max(now);
        if !query.is_empty() {
            match pick.queries.iter_mut().find(|(known, _)| *known == query) {
                Some((_, n)) => *n = n.saturating_add(1),
                None => {
                    if pick.queries.len() >= MOST_QUERIES
                        && let Some(least) = (0..pick.queries.len()).min_by_key(|&i| pick.queries[i].1)
                    {
                        pick.queries.remove(least);
                    }
                    pick.queries.push((query, 1));
                }
            }
        }
        if self.picks.len() > MOST_KEYS {
            let least = self
                .picks
                .iter()
                .filter(|(other, _)| other.as_str() != key)
                .min_by(|a, b| a.1.weight(now).total_cmp(&b.1.weight(now)).then_with(|| b.0.cmp(a.0)))
                .map(|(other, _)| other.clone());
            if let Some(least) = least {
                self.picks.remove(&least);
            }
        }
    }

    /// Forgets a result; false when it was not remembered.
    pub fn forget(&mut self, key: &str) -> bool {
        self.picks.remove(key).is_some()
    }

    /// How much to add to `key`'s score for `query` at `now`, within 0..=600: up to 300 for how often and lately it
    /// was picked, and up to 300 more when the query equals (or starts) one that led to it. 0 when never picked.
    pub fn boost(&self, key: &str, query: &str, now: i64) -> u32 {
        let Some(pick) = self.picks.get(key) else { return 0 };
        let weight = pick.weight(now);
        let from_picks = MOST_FROM_PICKS * (1.0 - (-weight / 3.0).exp());
        let query = query.trim();
        let from_query = if query.is_empty() {
            0.0
        } else {
            // Compares case-insensitively without allocating for ASCII queries.
            let lowered;
            let query = if query.bytes().any(|b| b.is_ascii_uppercase()) || !query.is_ascii() {
                lowered = query.to_lowercase();
                lowered.as_str()
            } else {
                query
            };
            let best = pick
                .queries
                .iter()
                .map(|(known, _)| match known {
                    known if known == query => SAME_QUERY,
                    known if known.starts_with(query) => QUERY_START,
                    _ => 0.0,
                })
                .fold(0.0, f64::max);
            // A query that led here long ago counts for less, but never under half.
            best * (0.5 + 0.5 * 0.5f64.powf((now - pick.last).max(0) as f64 / HALF_LIFE))
        };
        (from_picks + from_query).round().clamp(0.0, 600.0) as u32
    }

    /// The `count` most valuable keys at `now` (picks weighed by recency), best first.
    pub fn top(&self, count: usize, now: i64) -> Vec<&str> {
        let mut ranked: Vec<(&String, f64)> = self.picks.iter().map(|(key, pick)| (key, pick.weight(now))).collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        ranked.into_iter().take(count).map(|(key, _)| key.as_str()).collect()
    }
}

fn read_line(line: &str) -> Option<(String, Pick)> {
    let mut fields = line.split('\t');
    let count = fields.next()?.parse().ok()?;
    let last = fields.next()?.parse().ok()?;
    let key = unescape(fields.next()?)?;
    let queries = match fields.next() {
        None | Some("") => Vec::new(),
        Some(list) => list
            .split(',')
            .map(|entry| {
                let (query, n) = entry.split_once('=')?;
                Some((unescape(query)?, n.parse().ok()?))
            })
            .collect::<Option<Vec<_>>>()?,
    };
    if fields.next().is_some() || key.is_empty() {
        return None;
    }
    Some((key, Pick { count, last, queries }))
}

/// Escapes so the text has no tabs, line breaks, commas or `=`: `\\`, `\t`, `\n`, `\r`, `\c` (comma), `\e` (`=`).
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            ',' => out.push_str("\\c"),
            '=' => out.push_str("\\e"),
            c => out.push(c),
        }
    }
    out
}

fn unescape(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        out.push(match chars.next()? {
            '\\' => '\\',
            't' => '\t',
            'n' => '\n',
            'r' => '\r',
            'c' => ',',
            'e' => '=',
            _ => return None,
        });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400;
    const NOW: i64 = 1_800_000_000;

    #[test]
    fn text_round_trips_awkward_keys() {
        let mut picks = Picks::default();
        picks.record("file:C:\\a,b=c\td\ne", " Odd, Query=1 ", NOW);
        picks.record("app:Microsoft.WindowsTerminal", "term", NOW - DAY);
        picks.record("app:Microsoft.WindowsTerminal", "term", NOW);
        picks.record("app:Microsoft.WindowsTerminal", "wt", NOW);
        let text = picks.to_text();
        assert_eq!(text.lines().count(), 2);
        assert!(text.contains("3\t1800000000\tapp:Microsoft.WindowsTerminal\tterm=2,wt=1\n"), "{text}");
        assert!(text.contains("\tfile:C:\\\\a\\cb\\ec\\td\\ne\todd\\c query\\e1=1\n"), "{text}");
        assert_eq!(Picks::parse(&text), picks);
        assert_eq!(Picks::parse(&text).to_text(), text);
    }

    #[test]
    fn unreadable_lines_are_skipped() {
        let text = "3\t100\tapp:a\tx=1\nbroken\n1\tsoon\tapp:b\t\n2\t5\tapp:c\tbad\\q=1\n1\t7\tapp:d\t\n";
        let picks = Picks::parse(text);
        assert_eq!(picks.top(10, 100), vec!["app:a", "app:d"]);
    }

    #[test]
    fn frequent_and_recent_picks_rank_first() {
        let mut picks = Picks::default();
        for _ in 0..5 {
            picks.record("app:old", "", NOW - 60 * DAY);
        }
        picks.record("app:once", "", NOW);
        picks.record("app:often", "", NOW - DAY);
        picks.record("app:often", "", NOW);
        assert_eq!(picks.top(3, NOW), vec!["app:often", "app:once", "app:old"]);
        assert_eq!(picks.top(1, NOW), vec!["app:often"]);
        assert!(picks.boost("app:often", "", NOW) > picks.boost("app:old", "", NOW));
        assert_eq!(picks.boost("app:never", "x", NOW), 0);
    }

    #[test]
    fn typed_queries_add_to_the_boost() {
        let mut picks = Picks::default();
        picks.record("app:code", "Code", NOW);
        let plain = picks.boost("app:code", "", NOW);
        let start = picks.boost("app:code", "co", NOW);
        let same = picks.boost("app:code", "CODE", NOW);
        let other = picks.boost("app:code", "word", NOW);
        assert!(same > start && start > plain && plain == other && plain > 0, "{same} {start} {plain}");
        for _ in 0..1000 {
            picks.record("app:code", "code", NOW);
        }
        assert!(picks.boost("app:code", "code", NOW) <= 600);
    }

    #[test]
    fn caps_keep_the_most_valuable() {
        let mut picks = Picks::default();
        picks.record("app:kept", "", NOW);
        picks.record("app:kept", "", NOW);
        for i in 0..MOST_KEYS as i64 {
            picks.record(&format!("app:{i}"), "", NOW - DAY * 30 + i);
        }
        assert_eq!(picks.picks.len(), MOST_KEYS);
        assert!(picks.picks.contains_key("app:kept"));
        assert!(!picks.picks.contains_key("app:0"));
        for i in 0..20 {
            picks.record("app:kept", &format!("query {i}"), NOW);
        }
        assert_eq!(picks.picks["app:kept"].queries.len(), MOST_QUERIES);
        assert!(picks.forget("app:kept"));
        assert!(!picks.forget("app:kept"));
    }
}
