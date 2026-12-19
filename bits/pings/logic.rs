//! Which notifications the Pings Bit shows, grouped by app, when it keeps quiet, and how times read.

use std::collections::HashSet;

use mochi_core::events::{Ping, PingRule};
use mochi_core::pings::QuietHours;
use mochi_core::time::LocalTime;

/// Most notifications an app's group shows before `N more`, unless expanded.
pub const GROUP_ROWS: usize = 3;
/// Most rows the history shows: as many as fit the open Blob without scrolling.
pub const MAX_ROWS: usize = 10;

/// Why Pings keeps quiet: no peeks, and a crossed-out bell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quiet {
    /// Do not disturb, switched on in the open look.
    Manual,
    /// Inside `quiet_hours`.
    Hours,
    /// A focus session's focus phase.
    Focus,
}

impl Quiet {
    pub fn words(self) -> &'static str {
        match self {
            Quiet::Manual => "Do not disturb is on",
            Quiet::Hours => "Quiet hours",
            Quiet::Focus => "Focus session",
        }
    }
}

/// What makes Pings quiet now, if anything; the manual switch first.
pub fn quiet(manual: bool, hours: Option<QuietHours>, now: Option<&LocalTime>, focus: bool) -> Option<Quiet> {
    if manual {
        Some(Quiet::Manual)
    } else if hours.zip(now).is_some_and(|(hours, now)| hours.contains(now.hour, now.minute)) {
        Some(Quiet::Hours)
    } else if focus {
        Some(Quiet::Focus)
    } else {
        None
    }
}

/// The rule for `app`; apps without one show.
pub fn rule(rules: &[(String, String, PingRule)], app: &str) -> PingRule {
    rules.iter().find(|(a, ..)| a == app).map_or(PingRule::Show, |(.., rule)| *rule)
}

/// Whether `ping` mentions `search` (lower case, trimmed) in its app's name, its title or its text.
fn matches(ping: &Ping, search: &str) -> bool {
    search.is_empty()
        || [&ping.app_name, &ping.title, &ping.body].iter().any(|text| text.to_lowercase().contains(search))
}

/// One app's notifications still in Windows' notification centre, newest first.
#[derive(Debug, PartialEq)]
pub struct Group<'a> {
    pub app: &'a str,
    pub app_name: &'a str,
    pub rule: PingRule,
    pub pings: Vec<&'a Ping>,
}

/// The current notifications matching `search`, by app (hidden apps left out), the app with the newest first.
/// `pings` comes newest first.
pub fn groups<'a>(pings: &'a [Ping], rules: &[(String, String, PingRule)], search: &str) -> Vec<Group<'a>> {
    let search = search.trim().to_lowercase();
    let mut groups: Vec<Group> = Vec::new();
    for ping in pings.iter().filter(|p| p.current && matches(p, &search)) {
        match groups.iter_mut().find(|g| g.app == ping.app) {
            Some(group) => group.pings.push(ping),
            None => {
                let rule = rule(rules, &ping.app);
                if rule != PingRule::Hide {
                    groups.push(Group { app: &ping.app, app_name: &ping.app_name, rule, pings: vec![ping] });
                }
            }
        }
    }
    groups
}

/// The past notifications matching `search` (hidden apps left out), newest first, at most `MAX_ROWS`; and how many
/// more match.
pub fn history<'a>(pings: &'a [Ping], rules: &[(String, String, PingRule)], search: &str) -> (Vec<&'a Ping>, usize) {
    let search = search.trim().to_lowercase();
    let mut shown: Vec<&Ping> =
        pings.iter().filter(|p| !p.current && matches(p, &search) && rule(rules, &p.app) != PingRule::Hide).collect();
    let more = shown.len().saturating_sub(MAX_ROWS);
    shown.truncate(MAX_ROWS);
    (shown, more)
}

/// How many notifications in Windows' notification centre the Bar's bell counts: those of apps not hidden.
pub fn count(pings: &[Ping], rules: &[(String, String, PingRule)]) -> usize {
    pings.iter().filter(|p| p.current && rule(rules, &p.app) != PingRule::Hide).count()
}

/// The newest notification among those not `seen` before that may peek: in Windows' notification centre, from an
/// app that shows. Every id in `pings` counts as seen afterwards.
pub fn arrival<'a>(
    seen: &mut HashSet<u64>,
    pings: &'a [Ping],
    rules: &[(String, String, PingRule)],
) -> Option<&'a Ping> {
    let fresh = pings.iter().find(|p| !seen.contains(&p.id) && p.current && rule(rules, &p.app) == PingRule::Show);
    seen.clear();
    seen.extend(pings.iter().map(|p| p.id));
    fresh
}

/// `HH:mm` on the day of `now`, else `17 Dec HH:mm`; `months` are the locale's short month names.
pub fn when(at: &LocalTime, now: Option<&LocalTime>, months: &[String; 12]) -> String {
    let time = format!("{:02}:{:02}", at.hour, at.minute);
    let today = now.is_none_or(|now| (now.year, now.month, now.day) == (at.year, at.month, at.day));
    if today {
        return time;
    }
    let month = months.get(usize::from(at.month).wrapping_sub(1)).map_or("", String::as_str);
    format!("{} {month} {time}", at.day)
}

/// What an app is called in the looks; Windows names some senders not at all.
pub fn app_name(name: &str) -> &str {
    if name.trim().is_empty() { "Other" } else { name }
}

/// The first line of `text` that is not blank, trimmed.
pub fn first_line(text: &str) -> &str {
    text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ping(id: u64, app: &str, title: &str, current: bool) -> Ping {
        Ping {
            id,
            app: app.into(),
            app_name: app.to_uppercase(),
            title: title.into(),
            body: format!("{title} text"),
            arrived: LocalTime::default(),
            current,
            code: None,
        }
    }

    fn rules(list: &[(&str, PingRule)]) -> Vec<(String, String, PingRule)> {
        list.iter().map(|(app, rule)| (app.to_string(), app.to_uppercase(), *rule)).collect()
    }

    #[test]
    fn groups_by_app_newest_first_without_hidden_apps() {
        let pings = [
            ping(6, "mail", "Invoice", true),
            ping(5, "chat", "Ana: lunch?", true),
            ping(4, "mail", "Weekly report", true),
            ping(3, "news", "Headline", true),
            ping(2, "chat", "Old message", false),
        ];
        let rules = rules(&[("news", PingRule::Hide), ("chat", PingRule::Quiet)]);
        let groups = groups(&pings, &rules, "");
        let shape: Vec<(&str, PingRule, Vec<u64>)> =
            groups.iter().map(|g| (g.app, g.rule, g.pings.iter().map(|p| p.id).collect())).collect();
        assert_eq!(shape, [("mail", PingRule::Show, vec![6, 4]), ("chat", PingRule::Quiet, vec![5])]);
        assert_eq!(groups[0].app_name, "MAIL");
        let found = super::groups(&pings, &rules, " LUNCH ");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].pings[0].id, 5);
        // The app's name matches too.
        assert_eq!(super::groups(&pings, &rules, "mai").len(), 1);
        assert_eq!(count(&pings, &rules), 3);
    }

    #[test]
    fn history_is_the_past_without_hidden_apps() {
        let mut pings: Vec<Ping> = (1..=14).rev().map(|id| ping(id, "mail", &format!("m{id}"), false)).collect();
        pings.insert(0, ping(20, "mail", "now", true));
        pings.push(ping(0, "news", "hidden", false));
        let rules = rules(&[("news", PingRule::Hide)]);
        let (rows, more) = history(&pings, &rules, "");
        assert_eq!(rows.iter().map(|p| p.id).collect::<Vec<_>>(), (5..=14).rev().collect::<Vec<_>>());
        assert_eq!(more, 4);
        assert_eq!(history(&pings, &rules, "m1").0.iter().map(|p| p.id).collect::<Vec<_>>(), [14, 13, 12, 11, 10, 1]);
        assert!(history(&pings, &rules, "hidden").0.is_empty());
    }

    #[test]
    fn only_new_current_pings_of_showing_apps_arrive() {
        let rules = rules(&[("chat", PingRule::Quiet)]);
        let mut seen = HashSet::new();
        let first = [ping(1, "mail", "a", true)];
        // The first state is what was there already: the caller skips it, but it still counts as seen.
        arrival(&mut seen, &first, &rules);
        assert_eq!(arrival(&mut seen, &first, &rules), None);
        let second = [ping(3, "chat", "quiet app", true), ping(2, "mail", "b", true), ping(1, "mail", "a", true)];
        assert_eq!(arrival(&mut seen, &second, &rules).map(|p| p.id), Some(2));
        assert_eq!(arrival(&mut seen, &second, &rules), None);
        let gone = [ping(4, "mail", "dismissed at once", false)];
        assert_eq!(arrival(&mut seen, &gone, &rules), None);
    }

    #[test]
    fn quiet_reasons_in_order() {
        let night = QuietHours::parse("22:00-07:00");
        let at = |hour| LocalTime { hour, ..LocalTime::default() };
        assert_eq!(quiet(true, night, Some(&at(12)), true), Some(Quiet::Manual));
        assert_eq!(quiet(false, night, Some(&at(23)), true), Some(Quiet::Hours));
        assert_eq!(quiet(false, night, Some(&at(12)), true), Some(Quiet::Focus));
        assert_eq!(quiet(false, night, None, false), None);
        assert_eq!(quiet(false, None, Some(&at(23)), false), None);
    }

    #[test]
    fn times_read_short() {
        let months = mochi_core::time::LocaleNames::english().months_short;
        let at = LocalTime { year: 2026, month: 12, day: 17, hour: 9, minute: 5, ..LocalTime::default() };
        assert_eq!(when(&at, Some(&at), &months), "09:05");
        assert_eq!(when(&at, None, &months), "09:05");
        let later = LocalTime { day: 19, ..at };
        assert_eq!(when(&at, Some(&later), &months), "17 Dec 09:05");
        assert_eq!(first_line("\n  first \nsecond"), "first");
    }
}
