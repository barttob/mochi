//! The Pings Bit: Windows' notifications grouped by app, with history, search, rules per app, quiet times and a
//! Copy button for login codes; new ones peek in the Blob.

mod config;
mod logic;
mod view;

use std::collections::HashSet;

use mochi_core::events::{Event, Need, Ping, PingRule, PingsAccess, PingsState};
use mochi_core::time::LocalTime;
use mochi_ui::Node;

use crate::bit::{Activity, Bit, BitContext, Kind, Level};
use crate::options::{OptionError, Options};

use self::logic::Quiet;
use self::view::Page;

/// The pages of the open look, as `bit.<id>.page` takes them.
pub const PAGES: [&str; 2] = ["history", "apps"];

pub const KIND: Kind = Kind {
    name: "pings",
    summary: "Windows' notifications by app, with history, search, rules per app, quiet times and login code copying",
    create,
    sample: || {
        let at = |hour, minute| LocalTime {
            year: 2026,
            month: 12,
            day: 19,
            weekday: 6,
            hour,
            minute,
            ..LocalTime::default()
        };
        let ping =
            |id, app: &str, app_name: &str, title: &str, body: &str, arrived, current, code: Option<&str>| Ping {
                id,
                app: app.into(),
                app_name: app_name.into(),
                title: title.into(),
                body: body.into(),
                arrived,
                current,
                code: code.map(Into::into),
            };
        let outlook = "Microsoft.OutlookForWindows_8wekyb3d8bbwe!Microsoft.OutlookforWindows";
        let signal = "org.whispersystems.signal-desktop";
        let code = "G-482913 is your Google verification code";
        let yesterday = LocalTime { day: 18, weekday: 5, ..at(17, 20) };
        let pings = vec![
            ping(9, "Chrome", "Google Chrome", "Verification code", code, at(16, 41), true, Some("482913")),
            ping(8, signal, "Signal", "Ana", "Lunch at 1? The usual place", at(16, 30), true, None),
            ping(7, outlook, "Outlook", "Weekly report", "Numbers for week 51 are in", at(15, 2), true, None),
            ping(6, signal, "Signal", "Tom", "Sent a photo", at(14, 55), true, None),
            ping(5, outlook, "Outlook", "Invoice 2026-118", "Due on 31 December", at(11, 20), true, None),
            ping(4, outlook, "Outlook", "Team lunch", "Friday at 12:30", at(10, 15), true, None),
            ping(3, outlook, "Outlook", "Standup moved", "Now at 9:45", at(9, 30), true, None),
            ping(2, outlook, "Outlook", "Build finished", "mochi main · all checks passed", at(8, 2), false, None),
            ping(1, outlook, "Outlook", "Password changed", "If this was not you, tell us", yesterday, false, None),
        ];
        let rules = vec![(signal.to_string(), "Signal".to_string(), PingRule::Quiet)];
        vec![
            Event::Time(at(16, 45)),
            Event::Pings(PingsState { access: PingsAccess::Allowed, pings, rules, busy: false }),
        ]
    },
};

fn create(options: &Options, ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    let config = config::Config::read(options)?;
    Ok(Box::new(Pings {
        id: ctx.id.to_string(),
        config,
        months: ctx.locale.months_short.clone(),
        state: PingsState::default(),
        received: false,
        seen: HashSet::new(),
        now: None,
        focusing: false,
        manual: false,
        search: String::new(),
        page: Page::Main,
        expanded: HashSet::new(),
        peek: None,
    }))
}

struct Pings {
    id: String,
    config: config::Config,
    months: [String; 12],
    state: PingsState,
    /// A state has come from the service: what it holds then was there before, and does not peek.
    received: bool,
    /// Every notification id in the last state, to tell new ones.
    seen: HashSet<u64>,
    now: Option<LocalTime>,
    /// A focus session is in its focus phase (`Event::Focus`).
    focusing: bool,
    /// Do not disturb, switched on in the open look; until switched off or Mochi's settings are applied again.
    manual: bool,
    search: String,
    page: Page,
    expanded: HashSet<String>,
    peek: Option<Ping>,
}

impl Pings {
    fn quiet(&self) -> Option<Quiet> {
        let focus = self.config.quiet_in_focus && self.focusing;
        logic::quiet(self.manual, self.config.quiet_hours, self.now.as_ref(), focus)
    }

    /// What the looks show that the time and focus change: whether it is quiet, and which day it is (times of other
    /// days read with their date).
    fn shown(&self) -> (Option<Quiet>, Option<(u16, u8, u8)>) {
        (self.quiet(), self.now.map(|now| (now.year, now.month, now.day)))
    }

    fn received(&mut self, state: &PingsState) {
        let arrival = logic::arrival(&mut self.seen, &state.pings, &state.rules).cloned();
        let first = !std::mem::replace(&mut self.received, true);
        let busy = self.config.quiet_in_fullscreen && state.busy;
        if !first && !busy && self.quiet().is_none() {
            self.peek = arrival.or(self.peek.take());
        }
        self.state = state.clone();
    }
}

impl Bit for Pings {
    fn title(&self) -> String {
        "Pings".into()
    }

    fn needs(&self) -> Vec<Need> {
        let config::Config { keep, save, .. } = self.config;
        // The clock tells quiet hours and which day it is, for the times of older notifications.
        vec![Need::Pings { keep, save }, Need::Clock { seconds: false }]
    }

    fn update(&mut self, event: &Event) -> bool {
        match event {
            Event::Pings(state) if *state != self.state || !self.received => {
                self.received(state);
                true
            }
            Event::Time(now) => {
                let before = self.shown();
                self.now = Some(*now);
                self.shown() != before
            }
            Event::Focus(focusing) => {
                let before = self.shown();
                self.focusing = *focusing;
                self.shown() != before
            }
            // Opening starts on the first page, with a fresh search.
            Event::Command(invocation) if invocation.name == format!("bit.{}.open", self.id) => {
                let changed = !self.search.is_empty() || self.page != Page::Main || !self.expanded.is_empty();
                self.search.clear();
                self.page = Page::Main;
                self.expanded.clear();
                changed
            }
            _ => false,
        }
    }

    fn closed(&self) -> Node {
        view::closed(logic::count(&self.state.pings, &self.state.rules), self.quiet().is_some())
    }

    fn open(&self) -> Option<Node> {
        let look = view::Look {
            id: &self.id,
            state: &self.state,
            search: &self.search,
            quiet: self.quiet(),
            manual: self.manual,
            now: self.now.as_ref(),
            months: &self.months,
            expanded: &self.expanded,
        };
        Some(view::open(&look, self.page))
    }

    fn tooltip(&self) -> Option<String> {
        let count = logic::count(&self.state.pings, &self.state.rules);
        let mut text = match count {
            0 => "No notifications".to_string(),
            1 => "1 notification".to_string(),
            n => format!("{n} notifications"),
        };
        if self.state.access != PingsAccess::Allowed {
            text = "Pings cannot read notifications".into();
        }
        if let Some(quiet) = self.quiet() {
            text = format!("{text} · {}", quiet.words());
        }
        Some(text)
    }

    fn command(&mut self, name: &str, arg: Option<&str>) -> bool {
        let arg = arg.unwrap_or_default();
        match name {
            "search" => {
                let changed = self.search != arg;
                if changed {
                    self.search = arg.to_string();
                }
                changed
            }
            "quiet" => {
                self.manual = !self.manual;
                true
            }
            "page" => match Page::parse(arg.trim()) {
                Some(page) if page != self.page => {
                    self.page = page;
                    self.search.clear();
                    true
                }
                _ => false,
            },
            "back" => {
                let changed = self.page != Page::Main;
                self.page = Page::Main;
                self.search.clear();
                changed
            }
            "expand" if !arg.trim().is_empty() => self.expanded.insert(arg.trim().to_string()),
            _ => false,
        }
    }

    fn take_peek(&mut self) -> Option<Activity> {
        let ping = self.peek.take()?;
        let level = if ping.code.is_some() { Level::Alert } else { Level::Running };
        Some(Activity { look: view::peek(&ping), level })
    }

    fn refresh_on_open(&self) -> bool {
        // Opening reads again, and asks Windows again after the user allowed access in Settings.
        true
    }
}

#[cfg(test)]
mod tests {
    use mochi_core::command::{Action, Invocation};

    use super::*;

    fn bit(options: &str) -> Box<dyn Bit> {
        let locale = mochi_core::time::LocaleNames::english();
        create(&toml::from_str(options).unwrap(), &BitContext { id: "pings", locale: &locale }).unwrap()
    }

    fn sampled(options: &str) -> Box<dyn Bit> {
        let mut bit = bit(options);
        for event in (KIND.sample)() {
            bit.update(&event);
        }
        bit
    }

    fn state(pings: Vec<Ping>) -> Event {
        Event::Pings(PingsState { pings, ..PingsState::default() })
    }

    fn ping(id: u64, code: Option<&str>) -> Ping {
        Ping {
            id,
            app: "mail".into(),
            app_name: "Mail".into(),
            title: format!("Message {id}"),
            body: String::new(),
            arrived: LocalTime::default(),
            current: true,
            code: code.map(Into::into),
        }
    }

    fn command(name: &str, arg: &str) -> Action {
        Action::Command(Invocation::with_arg(name, arg))
    }

    #[test]
    fn needs_its_service_and_the_clock() {
        let needs = bit("keep = 20\nsave = true").needs();
        assert_eq!(needs, [Need::Pings { keep: 20, save: true }, Need::Clock { seconds: false }]);
        assert_eq!(bit("").title(), "Pings");
    }

    #[test]
    fn closed_counts_current_notifications_of_apps_not_hidden() {
        let mut bit = bit("");
        assert_eq!(bit.closed(), Node::icon(mochi_ui::glyph::BELL));
        assert!(bit.update(&state(vec![ping(2, None), Ping { current: false, ..ping(1, None) }])));
        assert_eq!(bit.closed().texts(), ["1"]);
        assert!(bit.command("quiet", None));
        assert!(
            matches!(bit.closed(), Node::Row { ref children, .. } if children[0] == Node::icon(mochi_ui::glyph::BELL_OFF))
        );
    }

    #[test]
    fn new_notifications_peek_unless_quiet() {
        let mut bit = bit("");
        // What is there when the service first reports is not news.
        assert!(bit.update(&state(vec![ping(1, None)])));
        assert!(bit.take_peek().is_none());
        assert!(bit.update(&state(vec![ping(2, Some("482913")), ping(1, None)])));
        let peek = bit.take_peek().expect("a peek");
        assert_eq!(peek.level, Level::Alert);
        assert_eq!(peek.look.texts(), ["Mail", "Message 2", "482913"]);
        assert_eq!(peek.look.actions(), [command("text.copy", "482913")]);
        assert!(bit.take_peek().is_none(), "handed out once");

        // Do not disturb, a focus session and a fullscreen app each keep it quiet.
        bit.command("quiet", None);
        bit.update(&state(vec![ping(3, None)]));
        assert!(bit.take_peek().is_none());
        bit.command("quiet", None);
        assert!(bit.update(&Event::Focus(true)));
        bit.update(&state(vec![ping(4, None)]));
        assert!(bit.take_peek().is_none());
        assert!(bit.update(&Event::Focus(false)));
        bit.update(&Event::Pings(PingsState { pings: vec![ping(5, None)], busy: true, ..PingsState::default() }));
        assert!(bit.take_peek().is_none());
        bit.update(&state(vec![ping(6, None)]));
        assert!(bit.take_peek().is_some());
    }

    #[test]
    fn quiet_options_can_be_switched_off_and_hours_follow_the_clock() {
        let mut bit = bit("quiet_in_focus = false\nquiet_in_fullscreen = false\nquiet_hours = \"22:00-07:00\"");
        bit.update(&state(vec![]));
        assert!(!bit.update(&Event::Focus(true)), "nothing shown changes");
        bit.update(&Event::Pings(PingsState { pings: vec![ping(1, None)], busy: true, ..PingsState::default() }));
        assert!(bit.take_peek().is_some());
        let at = |hour| Event::Time(LocalTime { year: 2026, month: 12, day: 19, hour, ..LocalTime::default() });
        assert!(bit.update(&at(12)));
        assert!(bit.update(&at(23)));
        assert!(bit.tooltip().unwrap().ends_with("Quiet hours"));
        assert!(!bit.update(&at(23)));
        bit.update(&state(vec![ping(2, None), ping(1, None)]));
        assert!(bit.take_peek().is_none());
    }

    #[test]
    fn open_groups_by_app_with_rules_and_copy_buttons() {
        let bit = sampled("");
        let open = bit.open().unwrap();
        let texts = open.texts();
        // Chrome (newest), then Signal (quiet), then Outlook with three of four shown before `1 more`.
        let names = ["Google Chrome", "Signal", "Outlook"];
        let headers: Vec<&str> = texts.iter().copied().filter(|t| names.contains(t)).collect();
        assert_eq!(headers, names);
        assert!(texts.contains(&"482913") && texts.contains(&"Invoice 2026-118") && texts.contains(&"Team lunch"));
        assert!(!texts.contains(&"Standup moved") && texts.contains(&"1 more from Outlook"));
        assert!(!texts.contains(&"Build finished"), "the history is on its own page");
        let actions = open.actions();
        assert!(actions.contains(&command("text.copy", "482913")));
        assert!(actions.contains(&command("pings.dismiss", "9")));
        let signal = "org.whispersystems.signal-desktop";
        assert!(actions.contains(&command("pings.rule", &format!("show {signal}"))), "Signal peeks again");
        assert!(actions.contains(&command("pings.rule", "quiet Chrome")));
        assert!(actions.contains(&command("pings.rule", "hide Chrome")));
        assert!(actions.contains(&command("shell.launch", "shell:AppsFolder\\Chrome")));
        assert!(actions.contains(&Action::command("pings.clear")));
        assert!(actions.contains(&command("bit.pings.page", "apps")));
    }

    #[test]
    fn expand_search_and_pages() {
        let mut bit = sampled("");
        let outlook = "Microsoft.OutlookForWindows_8wekyb3d8bbwe!Microsoft.OutlookforWindows";
        assert!(bit.command("expand", Some(outlook)));
        assert!(bit.open().unwrap().texts().contains(&"Standup moved"));
        assert!(bit.command("search", Some("LUNCH")));
        let texts = bit.open().unwrap().texts().join("|");
        assert!(texts.contains("Lunch at 1?") && !texts.contains("Weekly report"));

        assert!(bit.command("page", Some("history")));
        let history = bit.open().unwrap();
        assert!(history.texts().contains(&"Build finished"));
        assert!(history.texts().contains(&"08:02 · Outlook"));
        assert!(history.texts().contains(&"18 Dec 17:20 · Outlook"), "older days read with their date");
        assert!(history.actions().contains(&command("pings.forget", "2")));
        assert!(history.actions().contains(&Action::command("pings.forget_history")));
        assert!(!bit.command("page", Some("history")));
        assert!(!bit.command("page", Some("nowhere")));

        assert!(bit.command("page", Some("apps")));
        let apps = bit.open().unwrap();
        assert!(apps.texts().contains(&"Signal") && apps.texts().contains(&"No peeks"));
        assert!(bit.command("back", None));
        assert!(!bit.command("back", None));
        bit.command("page", Some("history"));
        assert!(bit.update(&Event::Command(Invocation::new("bit.pings.open"))));
        assert!(bit.open().unwrap().texts().contains(&"Weekly report"));
    }

    #[test]
    fn says_why_it_cannot_read() {
        let mut bit = bit("");
        bit.update(&Event::Pings(PingsState { access: PingsAccess::NoIdentity, ..PingsState::default() }));
        assert!(bit.open().unwrap().texts().iter().any(|t| t.contains("identity package")));
        bit.update(&Event::Pings(PingsState { access: PingsAccess::Denied, ..PingsState::default() }));
        assert!(bit.open().unwrap().actions().contains(&Action::Open(view::SETTINGS.into())));
        assert_eq!(bit.tooltip().as_deref(), Some("Pings cannot read notifications"));
    }
}
