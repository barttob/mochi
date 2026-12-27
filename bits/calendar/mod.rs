//! The calendar Bit: a month with events from ICS feeds and reminders typed in plain words, which come up in the
//! Blob when they are due.

mod config;
mod ics;
mod logic;
mod view;

use std::collections::HashSet;

use mochi_core::events::{Event, Need, Reminder, Source};
use mochi_core::time::{LocalTime, LocaleNames};
use mochi_ui::Node;

use crate::bit::{Activity, Bit, BitContext, Click, Glance, Kind, Level, Response};
use crate::options::{OptionError, Options};
use config::Config;
use logic::{DAY, Date};
use mochi_core::picture::short_time;
use view::{Entry, EntryButton};

pub const KIND: Kind = Kind {
    name: "calendar",
    summary: "A month with events from ICS links and reminders in plain words, which pop up in the Blob when due",
    create,
    sample,
};

/// An event starting this many minutes ahead shows in the Blob.
const LIVE_MINUTES: i64 = 10;
/// And peeks once this many minutes ahead.
const PEEK_MINUTES: i64 = 5;
/// An online meeting stays, with its Join button, until this many minutes after it started.
const JOIN_MINUTES: i64 = 5;

fn sample() -> Vec<Event> {
    let now = LocalTime { utc_offset_minutes: 60, ..LocalTime::on_date(2026, 12, 16, 9, 41).unwrap_or_default() };
    let at = |iso: &str| LocalTime { utc_offset_minutes: 60, ..LocalTime::from_iso(iso).unwrap_or_default() };
    let ics = concat!(
        "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nSUMMARY:Design review\r\nDTSTART:20261216T110000\r\n",
        "DTEND:20261216T120000\r\nLOCATION:https://teams.microsoft.com/l/meetup-join/sample\r\nEND:VEVENT\r\n",
        "END:VCALENDAR\r\n"
    );
    vec![
        Event::Time(now),
        Event::Reminders(vec![
            Reminder { id: 1, at: at("2026-12-16T17:00"), text: "Call Ana".into() },
            Reminder { id: 2, at: at("2026-12-18T09:00"), text: "Buy wrapping paper".into() },
        ]),
        Event::Output { key: "calendar:link1".into(), result: Ok(ics.into()) },
    ]
}

fn create(options: &Options, ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    let config = Config::read(options)?;
    Ok(Box::new(Calendar {
        id: ctx.id.to_string(),
        locale: ctx.locale.clone(),
        feeds: config.links.iter().map(|_| Feed::default()).collect(),
        config,
        now: None,
        shown: (0, 0),
        selected: None,
        reminders: Vec::new(),
        items: Vec::new(),
        draft: String::new(),
        peeked_reminders: HashSet::new(),
        peeked_events: HashSet::new(),
        peek: None,
    }))
}

/// One ICS link: its events (kept when a later fetch fails) and the last error.
#[derive(Default)]
struct Feed {
    events: Vec<ics::Event>,
    error: Option<String>,
}

/// An occurrence of a feed's event, on the local clock.
struct Item {
    start: LocalTime,
    end: LocalTime,
    feed: usize,
    event: usize,
}

struct Calendar {
    id: String,
    locale: LocaleNames,
    config: Config,
    now: Option<LocalTime>,
    /// The month on show; (0, 0) until the time is known.
    shown: (u16, u8),
    /// The day whose events are listed, in the shown month.
    selected: Option<Date>,
    /// Soonest first.
    reminders: Vec<Reminder>,
    feeds: Vec<Feed>,
    /// Occurrences in the shown month and the week either side of today, soonest first.
    items: Vec<Item>,
    /// The reminder field's text.
    draft: String,
    /// What has already peeked this run: reminder ids, and (feed, event, start) of events.
    peeked_reminders: HashSet<u64>,
    peeked_events: HashSet<(usize, usize, i64)>,
    peek: Option<Activity>,
}

impl Calendar {
    fn event(&self, item: &Item) -> &ics::Event {
        &self.feeds[item.feed].events[item.event]
    }

    fn today(&self) -> Option<Date> {
        self.now.as_ref().map(logic::date_of)
    }

    /// Shows a month, keeping the chosen day only when it is in that month; true when something changed.
    fn show(&mut self, month: (u16, u8), selected: Option<Date>) -> bool {
        let selected = selected.filter(|d| (d.0, d.1) == month);
        let changed = self.shown != month || self.selected != selected;
        let new_month = self.shown != month;
        self.shown = month;
        self.selected = selected;
        if new_month {
            self.expand();
        }
        changed
    }

    /// Goes back to this month with today chosen.
    fn show_today(&mut self) -> bool {
        match self.today() {
            Some(today) => self.show((today.0, today.1), Some(today)),
            None => false,
        }
    }

    /// Recomputes `items` from the feeds for the shown month and the week either side of today.
    fn expand(&mut self) {
        self.items.clear();
        let Some(now) = self.now else { return };
        let windows = logic::windows(self.shown, &now);
        for (f, feed) in self.feeds.iter().enumerate() {
            for (e, event) in feed.events.iter().enumerate() {
                for (from, to) in &windows {
                    self.items.extend(event.occurrences(from, to, &now).into_iter().map(|(start, end)| Item {
                        start,
                        end,
                        feed: f,
                        event: e,
                    }));
                }
            }
        }
        self.items.sort_by_key(|i| (i.start.epoch_seconds(), i.feed, i.event));
        // The two windows never overlap, but a long event may reach into both.
        self.items.dedup_by_key(|i| (i.start.epoch_seconds(), i.feed, i.event));
    }

    /// Timed events still to start, with whole minutes until they do.
    fn upcoming(&self) -> impl Iterator<Item = (&Item, i64)> {
        let now = self.now;
        self.items.iter().filter(move |i| !self.event(i).all_day()).filter_map(move |i| {
            let minutes = logic::minutes_until(&i.start, now.as_ref()?);
            (minutes >= 0).then_some((i, minutes))
        })
    }

    /// The event the Blob shows, with whole minutes until it starts: the first about to, or an online meeting that
    /// just did.
    fn at_hand(&self) -> Option<(&Item, i64)> {
        let now = self.now?;
        self.items.iter().filter(|item| !self.event(item).all_day()).find_map(|item| {
            let minutes = logic::minutes_until(&item.start, &now);
            let late = if self.event(item).meeting().is_some() { JOIN_MINUTES } else { 0 };
            let running = minutes >= 0 || item.end.epoch_seconds() > now.epoch_seconds();
            ((-late..=LIVE_MINUTES).contains(&minutes) && running).then_some((item, minutes))
        })
    }

    fn due(&self) -> impl Iterator<Item = &Reminder> {
        let now = self.now.map_or(i64::MIN, |n| n.epoch_seconds());
        self.reminders.iter().filter(move |r| r.at.epoch_seconds() <= now)
    }

    /// Readies a peek for a reminder that just came due or an event about to start; true when one did.
    fn check(&mut self) -> bool {
        if self.now.is_none() {
            return false;
        }
        let mut peek = None;
        for reminder in self.due() {
            if !self.peeked_reminders.contains(&reminder.id) {
                peek = Some((view::compact(&reminder.text, true, None), Some(reminder.id), None));
            }
        }
        for (item, minutes) in self.upcoming() {
            let key = (item.feed, item.event, item.start.epoch_seconds());
            if minutes <= PEEK_MINUTES && !self.peeked_events.contains(&key) {
                peek = Some((self.starting(item, minutes), None, Some(key)));
                break;
            }
        }
        let Some((look, reminder, event)) = peek else { return false };
        // Everything due now counts as handed out, so a burst peeks once.
        let due: Vec<u64> = self.due().map(|r| r.id).collect();
        self.peeked_reminders.extend(due.into_iter().chain(reminder));
        self.peeked_events.extend(event);
        self.peek = Some(Activity { look, level: Level::Alert });
        true
    }

    /// The Blob's row for an event about to start.
    fn starting(&self, item: &Item, minutes: i64) -> Node {
        let event = self.event(item);
        view::compact(&logic::starting(&event.summary, minutes), false, event.meeting())
    }

    fn update_feed(&mut self, key: &str, result: &Result<String, String>) -> bool {
        let Some(n) = key.strip_prefix(self.id.as_str()).and_then(|k| k.strip_prefix(":link")) else { return false };
        let Some(feed) = n.parse::<usize>().ok().and_then(|n| self.feeds.get_mut(n.wrapping_sub(1))) else {
            return false;
        };
        match result {
            Ok(body) => {
                let events = ics::parse(body);
                if feed.events == events && feed.error.is_none() {
                    return false;
                }
                feed.events = events;
                feed.error = None;
            }
            Err(error) if feed.error.as_ref() == Some(error) => return false,
            Err(error) => feed.error = Some(error.clone()),
        }
        self.expand();
        self.check();
        true
    }

    /// The chosen day's events and reminders, all-day events first.
    fn day_entries(&self, day: Date, now: &LocalTime) -> Vec<Entry> {
        let (start, end) = (logic::midnight(day, now).epoch_seconds(), logic::midnight(day, now).epoch_seconds() + DAY);
        let mut entries: Vec<(i64, Entry)> = Vec::new();
        for item in &self.items {
            let (from, to) = (item.start.epoch_seconds(), item.end.epoch_seconds());
            if !(from < end && (to > start || from >= start)) {
                continue;
            }
            let event = self.event(item);
            let (order, time) = match event.all_day() {
                true => (i64::MIN, "All day".to_string()),
                false if from < start => (start, "…".to_string()),
                false => (from, short_time(&item.start, &self.locale)),
            };
            let button = event.link().map(|url| EntryButton::Link(logic::link_label(url), url.to_string()));
            let text = if event.summary.is_empty() { "(no title)".to_string() } else { event.summary.clone() };
            entries.push((order, Entry { time, text, button }));
        }
        for reminder in &self.reminders {
            if logic::date_of(&reminder.at) == day {
                let entry = Entry {
                    time: short_time(&reminder.at, &self.locale),
                    text: reminder.text.clone(),
                    button: Some(EntryButton::Remove(reminder.id)),
                };
                entries.push((reminder.at.epoch_seconds(), entry));
            }
        }
        entries.sort_by_key(|(order, _)| *order);
        entries.into_iter().map(|(_, entry)| entry).collect()
    }

    /// `Wednesday 16 December`.
    fn heading(&self, day: Date, now: &LocalTime) -> String {
        let weekday = usize::from(logic::midnight(day, now).weekday % 7);
        format!("{} {} {}", self.locale.days[weekday], day.2, self.locale.months[usize::from(day.1 - 1)])
    }

    /// What the reminder field's text would make, while it has some.
    fn preview(&self, now: &LocalTime) -> Option<(String, bool)> {
        (!self.draft.trim().is_empty()).then(|| logic::preview(&self.draft, now, &self.locale))
    }

    /// The next thing today: `11:00 Design review`.
    fn next_today(&self) -> Option<String> {
        let now = self.now?;
        let today = logic::date_of(&now);
        let event = self.upcoming().map(|(i, _)| (i.start, self.event(i).summary.as_str()));
        let reminder = self
            .reminders
            .iter()
            .filter(|r| r.at.epoch_seconds() > now.epoch_seconds())
            .map(|r| (r.at, r.text.as_str()));
        let (at, text) = event
            .chain(reminder)
            .filter(|(at, _)| logic::date_of(at) == today)
            .min_by_key(|(at, _)| at.epoch_seconds())?;
        Some(format!("{} {text}", short_time(&at, &self.locale)))
    }
}

impl Bit for Calendar {
    fn title(&self) -> String {
        "Calendar".into()
    }

    fn needs(&self) -> Vec<Need> {
        let mut needs = vec![Need::Reminders, Need::Clock { seconds: false }];
        needs.extend(self.config.links.iter().enumerate().map(|(n, url)| Need::Output {
            key: format!("{}:link{}", self.id, n + 1),
            source: Source::Url(url.clone()),
            every_ms: self.config.every_ms,
        }));
        needs
    }

    fn update(&mut self, event: &Event) -> bool {
        match event {
            Event::Time(time) => {
                let before = self.live();
                let next = self.next_today();
                let offset_changed = self.now.is_some_and(|t| t.utc_offset_minutes != time.utc_offset_minutes);
                let old = self.today();
                let today = logic::date_of(time);
                self.now = Some(*time);
                if old != Some(today) {
                    // A new day: follow it unless another month or day is being looked at.
                    if old.is_none_or(|o| (o.0, o.1) == self.shown) {
                        self.shown = (today.0, today.1);
                    }
                    if self.selected.is_none() || self.selected == old {
                        self.selected = Some(today);
                    }
                    self.selected = self.selected.filter(|d| (d.0, d.1) == self.shown);
                }
                if old != Some(today) || offset_changed {
                    self.expand();
                }
                let peeked = self.check();
                old != Some(today)
                    || offset_changed
                    || peeked
                    || !self.draft.is_empty()
                    || self.live() != before
                    || self.next_today() != next
            }
            Event::Reminders(list) if *list != self.reminders => {
                self.reminders = list.clone();
                self.check();
                true
            }
            Event::Output { key, result } => self.update_feed(key, result),
            Event::Command(invocation) if invocation.name == format!("bit.{}.open", self.id) => self.show_today(),
            _ => false,
        }
    }

    fn live(&self) -> Option<Activity> {
        let mut due = self.due();
        if let Some(first) = due.next() {
            let more = due.count();
            let look = match more {
                0 => view::compact(&first.text, true, None),
                _ => view::compact(&format!("{} (+{more})", first.text), true, None),
            };
            return Some(Activity { look, level: Level::Alert });
        }
        let (item, minutes) = self.at_hand()?;
        Some(Activity { look: self.starting(item, minutes), level: Level::Running })
    }

    fn take_peek(&mut self) -> Option<Activity> {
        self.peek.take()
    }

    fn closed(&self) -> Node {
        view::closed(self.next_today().as_deref())
    }

    fn open(&self) -> Option<Node> {
        let now = self.now?;
        let mut marked = [false; 32];
        let in_month = |d: Date| (d.0, d.1) == self.shown;
        for item in &self.items {
            // Every day the occurrence touches; an end at midnight belongs to the day before.
            let last = if item.end.epoch_seconds() > item.start.epoch_seconds() {
                item.end.plus_seconds(-1)
            } else {
                item.end
            };
            let mut day = item.start.start_of_day();
            while day.epoch_seconds() <= last.epoch_seconds() {
                if in_month(logic::date_of(&day)) {
                    marked[usize::from(day.day)] = true;
                }
                day = day.plus_seconds(DAY);
            }
        }
        for reminder in &self.reminders {
            if in_month(logic::date_of(&reminder.at)) {
                marked[usize::from(reminder.at.day)] = true;
            }
        }
        let month = view::Month {
            id: &self.id,
            shown: self.shown,
            today: self.today(),
            selected: self.selected,
            marked,
            locale: &self.locale,
        };
        let day = self.selected.map(|day| (self.heading(day, &now), self.day_entries(day, &now)));
        let problems: Vec<String> = self
            .feeds
            .iter()
            .enumerate()
            .filter_map(|(n, f)| f.error.as_ref().map(|e| format!("Calendar {}: {e}", n + 1)))
            .collect();
        Some(view::open(&month, day, &problems, &self.draft, self.preview(&now)))
    }

    fn glance(&self) -> Vec<Glance> {
        let (Some(now), Some(today)) = (self.now, self.today()) else { return Vec::new() };
        let this_week = logic::week(today, self.locale.first_weekday, &now);
        let chosen = self.selected.filter(|day| this_week.contains(day)).unwrap_or(today);
        let week = this_week.iter().enumerate().map(|(i, &date)| view::WeekDay {
            date,
            name: self.locale.days_short[(usize::from(self.locale.first_weekday) + i) % 7].clone(),
            today: date == today,
            selected: date == chosen,
            marked: !self.day_entries(date, &now).is_empty(),
        });
        let heading = if chosen == today { "Today".into() } else { self.heading(chosen, &now) };
        let entries = self.day_entries(chosen, &now);
        let card = view::glance(&self.id, heading, week.collect(), entries, &self.draft, self.preview(&now));
        vec![Glance::Wide(card)]
    }

    fn tooltip(&self) -> Option<String> {
        let now = self.now?;
        let (weekday, month) = (usize::from(now.weekday % 7), usize::from(now.month.clamp(1, 12) - 1));
        let mut lines = vec![format!("{} {} {}", self.locale.days[weekday], now.day, self.locale.months[month])];
        lines.extend(
            self.day_entries(logic::date_of(&now), &now).into_iter().map(|e| format!("{}  {}", e.time, e.text)),
        );
        Some(lines.join("\n"))
    }

    fn click(&self, click: Click) -> Response {
        match click {
            Click::Left => Response::ToggleOpen,
            _ => Response::Nothing,
        }
    }

    fn command(&mut self, name: &str, arg: Option<&str>) -> bool {
        match name {
            "previous_month" | "next_month" if self.shown.1 != 0 => {
                let delta = if name == "next_month" { 1 } else { -1 };
                let month = mochi_core::time::step_month(self.shown.0, self.shown.1, delta);
                self.show(month, self.today())
            }
            "today" => self.show_today(),
            "day" => match arg.and_then(logic::parse_day) {
                Some(day) if self.now.is_some() => self.show((day.0, day.1), Some(day)),
                _ => false,
            },
            "draft" => {
                let draft = arg.unwrap_or_default();
                let changed = self.draft != draft;
                if changed {
                    self.draft = draft.to_string();
                }
                changed
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use mochi_core::command::{Action, Invocation};

    use super::*;

    fn bit(options: &str) -> Box<dyn Bit> {
        let locale = LocaleNames::english();
        create(&toml::from_str(options).unwrap(), &BitContext { id: "calendar", locale: &locale }).unwrap()
    }

    fn at(iso: &str) -> LocalTime {
        LocalTime { utc_offset_minutes: 60, ..LocalTime::from_iso(iso).unwrap() }
    }

    fn linked() -> Box<dyn Bit> {
        let mut bit = bit("links = [\"webcal://example.com/work.ics\"]");
        for event in sample() {
            bit.update(&event);
        }
        bit
    }

    fn reminder(id: u64, iso: &str, text: &str) -> Reminder {
        Reminder { id, at: at(iso), text: text.into() }
    }

    #[test]
    fn needs_reminders_the_minute_and_each_link() {
        assert_eq!(bit("").needs(), [Need::Reminders, Need::Clock { seconds: false }]);
        let needs = bit("links = [\"https://a/x.ics\", \"webcal://b/y.ics\"]\nevery = \"1m\"").needs();
        assert_eq!(
            needs[3],
            Need::Output {
                key: "calendar:link2".into(),
                source: Source::Url("https://b/y.ics".into()),
                every_ms: 60_000
            }
        );
    }

    #[test]
    fn shows_the_month_with_marked_days() {
        let bit = linked();
        let open = bit.open().unwrap();
        let texts = open.texts();
        assert!(texts.contains(&"December 2026"));
        assert!(texts.contains(&"Wednesday 16 December"));
        assert!(texts.contains(&"Design review"));
        assert!(texts.contains(&"Call Ana"));
        assert!(!texts.contains(&"Buy wrapping paper"), "another day's reminder is not listed");
        let actions = open.actions();
        assert!(actions.contains(&Action::Open("https://teams.microsoft.com/l/meetup-join/sample".into())));
        assert!(actions.contains(&Action::Command(Invocation::with_arg("reminders.remove", "1"))));
        assert!(actions.contains(&Action::Command(Invocation::with_arg("bit.calendar.day", "2026-12-24"))));
        let cells = crate::month::cells(&open);
        let day = |n: &str| {
            let cell = cells.iter().find(|c| c.texts() == [n]).unwrap();
            let mut marked = false;
            cell.visit(&mut |node| marked |= matches!(node, Node::Progress { .. }));
            (marked, matches!(cell, Node::Button { filled: true, .. }))
        };
        assert_eq!(day("16"), (true, true), "today: marked and chosen");
        assert_eq!(day("18"), (true, false));
        assert_eq!(day("17"), (false, false));
        assert_eq!(bit.closed().texts(), ["11:00 Design review"]);
    }

    #[test]
    fn chooses_days_and_months() {
        let mut bit = linked();
        assert!(bit.command("day", Some("2026-12-18")));
        assert!(bit.open().unwrap().texts().contains(&"Buy wrapping paper"));
        assert!(!bit.command("day", Some("2026-12-18")));
        assert!(!bit.command("day", Some("someday")));
        assert!(bit.command("next_month", None));
        let texts = bit.open().unwrap().texts().into_iter().map(String::from).collect::<Vec<_>>();
        assert!(texts.contains(&"January 2027".to_string()));
        assert!(!texts.iter().any(|t| t.contains("Friday")), "no day chosen outside the month");
        assert!(bit.command("day", Some("2027-02-03")));
        assert!(bit.open().unwrap().texts().contains(&"February 2027"));
        assert!(bit.command("today", None));
        assert!(bit.open().unwrap().texts().contains(&"Wednesday 16 December"));
        bit.command("previous_month", None);
        assert!(bit.update(&Event::Command(Invocation::new("bit.calendar.open"))));
        assert!(bit.open().unwrap().texts().contains(&"December 2026"));
    }

    #[test]
    fn the_home_card_follows_the_day_chosen_this_week() {
        let mut bit = linked();
        let card = |bit: &dyn Bit| match bit.glance().remove(0) {
            Glance::Wide(node) => node,
            Glance::Tall(..) => panic!("the calendar's card is wide"),
            other => panic!("{other:?}"),
        };
        let today = card(bit.as_ref());
        assert!(today.texts().contains(&"Today") && today.texts().contains(&"Design review"));
        assert!(today.texts().contains(&"14") && today.texts().contains(&"20"), "Monday to Sunday");
        assert!(bit.command("day", Some("2026-12-18")));
        let friday = card(bit.as_ref());
        assert!(friday.texts().contains(&"Friday 18 December") && friday.texts().contains(&"Buy wrapping paper"));
        bit.command("day", Some("2027-02-03"));
        assert!(card(bit.as_ref()).texts().contains(&"Today"), "another week's day is for the calendar's own tab");
    }

    #[test]
    fn previews_the_draft() {
        let mut bit = linked();
        assert!(bit.command("draft", Some("call Ana tomorrow 5pm")));
        let open = bit.open().unwrap();
        assert!(open.texts().contains(&"Tomorrow 17:00 · call Ana"));
        assert!(open.actions().contains(&Action::command("reminders.add")));
        assert!(bit.command("draft", Some("call Ana")));
        assert!(bit.open().unwrap().texts().iter().any(|t| t.starts_with("Add when")));
        assert!(!bit.open().unwrap().actions().contains(&Action::command("reminders.add")));
        assert!(bit.command("draft", None));
        assert!(!bit.command("draft", Some("")));
    }

    #[test]
    fn due_reminders_alert_once() {
        let mut bit = linked();
        assert_eq!(bit.take_peek(), None, "nothing due at 09:41");
        bit.update(&Event::Reminders(vec![
            reminder(1, "2026-12-16T09:40", "Stretch"),
            reminder(2, "2026-12-16T09:42", "Water plants"),
        ]));
        let peek = bit.take_peek().unwrap();
        assert_eq!((peek.look.texts(), peek.level), (vec!["Stretch"], Level::Alert));
        assert_eq!(bit.live().unwrap().look.texts(), ["Stretch"]);
        assert!(bit.update(&Event::Time(at("2026-12-16T09:42"))));
        assert_eq!(bit.take_peek().unwrap().look.texts(), ["Water plants"]);
        assert_eq!(bit.live().unwrap().look.texts(), ["Stretch (+1)"]);
        bit.update(&Event::Time(at("2026-12-16T09:43")));
        assert_eq!(bit.take_peek(), None, "a reminder peeks once");
        bit.update(&Event::Reminders(Vec::new()));
        assert_eq!(bit.live(), None, "removed reminders stop alerting");
    }

    #[test]
    fn meetings_about_to_start_can_be_joined() {
        let mut bit = linked();
        assert_eq!(bit.live(), None);
        assert!(bit.update(&Event::Time(at("2026-12-16T10:51"))));
        let live = bit.live().unwrap();
        assert_eq!((live.look.texts(), live.level), (vec!["Design review in 9 min", "Join"], Level::Running));
        let join = Action::Open("https://teams.microsoft.com/l/meetup-join/sample".into());
        assert_eq!(live.look.actions(), std::slice::from_ref(&join));
        assert_eq!(bit.take_peek(), None, "peeks only five minutes ahead");
        bit.update(&Event::Time(at("2026-12-16T10:55")));
        let peek = bit.take_peek().unwrap().look;
        assert_eq!((peek.texts(), peek.actions()), (vec!["Design review in 5 min", "Join"], vec![join]));
        bit.update(&Event::Time(at("2026-12-16T10:56")));
        assert_eq!(bit.take_peek(), None);
        for late in ["2026-12-16T11:00", "2026-12-16T11:05"] {
            bit.update(&Event::Time(at(late)));
            assert_eq!(bit.live().unwrap().look.texts(), ["Design review now", "Join"], "{late}");
        }
        assert_eq!(bit.closed().texts().last(), Some(&"17:00 Call Ana"), "the Bar is already at what comes next");
        assert!(bit.update(&Event::Time(at("2026-12-16T11:06"))));
        assert_eq!(bit.live(), None);
    }

    #[test]
    fn other_events_have_nothing_to_join_and_end_at_their_start() {
        let mut bit = bit("links = [\"https://example.com/work.ics\"]");
        let ics = concat!(
            "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nSUMMARY:Dentist\r\nDTSTART:20261216T110000\r\n",
            "DTEND:20261216T120000\r\nURL:https://example.com/dentist\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        bit.update(&Event::Time(at("2026-12-16T10:58")));
        bit.update(&Event::Output { key: "calendar:link1".into(), result: Ok(ics.into()) });
        assert_eq!(bit.live().unwrap().look.texts(), ["Dentist in 2 min"]);
        bit.update(&Event::Time(at("2026-12-16T11:01")));
        assert_eq!(bit.live(), None);
    }

    #[test]
    fn ignores_other_and_unknown_feeds() {
        let mut bit = linked();
        let ok = |key: &str| Event::Output { key: key.into(), result: Ok(String::new()) };
        assert!(!bit.update(&ok("calendar:link2")), "only configured links");
        assert!(!bit.update(&ok("other:link1")));
        assert!(!bit.update(&ok("calendar:link0")));
        let failed = Event::Output { key: "calendar:link1".into(), result: Err("HTTP 404".into()) };
        assert!(bit.update(&failed));
        assert!(!bit.update(&failed));
        let texts = bit.open().unwrap().texts().into_iter().map(String::from).collect::<Vec<_>>();
        assert!(texts.contains(&"Calendar 1: HTTP 404".to_string()));
        assert!(texts.contains(&"Design review".to_string()), "events stay when a fetch fails");
    }

    #[test]
    fn sample_needs_a_link() {
        let mut bit = bit("");
        for event in sample() {
            bit.update(&event);
        }
        assert!(!bit.open().unwrap().texts().contains(&"Design review"));
        assert_eq!(bit.title(), "Calendar");
    }
}
