//! Pings' history rules (Windows' list merged in, ids kept, at most `keep` gone ones) and its files, without Windows.

use mochi_core::events::{Ping, PingRule};
use mochi_core::pings::login_code;
use mochi_core::time::LocalTime;
use mochi_windows::notifications::Toast;

/// A ping with what matches it to Windows' notification across reads and runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub ping: Ping,
    /// Windows' id; ids are reused, so the app and the arrival time come into the match too.
    pub windows_id: u32,
    /// When it arrived, in seconds since 1970-01-01 UTC.
    pub utc: i64,
}

impl Item {
    fn is(&self, toast: &Toast) -> bool {
        self.windows_id == toast.id && self.utc == toast.created && self.ping.app == toast.app
    }
}

/// The pings, newest first: every one still in Windows' notification centre and at most `keep` gone ones.
#[derive(Debug)]
pub(crate) struct History {
    items: Vec<Item>,
    keep: usize,
    next_id: u64,
}

impl History {
    /// A history of what was saved, none of it current until Windows' list says so, ids from 1.
    pub fn restore(keep: usize, saved: Vec<Item>) -> Self {
        let mut items = saved;
        for (item, id) in items.iter_mut().zip(1..) {
            item.ping.id = id;
            item.ping.current = false;
        }
        // Saved current pings don't count towards `keep`. Only the first merge (or refusal) can tell which
        // those are, so trimming here would evict real history on every restart.
        Self { next_id: items.len() as u64 + 1, items, keep }
    }

    /// Takes in Windows' current list: new toasts become pings with new ids, ones already known keep theirs (and
    /// take any new text), and current pings missing from the list are no longer current. `now` gives arrival
    /// times their UTC offset. Returns whether anything changed.
    pub fn merge(&mut self, mut toasts: Vec<Toast>, now: LocalTime) -> bool {
        if toasts.is_empty() {
            return self.clear();
        }
        // Oldest first, so ids grow with arrival.
        toasts.sort_by_key(|toast| (toast.created, toast.id));
        let mut seen = vec![false; self.items.len()];
        let mut changed = false;
        for toast in toasts {
            let known = self.items.iter().position(|item| item.is(&toast));
            let Toast { id, app, app_name, title, body, created } = toast;
            if let Some(index) = known {
                // A duplicate in Windows' list can match a ping added by this merge, past the end of `seen`.
                if let Some(seen) = seen.get_mut(index) {
                    *seen = true;
                }
                let ping = &mut self.items[index].ping;
                if !ping.current || ping.title != title || ping.body != body || ping.app_name != app_name {
                    ping.code = code(&title, &body);
                    (ping.app_name, ping.title, ping.body, ping.current) = (app_name, title, body, true);
                    changed = true;
                }
                continue;
            }
            let code = code(&title, &body);
            let ping = Ping {
                id: self.next_id,
                app,
                app_name,
                title,
                body,
                arrived: now.local_of_utc(created),
                current: true,
                code,
            };
            self.next_id += 1;
            self.items.push(Item { ping, windows_id: id, utc: created });
            changed = true;
        }
        for (item, _) in self.items.iter_mut().zip(&seen).filter(|(item, seen)| item.ping.current && !**seen) {
            item.ping.current = false;
            changed = true;
        }
        if changed {
            // Different apps can reuse a Windows id in the same second. Put new arrivals first so
            // the stable sort keeps that order, including after saving and restoring the list.
            self.items.rotate_left(seen.len());
            self.tidy();
        }
        changed
    }

    /// Marks a ping gone; returns its Windows id when it was current.
    pub fn dismiss(&mut self, id: u64) -> Option<u32> {
        let item = self.items.iter_mut().find(|item| item.ping.id == id && item.ping.current)?;
        item.ping.current = false;
        let windows_id = item.windows_id;
        self.tidy();
        Some(windows_id)
    }

    /// Windows' ids of the current pings.
    pub fn current(&self) -> Vec<u32> {
        self.items.iter().filter(|item| item.ping.current).map(|item| item.windows_id).collect()
    }

    /// Marks every ping gone.
    pub fn clear(&mut self) -> bool {
        // This can be the first report after restore, when every entry is already marked gone.
        let mut changed = self.items.len() > self.keep;
        for item in self.items.iter_mut().filter(|item| item.ping.current) {
            item.ping.current = false;
            changed = true;
        }
        if changed {
            self.tidy();
        }
        changed
    }

    /// Forgets a ping; returns it so the caller can take a current one out of Windows too.
    pub fn forget(&mut self, id: u64) -> Option<Item> {
        let index = self.items.iter().position(|item| item.ping.id == id)?;
        Some(self.items.remove(index))
    }

    /// Forgets every ping that is no longer current.
    pub fn forget_history(&mut self) -> bool {
        let before = self.items.len();
        self.items.retain(|item| item.ping.current);
        self.items.len() != before
    }

    /// The pings as the Bits see them, newest first.
    pub fn pings(&self) -> Vec<Ping> {
        self.items.iter().map(|item| item.ping.clone()).collect()
    }

    /// The name of an app as its newest ping gives it.
    pub fn app_name(&self, app: &str) -> Option<&str> {
        self.items.iter().find(|item| item.ping.app == app).map(|item| item.ping.app_name.as_str())
    }

    /// The file's content (before encryption).
    pub fn saved(&self) -> Vec<u8> {
        encode(&self.items)
    }

    /// Newest first (break ties by Windows' id, which survives a restart), then at most `keep` gone pings.
    fn tidy(&mut self) {
        self.items.sort_by_key(|item| std::cmp::Reverse((item.utc, item.windows_id)));
        let mut gone = 0;
        let keep = self.keep;
        self.items.retain(|item| {
            if !item.ping.current {
                gone += 1;
            }
            item.ping.current || gone <= keep
        });
    }
}

fn code(title: &str, body: &str) -> Option<String> {
    login_code(&format!("{title}\n{body}"))
}

const MAGIC: &[u8; 5] = b"MPNG\x01";

/// `MAGIC`, then per ping: Windows' id (u32), UTC seconds since 1970 (i64), UTC offset in minutes (i16), then the
/// AppUserModelID, app name, title and body, each as a length (u32) and UTF-8; numbers little-endian. Ids, codes
/// and whether a ping is current are not kept.
pub(crate) fn encode(items: &[Item]) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    for item in items {
        out.extend_from_slice(&item.windows_id.to_le_bytes());
        out.extend_from_slice(&item.utc.to_le_bytes());
        out.extend_from_slice(&item.ping.arrived.utc_offset_minutes.to_le_bytes());
        for text in [&item.ping.app, &item.ping.app_name, &item.ping.title, &item.ping.body] {
            out.extend_from_slice(&(text.len() as u32).to_le_bytes());
            out.extend_from_slice(text.as_bytes());
        }
    }
    out
}

/// Reads `encode`'s form, in file order, with ids from 1 and codes found again; None for anything else.
pub(crate) fn decode(bytes: &[u8]) -> Option<Vec<Item>> {
    let mut rest = bytes.strip_prefix(MAGIC.as_slice())?;
    let mut take = |n: usize| {
        let (head, tail) = rest.split_at_checked(n)?;
        rest = tail;
        Some(head)
    };
    let mut items = Vec::new();
    while let Some(windows_id) = take(4) {
        let windows_id = u32::from_le_bytes(windows_id.try_into().ok()?);
        let utc = i64::from_le_bytes(take(8)?.try_into().ok()?);
        let offset = i16::from_le_bytes(take(2)?.try_into().ok()?);
        let mut text = || {
            let length = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize;
            String::from_utf8(take(length)?.to_vec()).ok()
        };
        let (app, app_name, title, body) = (text()?, text()?, text()?, text()?);
        let local = utc.checked_add(i64::from(offset) * 60)?;
        let arrived = LocalTime { utc_offset_minutes: offset, ..LocalTime::from_epoch_seconds(local) };
        let code = code(&title, &body);
        let id = items.len() as u64 + 1;
        let ping = Ping { id, app, app_name, title, body, arrived, current: false, code };
        items.push(Item { ping, windows_id, utc });
    }
    // A partial Windows id (one to three trailing bytes) is not a clean end of file.
    rest.is_empty().then_some(items)
}

/// The rules the user gave apps other than `Show`, in the order they were first given.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Rules(Vec<(String, String, PingRule)>);

impl Rules {
    /// Reads `pings.txt`: per line the rule's name, the AppUserModelID and the app's name, split by tabs. Lines
    /// that do not read (or say `show`) are skipped.
    pub fn parse(text: &str) -> Self {
        let mut rules = Self::default();
        for line in text.lines() {
            let mut parts = line.splitn(3, '\t');
            if let (Some(rule), Some(app), name) = (parts.next(), parts.next(), parts.next())
                && let Some(rule) = PingRule::parse(rule.trim())
                && !app.is_empty()
            {
                rules.set(app, name.unwrap_or_default(), rule);
            }
        }
        rules
    }

    /// `parse`'s form.
    pub fn text(&self) -> String {
        let clean = |text: &str| text.replace(['\t', '\r', '\n'], " ");
        self.0.iter().map(|(app, name, rule)| format!("{}\t{}\t{}\n", rule.name(), clean(app), clean(name))).collect()
    }

    /// Gives `app` a rule; `Show` takes its rule away. Returns whether the rules changed.
    pub fn set(&mut self, app: &str, name: &str, rule: PingRule) -> bool {
        let index = self.0.iter().position(|(known, ..)| known == app);
        match (index, rule) {
            (None, PingRule::Show) => false,
            (Some(index), PingRule::Show) => {
                self.0.remove(index);
                true
            }
            (Some(index), _) if self.0[index].2 == rule => false,
            (Some(index), _) => {
                self.0[index].2 = rule;
                true
            }
            (None, _) => {
                self.0.push((app.to_string(), name.to_string(), rule));
                true
            }
        }
    }

    /// The name kept with an app's rule.
    pub fn name(&self, app: &str) -> Option<&str> {
        self.0.iter().find(|(known, ..)| known == app).map(|(_, name, _)| name.as_str())
    }

    pub fn list(&self) -> &[(String, String, PingRule)] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: LocalTime = LocalTime {
        year: 2026,
        month: 12,
        day: 19,
        weekday: 6,
        hour: 10,
        minute: 0,
        second: 0,
        utc_offset_minutes: 60,
    };
    /// 2026-12-19 09:00 UTC.
    const BASE: i64 = 1_797_670_800;

    fn toast(id: u32, app: &str, minute: i64, title: &str, body: &str) -> Toast {
        Toast {
            id,
            app: app.into(),
            app_name: app.to_uppercase(),
            title: title.into(),
            body: body.into(),
            created: BASE + minute * 60,
        }
    }

    /// Each ping as (id, title, current).
    fn seen(history: &History) -> Vec<(u64, String, bool)> {
        history.pings().into_iter().map(|p| (p.id, p.title, p.current)).collect()
    }

    fn row(id: u64, title: &str, current: bool) -> (u64, String, bool) {
        (id, title.into(), current)
    }

    #[test]
    fn merge_adds_keeps_ids_and_retires() {
        let mut h = History::restore(10, Vec::new());
        assert!(h.merge(vec![toast(7, "mail", 2, "b", ""), toast(3, "chat", 1, "a", "")], NOW));
        // Newest first; ids follow arrival.
        assert_eq!(seen(&h), [row(2, "b", true), row(1, "a", true)]);
        assert_eq!(h.pings()[1].arrived, LocalTime { hour: 10, minute: 1, ..NOW });
        assert_eq!(h.pings()[0].app_name, "MAIL");

        // The same list changes nothing.
        assert!(!h.merge(vec![toast(3, "chat", 1, "a", ""), toast(7, "mail", 2, "b", "")], NOW));

        // A gone one stays as history; a new one gets a new id; an updated one keeps its id and takes the text.
        assert!(h.merge(vec![toast(3, "chat", 1, "a2", ""), toast(9, "chat", 5, "c", "")], NOW));
        assert_eq!(seen(&h), [row(3, "c", true), row(2, "b", false), row(1, "a2", true)]);

        // Windows reuses ids: the same id from another app or time is a new ping.
        assert!(h.merge(vec![toast(3, "mail", 1, "x", ""), toast(9, "chat", 6, "y", "")], NOW));
        assert_eq!(
            seen(&h),
            [row(5, "y", true), row(3, "c", false), row(2, "b", false), row(4, "x", true), row(1, "a2", false)]
        );
        let saved = h.saved();
        let mut restored = History::restore(10, decode(&saved).unwrap());
        restored.merge(vec![toast(3, "mail", 1, "x", ""), toast(9, "chat", 6, "y", "")], NOW);
        assert_eq!(restored.saved(), saved);
    }

    #[test]
    fn keeps_at_most_keep_gone_ones() {
        let mut h = History::restore(1, Vec::new());
        h.merge((1..=3).map(|i| toast(i, "app", i64::from(i), &format!("t{i}"), "")).collect(), NOW);
        assert_eq!(seen(&h).len(), 3);
        // Two go: only the newer is kept.
        h.merge(vec![toast(1, "app", 1, "t1", "")], NOW);
        assert_eq!(seen(&h), [row(3, "t3", false), row(1, "t1", true)]);
        assert_eq!(h.dismiss(1), Some(1));
        assert_eq!(h.dismiss(1), None);
        assert_eq!(seen(&h), [row(3, "t3", false)]);

        let mut none = History::restore(0, Vec::new());
        none.merge(vec![toast(1, "app", 1, "t1", "")], NOW);
        assert!(!none.current().is_empty());
        assert!(none.clear());
        assert!(none.current().is_empty());
        assert!(!none.clear());
        assert!(none.pings().is_empty());
    }

    #[test]
    fn finds_login_codes() {
        let mut h = History::restore(10, Vec::new());
        h.merge(
            vec![
                toast(1, "bank", 1, "Your verification code", "Use 482913 to sign in."),
                toast(2, "chat", 2, "Hi", "See you at 10:30"),
            ],
            NOW,
        );
        assert_eq!(h.pings().iter().map(|p| p.code.as_deref()).collect::<Vec<_>>(), [None, Some("482913")]);
        // New text means a new look for a code.
        h.merge(
            vec![
                toast(1, "bank", 1, "Your verification code", "Use 777111 to sign in."),
                toast(2, "chat", 2, "Hi", ""),
            ],
            NOW,
        );
        assert_eq!(h.pings()[1].code.as_deref(), Some("777111"));
    }

    #[test]
    fn forget_and_forget_history() {
        let mut h = History::restore(10, Vec::new());
        h.merge(vec![toast(1, "a", 1, "one", ""), toast(2, "a", 2, "two", ""), toast(3, "b", 3, "three", "")], NOW);
        h.merge(vec![toast(1, "a", 1, "one", ""), toast(2, "a", 2, "two", "")], NOW);
        let forgotten = h.forget(2).unwrap();
        assert_eq!((forgotten.windows_id, forgotten.ping.current), (2, true));
        assert!(h.forget(2).is_none());
        assert!(h.forget_history());
        assert!(!h.forget_history());
        assert_eq!(seen(&h), [row(1, "one", true)]);
        assert_eq!(h.app_name("a"), Some("A"));
        assert_eq!(h.app_name("b"), None);
    }

    #[test]
    fn file_round_trip_matches_across_runs() {
        let mut h = History::restore(10, Vec::new());
        h.merge(vec![toast(1, "a", 1, "one", "Code: 5512 to log in"), toast(2, "b", 2, "zwei ✓", "x\ny")], NOW);
        h.merge(vec![toast(2, "b", 2, "zwei ✓", "x\ny")], NOW);
        let saved = decode(&h.saved()).unwrap();
        let restored = History::restore(10, saved);
        let expected: Vec<Ping> =
            h.pings().into_iter().zip(1..).map(|(p, id)| Ping { id, current: false, ..p }).collect();
        assert_eq!(restored.pings(), expected);
        assert_eq!(restored.pings()[1].code.as_deref(), Some("5512"));

        // The next run sees the one still in Windows as the same ping, not a new one.
        let mut next = restored;
        assert!(next.merge(vec![toast(2, "b", 2, "zwei ✓", "x\ny")], NOW));
        assert_eq!(seen(&next), [row(1, "zwei ✓", true), row(2, "one", false)]);
    }

    #[test]
    fn only_gone_notifications_use_history_slots_on_restart() {
        let mut original = History::restore(1, Vec::new());
        let live = || vec![toast(2, "app", 2, "two", ""), toast(3, "app", 2, "three", "")];
        original.merge(vec![toast(1, "app", 1, "old", "")], NOW);
        original.merge(live(), NOW);
        let saved = original.saved();
        let mut restored = History::restore(1, decode(&saved).unwrap());
        assert!(restored.merge(live(), NOW));
        assert_eq!(seen(&restored), [row(1, "three", true), row(2, "two", true), row(3, "old", false)]);
        assert_eq!(restored.saved(), saved);

        let mut offline = History::restore(1, decode(&saved).unwrap());
        assert!(offline.merge(Vec::new(), NOW));
        assert_eq!(seen(&offline), [row(1, "three", false)]);
    }

    #[test]
    fn rejects_damaged_files() {
        let mut h = History::restore(10, Vec::new());
        h.merge(vec![toast(1, "a", 1, "one", "")], NOW);
        let bytes = h.saved();
        assert!(decode(&bytes[..bytes.len() - 1]).is_none());
        assert!(decode(&[bytes.as_slice(), &[1, 2, 3]].concat()).is_none());
        assert!(decode(b"MPNG\x02").is_none());
        assert!(decode(b"MCLP\x01").is_none());
        assert!(decode(MAGIC).unwrap().is_empty());
    }

    #[test]
    fn rules_file() {
        let mut rules = Rules::parse(
            "quiet\tMicrosoft.Outlook_8wekyb3d8bbwe!App\tOutlook\nshow\tx\tX\nloud\ty\tY\n\nhide\tC:\\Tools\\My App.exe\tMy App\n",
        );
        assert_eq!(
            rules.list(),
            [
                ("Microsoft.Outlook_8wekyb3d8bbwe!App".to_string(), "Outlook".to_string(), PingRule::Quiet),
                ("C:\\Tools\\My App.exe".to_string(), "My App".to_string(), PingRule::Hide),
            ]
        );
        assert!(!rules.set("x", "X", PingRule::Show));
        assert!(!rules.set("C:\\Tools\\My App.exe", "My App", PingRule::Hide));
        assert!(rules.set("C:\\Tools\\My App.exe", "My App", PingRule::Quiet));
        assert!(rules.set("Microsoft.Outlook_8wekyb3d8bbwe!App", "", PingRule::Show));
        assert!(rules.set("chat", "Chat\twith tab", PingRule::Hide));
        assert_eq!(rules.name("chat"), Some("Chat\twith tab"));
        assert_eq!(rules.text(), "quiet\tC:\\Tools\\My App.exe\tMy App\nhide\tchat\tChat with tab\n");
        assert_eq!(Rules::parse(&rules.text()).text(), rules.text());
        assert_eq!(Rules::parse(""), Rules::default());
    }
}
