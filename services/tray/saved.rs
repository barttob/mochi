//! What the tray remembers between runs (`tray.txt`): the icons' order and rules, including icons not there now,
//! and whether the tray was handed back to Windows.

use mochi_core::events::TrayRule;

const HEADER: &str = "# Mochi's notification area icons, in order: `<always|active|never> <key>` per line.\n";
const WINDOWS_TRAY: &str = "windows-tray";
/// Icons remembered beyond this many lose the oldest that are not there and have the default rule.
const KEEP: usize = 256;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Saved {
    /// Every icon key seen, in the user's order, with its rule.
    pub(crate) order: Vec<(String, TrayRule)>,
    pub(crate) windows_tray: bool,
}

impl Saved {
    #[cfg(test)]
    pub(crate) fn rule(&self, key: &str) -> TrayRule {
        self.order.iter().find(|(known, _)| known == key).map(|(_, rule)| *rule).unwrap_or_default()
    }

    pub(crate) fn parse(text: &str) -> Self {
        let mut saved = Self::default();
        for line in text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')) {
            if line == WINDOWS_TRAY {
                saved.windows_tray = true;
                continue;
            }
            let Some((rule, key)) = line.split_once(' ') else { continue };
            let rule = match rule {
                "always" => TrayRule::Always,
                "active" => TrayRule::Active,
                "never" => TrayRule::Never,
                _ => continue,
            };
            if !key.is_empty() && !saved.order.iter().any(|(known, _)| known == key) {
                saved.order.push((key.to_owned(), rule));
            }
        }
        saved
    }

    pub(crate) fn text(&self) -> String {
        let mut text = String::from(HEADER);
        if self.windows_tray {
            text.push_str(WINDOWS_TRAY);
            text.push('\n');
        }
        for (key, rule) in &self.order {
            let rule = match rule {
                TrayRule::Always => "always",
                TrayRule::Active => "active",
                TrayRule::Never => "never",
            };
            text.push_str(rule);
            text.push(' ');
            text.push_str(key);
            text.push('\n');
        }
        text
    }

    /// Remembers a new icon at the end; false when it was known. `present` says which keys have an icon now.
    pub(crate) fn remember(&mut self, key: &str, present: impl Fn(&str) -> bool) -> bool {
        if self.order.iter().any(|(known, _)| known == key) {
            return false;
        }
        self.order.push((key.to_owned(), TrayRule::Never));
        while self.order.len() > KEEP {
            let Some(oldest) =
                self.order.iter().position(|(known, rule)| *rule == TrayRule::Never && known != key && !present(known))
            else {
                break;
            };
            self.order.remove(oldest);
        }
        true
    }

    /// False when the rule was already that.
    pub(crate) fn set_rule(&mut self, key: &str, rule: TrayRule) -> bool {
        match self.order.iter_mut().find(|(known, _)| known == key) {
            Some((_, known)) if *known == rule => false,
            Some((_, known)) => {
                *known = rule;
                true
            }
            None => {
                self.order.push((key.to_owned(), rule));
                true
            }
        }
    }

    /// Moves an icon to position `to` among the icons there now (`shown`), keeping the places of icons not there;
    /// false when nothing moved.
    pub(crate) fn move_to(&mut self, key: &str, to: usize, shown: impl Fn(&str) -> bool) -> bool {
        let Some(from) = self.order.iter().position(|(known, _)| known == key) else { return false };
        let entry = self.order.remove(from);
        let visible: Vec<usize> = (0..self.order.len()).filter(|&i| shown(&self.order[i].0)).collect();
        let at = match visible.get(to) {
            Some(&i) => i,
            // Past the end: right after the last icon shown, or where it was when none is.
            None => visible.last().map_or(from.min(self.order.len()), |&i| i + 1),
        };
        self.order.insert(at, entry);
        at != from
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(saved: &Saved) -> Vec<&str> {
        saved.order.iter().map(|(key, _)| key.as_str()).collect()
    }

    #[test]
    fn round_trips_rules_order_and_the_windows_tray() {
        let mut saved = Saved::default();
        saved.remember("{7C0B2B9E-1D9A-4C5B-8F00-0123456789AB}", |_| true);
        saved.remember(r"c:\program files\discord\discord.exe|1", |_| true);
        saved.remember(r"c:\steam\steam.exe|0", |_| true);
        assert!(saved.set_rule(r"c:\program files\discord\discord.exe|1", TrayRule::Always));
        assert!(saved.set_rule(r"c:\steam\steam.exe|0", TrayRule::Active));
        saved.windows_tray = true;

        let read = Saved::parse(&saved.text());
        assert_eq!(read, saved);
        assert_eq!(read.rule(r"c:\program files\discord\discord.exe|1"), TrayRule::Always);
        assert_eq!(read.rule("{7C0B2B9E-1D9A-4C5B-8F00-0123456789AB}"), TrayRule::Never);
        assert_eq!(read.rule("unknown"), TrayRule::Never);
        assert!(!Saved::parse(&Saved::default().text()).windows_tray);
    }

    #[test]
    fn skips_lines_it_does_not_know() {
        let saved = Saved::parse("# note\nsometimes a|1\nalways \nalways a|1\nnever a|1\n\nnever b|2\n");
        assert_eq!(saved.order, vec![("a|1".to_owned(), TrayRule::Always), ("b|2".to_owned(), TrayRule::Never)]);
    }

    #[test]
    fn new_icons_go_last_and_known_ones_keep_their_place() {
        let mut saved = Saved::parse("always a|1\nnever gone|1\nactive b|1\n");
        assert!(!saved.remember("b|1", |_| true));
        assert!(saved.remember("c|1", |_| true));
        assert_eq!(keys(&saved), ["a|1", "gone|1", "b|1", "c|1"]);
        assert_eq!(saved.rule("c|1"), TrayRule::Never);
    }

    #[test]
    fn moves_among_the_icons_shown_and_keeps_the_absent_in_place() {
        // gone|1 has no icon now: the user sees a, b, c.
        let mut saved = Saved::parse("never a|1\nnever gone|1\nnever b|1\nnever c|1\n");
        let shown = |key: &str| key != "gone|1";
        assert!(saved.move_to("c|1", 0, shown));
        assert_eq!(keys(&saved), ["c|1", "a|1", "gone|1", "b|1"]);
        assert!(saved.move_to("c|1", 2, shown));
        assert_eq!(keys(&saved), ["a|1", "gone|1", "b|1", "c|1"]);
        assert!(!saved.move_to("c|1", 9, shown), "already last");
        assert!(saved.move_to("a|1", 1, shown));
        assert_eq!(keys(&saved), ["gone|1", "b|1", "a|1", "c|1"]);
        assert!(!saved.move_to("unknown", 0, shown));
    }

    #[test]
    fn forgets_the_oldest_absent_icons_beyond_the_limit() {
        let mut saved = Saved::default();
        saved.set_rule("kept|1", TrayRule::Always);
        for i in 0..KEEP + 10 {
            saved.remember(&format!("app|{i}"), |key| key == "app|0");
        }
        assert_eq!(saved.order.len(), KEEP);
        assert_eq!(saved.rule("kept|1"), TrayRule::Always);
        assert!(keys(&saved).contains(&"app|0"), "an icon there now stays");
        assert!(!keys(&saved).contains(&"app|1"));
    }
}
