//! Reading iCalendar (ICS) feeds: events with their times, places and links, and the common repeat rules.

use mochi_core::time::{self, LocalTime};

use super::logic::is_meeting;

const DAY: i64 = 86_400;
/// Most candidate dates one event is walked through per expansion, so a broken rule cannot stall the interface.
const MAX_STEPS: u32 = 50_000;

/// A time as a feed writes it: on the local clock (floating or with a `TZID`, both read as local) or in UTC (`Z`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub time: LocalTime,
    pub utc: bool,
    /// A `DATE` without a time of day.
    pub date_only: bool,
}

impl Stamp {
    /// This time on the local clock of `now`.
    fn local(&self, now: &LocalTime) -> LocalTime {
        match self.utc {
            true => now.local_of_utc(self.time.epoch_seconds()),
            false => LocalTime { utc_offset_minutes: now.utc_offset_minutes, ..self.time },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

/// The part of `RRULE` Mochi follows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub freq: Freq,
    pub interval: u32,
    pub count: Option<u32>,
    /// The last moment an occurrence may start.
    pub until: Option<Stamp>,
    /// Weekdays (0 Sunday) of a weekly rule; empty means DTSTART's.
    pub by_day: Vec<u8>,
}

/// One `VEVENT`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub uid: String,
    pub summary: String,
    pub start: Stamp,
    /// Seconds from start to end.
    pub length: i64,
    pub location: String,
    pub description: String,
    pub url: Option<String>,
    /// The online meeting, from calendars that name it apart.
    pub conference: Option<String>,
    /// None for a single event, and for rules Mochi cannot follow (then only the first occurrence shows).
    pub rule: Option<Rule>,
    /// Occurrences left out (`EXDATE`, and those moved by another `VEVENT` with a `RECURRENCE-ID`).
    pub except: Vec<Stamp>,
}

impl Event {
    pub fn all_day(&self) -> bool {
        self.start.date_only
    }

    /// The address of its online meeting: an invitation names it among others, such as how to dial in.
    pub fn meeting(&self) -> Option<&str> {
        let own = [self.conference.as_deref(), self.url.as_deref()].into_iter().flatten();
        own.chain(links(&self.location)).chain(links(&self.description)).find(|url| is_meeting(url))
    }

    /// The address to open for it: its meeting, `URL`, or the first http(s) address in its location or description.
    pub fn link(&self) -> Option<&str> {
        self.meeting().or(self.url.as_deref()).or_else(|| links(&self.location).chain(links(&self.description)).next())
    }

    /// Starts and ends, on `now`'s local clock, of the occurrences that overlap `from..to`, in order.
    pub fn occurrences(&self, from: &LocalTime, to: &LocalTime, now: &LocalTime) -> Vec<(LocalTime, LocalTime)> {
        let (from, to) = (from.epoch_seconds(), to.epoch_seconds());
        let except: Vec<LocalTime> = self.except.iter().map(|s| s.local(now)).collect();
        let mut out = Vec::new();
        let mut take = |start: LocalTime| {
            let local = Stamp { time: start, ..self.start }.local(now);
            let excluded = except.iter().zip(&self.except).any(|(e, stamp)| match stamp.date_only {
                true => (e.year, e.month, e.day) == (local.year, local.month, local.day),
                false => e.epoch_seconds() / 60 == local.epoch_seconds() / 60,
            });
            let (begin, end) = (local.epoch_seconds(), local.epoch_seconds() + self.length);
            if !excluded && begin < to && (end > from || begin >= from) {
                out.push((local, local.plus_seconds(self.length)));
            }
        };
        let Some(rule) = &self.rule else {
            take(self.start.time);
            return out;
        };
        // The window on the feed's own clock, a day wider each side for the UTC offset.
        let (low, high) = (from - self.length - DAY, to + DAY);
        let until = rule.until.map(|u| match (u.utc, self.start.utc) {
            (true, false) => now.local_of_utc(u.time.epoch_seconds()).epoch_seconds(),
            (false, true) => u.time.epoch_seconds() - i64::from(now.utc_offset_minutes) * 60,
            _ => u.time.epoch_seconds(),
        });
        let first = self.start.time;
        let interval = i64::from(rule.interval.max(1));
        let mut counted = 0;
        // Without COUNT, whole periods before the window can be skipped (counted at their longest, never too far).
        let skip = |period: i64| match rule.count {
            None => ((low - first.epoch_seconds()) / period / interval - 1).max(0),
            Some(_) => 0,
        };
        let clock = i64::from(first.hour) * 3600 + i64::from(first.minute) * 60;
        let midnight = first.start_of_day().epoch_seconds();
        let mut step = skip(match rule.freq {
            Freq::Daily => DAY,
            Freq::Weekly => 7 * DAY,
            Freq::Monthly => 31 * DAY,
            Freq::Yearly => 366 * DAY,
        });
        for _ in 0..MAX_STEPS {
            let candidates: Vec<LocalTime> = match rule.freq {
                Freq::Daily => vec![LocalTime::from_epoch_seconds(midnight + step * interval * DAY + clock)],
                Freq::Weekly => {
                    // Weeks start on Monday, as RFC 5545's default WKST says.
                    let monday = midnight - i64::from((first.weekday + 6) % 7) * DAY + step * interval * 7 * DAY;
                    let mut days: Vec<i64> = match rule.by_day.is_empty() {
                        true => vec![i64::from((first.weekday + 6) % 7)],
                        false => rule.by_day.iter().map(|d| i64::from((d + 6) % 7)).collect(),
                    };
                    days.sort_unstable();
                    days.dedup();
                    days.iter().map(|d| LocalTime::from_epoch_seconds(monday + d * DAY + clock)).collect()
                }
                Freq::Monthly => {
                    let (year, month) = time::step_month(first.year, first.month, (step * interval) as i32);
                    LocalTime::on_date(year, month, first.day, first.hour, first.minute).into_iter().collect()
                }
                Freq::Yearly => {
                    let year = i64::from(first.year) + step * interval;
                    u16::try_from(year)
                        .ok()
                        .and_then(|year| LocalTime::on_date(year, first.month, first.day, first.hour, first.minute))
                        .into_iter()
                        .collect()
                }
            };
            for start in candidates {
                let at = start.epoch_seconds();
                if at < first.epoch_seconds() {
                    continue;
                }
                if at > high || until.is_some_and(|u| at > u) || rule.count.is_some_and(|c| counted >= c) {
                    return out;
                }
                counted += 1;
                if at >= low {
                    take(start);
                }
            }
            step += 1;
        }
        out
    }
}

/// The http(s) addresses in a text, in order.
fn links(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let start = rest.find("https://").into_iter().chain(rest.find("http://")).min()?;
        let from = &rest[start..];
        let end = from.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'')).unwrap_or(from.len());
        rest = &from[end..];
        Some(from[..end].trim_end_matches(['.', ',', ';', ')']))
    })
}

/// Every `VEVENT` in an ICS text. Cancelled events and those without a start are left out.
pub fn parse(text: &str) -> Vec<Event> {
    let mut events: Vec<Event> = Vec::new();
    // Moved occurrences: the UID of the series and the original start.
    let mut moved: Vec<(String, Stamp)> = Vec::new();
    let mut current: Option<Draft> = None;
    // Components nested in the event (VALARM) whose properties are not the event's.
    let mut depth = 0;
    for line in unfold(text) {
        let Some((name, params, value)) = property(&line) else { continue };
        match (name.as_str(), value) {
            ("BEGIN", v) if v.eq_ignore_ascii_case("VEVENT") => {
                current = Some(Draft::default());
                depth = 0;
            }
            ("BEGIN", _) if current.is_some() => depth += 1,
            ("END", v) if v.eq_ignore_ascii_case("VEVENT") => {
                if let Some(draft) = current.take()
                    && let Some((event, recurrence)) = draft.finish()
                {
                    if let Some(original) = recurrence {
                        moved.push((event.uid.clone(), original));
                    }
                    events.push(event);
                }
            }
            ("END", _) if current.is_some() => depth -= 1,
            _ if depth == 0 => {
                if let Some(draft) = &mut current {
                    draft.read(&name, &params, value);
                }
            }
            _ => {}
        }
    }
    for (uid, original) in moved {
        if let Some(series) = events.iter_mut().find(|e| e.uid == uid && e.rule.is_some()) {
            series.except.push(original);
        }
    }
    events
}

/// An event while its properties are read.
#[derive(Default)]
struct Draft {
    uid: String,
    summary: String,
    start: Option<Stamp>,
    end: Option<Stamp>,
    duration: Option<i64>,
    location: String,
    description: String,
    url: Option<String>,
    conference: Option<String>,
    rule: Option<Option<Rule>>,
    except: Vec<Stamp>,
    recurrence: Option<Stamp>,
    cancelled: bool,
}

impl Draft {
    fn read(&mut self, name: &str, params: &[(String, String)], value: &str) {
        let address = || Some(value.trim().to_string()).filter(|u| u.starts_with("http"));
        let date_only = params.iter().any(|(k, v)| k == "VALUE" && v.eq_ignore_ascii_case("DATE"));
        match name {
            "UID" => self.uid = value.to_string(),
            "SUMMARY" => self.summary = unescape(value),
            "LOCATION" => self.location = unescape(value),
            "DESCRIPTION" => self.description = unescape(value),
            "URL" => self.url = address(),
            // Google's and Outlook's names for it, and the standard's (RFC 7986).
            "X-GOOGLE-CONFERENCE" | "X-MICROSOFT-SKYPETEAMSMEETINGURL" | "CONFERENCE" => self.conference = address(),
            "DTSTART" => self.start = stamp(value, date_only),
            "DTEND" => self.end = stamp(value, date_only),
            "DURATION" => self.duration = duration(value),
            "RRULE" => self.rule = Some(rule(value)),
            "EXDATE" => self.except.extend(value.split(',').filter_map(|v| stamp(v, date_only))),
            "RECURRENCE-ID" => self.recurrence = stamp(value, date_only),
            "STATUS" => self.cancelled = value.eq_ignore_ascii_case("CANCELLED"),
            _ => {}
        }
    }

    /// The event, and the original start of the occurrence it replaces.
    fn finish(self) -> Option<(Event, Option<Stamp>)> {
        let start = self.start?;
        if self.cancelled {
            return None;
        }
        let length = match (self.end, self.duration) {
            (Some(end), _) if end.utc == start.utc => end.time.epoch_seconds() - start.time.epoch_seconds(),
            (_, Some(duration)) => duration,
            _ if start.date_only => DAY,
            _ => 0,
        };
        let event = Event {
            uid: self.uid,
            summary: self.summary,
            start,
            length: length.max(0),
            location: self.location,
            description: self.description,
            url: self.url,
            conference: self.conference,
            rule: self.rule.flatten(),
            except: self.except,
        };
        Some((event, self.recurrence))
    }
}

/// Joins folded lines (a line starting with a space or tab continues the one before).
fn unfold(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        match (line.strip_prefix([' ', '\t']), lines.last_mut()) {
            (Some(rest), Some(last)) => last.push_str(rest),
            _ => lines.push(line.to_string()),
        }
    }
    lines
}

/// A property's parameters, keys in upper case: `TZID`, `VALUE` …
type Params = Vec<(String, String)>;

/// `NAME;PARAM=value:VALUE` as upper-case name, upper-case-keyed parameters and value.
fn property(line: &str) -> Option<(String, Params, &str)> {
    let mut quoted = false;
    let colon = line.char_indices().find(|&(_, c)| {
        quoted ^= c == '"';
        c == ':' && !quoted
    })?;
    let (head, value) = (&line[..colon.0], &line[colon.0 + 1..]);
    let mut parts = head.split(';');
    let name = parts.next()?.trim().to_ascii_uppercase();
    let params = parts
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.trim().to_ascii_uppercase(), v.trim_matches('"').to_string()))
        .collect();
    Some((name, params, value))
}

/// Text values escape `\\`, `\;`, `\,` and line breaks (`\n`).
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out.trim().to_string()
}

/// `20261224`, `20261224T093000` or `20261224T093000Z`.
fn stamp(value: &str, date_only: bool) -> Option<Stamp> {
    let value = value.trim();
    let number = |range: std::ops::Range<usize>| value.get(range)?.parse::<u16>().ok();
    let (year, month, day) = (number(0..4)?, number(4..6)? as u8, number(6..8)? as u8);
    if date_only || value.len() == 8 {
        let time = LocalTime::on_date(year, month, day, 0, 0)?;
        return Some(Stamp { time, utc: false, date_only: true });
    }
    if value.as_bytes().get(8) != Some(&b'T') {
        return None;
    }
    let (hour, minute) = (number(9..11)? as u8, number(11..13)? as u8);
    let time = LocalTime::on_date(year, month, day, hour, minute)?;
    Some(Stamp { time, utc: value.ends_with(['Z', 'z']), date_only: false })
}

/// `P1D`, `PT1H30M`, `P1W` in seconds; None for negative or broken ones.
fn duration(value: &str) -> Option<i64> {
    let rest = value.trim().strip_prefix('+').unwrap_or(value.trim()).strip_prefix('P')?;
    let (mut seconds, mut number) = (0i64, None::<i64>);
    let mut in_time = false;
    for c in rest.chars() {
        match c {
            '0'..='9' => number = Some(number.unwrap_or(0).checked_mul(10)? + i64::from(c as u8 - b'0')),
            'T' => in_time = true,
            _ => {
                let factor = match (c, in_time) {
                    ('W', false) => 7 * DAY,
                    ('D', false) => DAY,
                    ('H', true) => 3600,
                    ('M', true) => 60,
                    ('S', true) => 1,
                    _ => return None,
                };
                seconds += number.take()? * factor;
            }
        }
    }
    number.is_none().then_some(seconds)
}

/// An `RRULE` value; None when it uses parts Mochi does not follow.
fn rule(value: &str) -> Option<Rule> {
    let mut rule = Rule { freq: Freq::Daily, interval: 1, count: None, until: None, by_day: Vec::new() };
    let mut freq = None;
    for part in value.split(';') {
        let (key, value) = part.split_once('=')?;
        match key.trim().to_ascii_uppercase().as_str() {
            "FREQ" => {
                freq = Some(match value.to_ascii_uppercase().as_str() {
                    "DAILY" => Freq::Daily,
                    "WEEKLY" => Freq::Weekly,
                    "MONTHLY" => Freq::Monthly,
                    "YEARLY" => Freq::Yearly,
                    _ => return None,
                })
            }
            "INTERVAL" => rule.interval = value.parse().ok().filter(|&i| i > 0)?,
            "COUNT" => rule.count = Some(value.parse().ok()?),
            "UNTIL" => {
                let until = stamp(value, false)?;
                // A date means up to the end of that day.
                rule.until = Some(match until.date_only {
                    true => Stamp { time: until.time.plus_seconds(DAY - 1), ..until },
                    false => until,
                });
            }
            "BYDAY" => {
                for day in value.split(',') {
                    let day = day.trim().to_ascii_uppercase();
                    let index = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"].iter().position(|d| *d == day)?;
                    rule.by_day.push(index as u8);
                }
            }
            "WKST" => {}
            _ => return None,
        }
    }
    rule.freq = freq?;
    // BYDAY only means a set of weekdays for weekly rules.
    (rule.by_day.is_empty() || rule.freq == Freq::Weekly).then_some(rule)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(iso: &str) -> LocalTime {
        LocalTime { utc_offset_minutes: 60, ..LocalTime::from_iso(iso).unwrap() }
    }

    fn calendar(events: &str) -> String {
        format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{events}END:VCALENDAR\r\n")
    }

    /// Starts of `event` in December 2026, seen from a clock one hour ahead of UTC.
    fn december(event: &Event) -> Vec<String> {
        let now = at("2026-12-16T10:00");
        event.occurrences(&at("2026-12-01T00:00"), &at("2027-01-01T00:00"), &now).iter().map(|o| o.0.to_iso()).collect()
    }

    #[test]
    fn reads_an_event() {
        let text = calendar(concat!(
            "BEGIN:VEVENT\r\nUID:1\r\nSUMMARY:Team stand-up\\, daily\r\n",
            "DTSTART;TZID=Europe/Warsaw:20261216T093000\r\nDTEND;TZID=Europe/Warsaw:20261216T094500\r\n",
            "LOCATION:Room 4\r\nDESCRIPTION:Join at https://teams.microsoft.com/l/meetup-join/abc\r\n",
            " def\\nThanks.\r\n",
            "BEGIN:VALARM\r\nDESCRIPTION:Reminder\r\nTRIGGER:-PT10M\r\nEND:VALARM\r\nEND:VEVENT\r\n",
        ));
        let events = parse(&text);
        assert_eq!(events.len(), 1);
        let event = &events[0];
        assert_eq!(event.summary, "Team stand-up, daily");
        assert_eq!(event.description, "Join at https://teams.microsoft.com/l/meetup-join/abcdef\nThanks.");
        assert_eq!((event.start.time.to_iso(), event.length, event.all_day()), ("2026-12-16T09:30".into(), 900, false));
        assert_eq!(event.link(), Some("https://teams.microsoft.com/l/meetup-join/abcdef"));
        let starts = event.occurrences(&at("2026-12-16T00:00"), &at("2026-12-17T00:00"), &at("2026-12-16T08:00"));
        assert_eq!(
            starts.iter().map(|(s, e)| (s.to_iso(), e.to_iso())).collect::<Vec<_>>(),
            [("2026-12-16T09:30".to_string(), "2026-12-16T09:45".to_string())]
        );
        assert_eq!(starts[0].0.utc_offset_minutes, 60);
    }

    #[test]
    fn the_meeting_is_found_among_other_links() {
        let one = |lines: &str| {
            let event = format!("BEGIN:VEVENT\r\nDTSTART:20261216T093000\r\n{lines}END:VEVENT\r\n");
            parse(&calendar(&event)).remove(0)
        };
        let both = |event: &Event| (event.meeting().map(String::from), event.link().map(String::from));
        let some = |url: &str| Some(url.to_string());

        let agenda =
            one("DESCRIPTION:Agenda: https://docs.example.com/a\\nJoin: https://us02web.zoom.us/j/1?pwd=x\r\n");
        assert_eq!(
            both(&agenda),
            (some("https://us02web.zoom.us/j/1?pwd=x"), some("https://us02web.zoom.us/j/1?pwd=x"))
        );
        let google = one("URL:https://example.com/e\r\nX-GOOGLE-CONFERENCE:https://meet.google.com/abc-defg-hij\r\n");
        assert_eq!(both(&google).0, some("https://meet.google.com/abc-defg-hij"));
        let plain = one("URL:https://example.com/e\r\nLOCATION:https://notzoom.us/map\r\n");
        assert_eq!(both(&plain), (None, some("https://example.com/e")));
    }

    #[test]
    fn utc_dates_and_urls() {
        let text = calendar(concat!(
            "BEGIN:VEVENT\nSUMMARY:Call\nDTSTART:20261216T230000Z\nDURATION:PT1H30M\nURL:https://example.com/x\nEND:VEVENT\n",
            "BEGIN:VEVENT\nSUMMARY:Holiday\nDTSTART;VALUE=DATE:20261224\nDTEND;VALUE=DATE:20261227\nEND:VEVENT\n",
            "BEGIN:VEVENT\nSUMMARY:Gone\nDTSTART:20261218T100000\nSTATUS:CANCELLED\nEND:VEVENT\n",
            "BEGIN:VEVENT\nSUMMARY:No start\nEND:VEVENT\n",
        ));
        let events = parse(&text);
        assert_eq!(events.iter().map(|e| e.summary.as_str()).collect::<Vec<_>>(), ["Call", "Holiday"]);
        assert_eq!(december(&events[0]), ["2026-12-17T00:00"], "23:00 UTC is midnight an hour east");
        assert_eq!(events[0].link(), Some("https://example.com/x"));
        assert!(events[1].all_day());
        assert_eq!(events[1].length, 3 * DAY);
        // A three-day holiday overlaps a window that starts on its second day.
        let now = at("2026-12-25T10:00");
        assert_eq!(events[1].occurrences(&at("2026-12-25T00:00"), &at("2026-12-26T00:00"), &now).len(), 1);
        assert_eq!(events[1].occurrences(&at("2026-12-27T00:00"), &at("2026-12-28T00:00"), &now).len(), 0);
    }

    #[test]
    fn repeats_daily_with_count_and_exceptions() {
        let text = calendar(concat!(
            "BEGIN:VEVENT\nUID:s\nSUMMARY:Standup\nDTSTART:20261214T093000\nDTEND:20261214T094500\n",
            "RRULE:FREQ=DAILY;COUNT=5\nEXDATE:20261215T093000\nEND:VEVENT\n",
            "BEGIN:VEVENT\nUID:s\nRECURRENCE-ID:20261217T093000\nSUMMARY:Standup (late)\n",
            "DTSTART:20261217T110000\nEND:VEVENT\n",
        ));
        let events = parse(&text);
        assert_eq!(december(&events[0]), ["2026-12-14T09:30", "2026-12-16T09:30", "2026-12-18T09:30"]);
        assert_eq!(december(&events[1]), ["2026-12-17T11:00"]);
    }

    #[test]
    fn repeats_weekly_on_days() {
        let text = calendar(concat!(
            "BEGIN:VEVENT\nSUMMARY:Gym\nDTSTART:20261102T180000\n",
            "RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,TH;UNTIL=20261220T235959Z\nEND:VEVENT\n",
        ));
        let events = parse(&text);
        // Fortnights from the week of 2 November: 30 Nov, 14 Dec, 28 Dec (past UNTIL).
        assert_eq!(december(&events[0]), ["2026-12-03T18:00", "2026-12-14T18:00", "2026-12-17T18:00"]);
    }

    #[test]
    fn repeats_monthly_and_yearly() {
        let text = calendar(concat!(
            "BEGIN:VEVENT\nSUMMARY:Rent\nDTSTART;VALUE=DATE:20250131\nRRULE:FREQ=MONTHLY\nEND:VEVENT\n",
            "BEGIN:VEVENT\nSUMMARY:Birthday\nDTSTART;VALUE=DATE:19901224\nRRULE:FREQ=YEARLY\nEND:VEVENT\n",
            "BEGIN:VEVENT\nSUMMARY:Leap\nDTSTART:20240229T120000\nRRULE:FREQ=YEARLY;COUNT=3\nEND:VEVENT\n",
            "BEGIN:VEVENT\nSUMMARY:Second Tuesday\nDTSTART:20261208T100000\nRRULE:FREQ=MONTHLY;BYDAY=2TU\nEND:VEVENT\n",
        ));
        let events = parse(&text);
        assert_eq!(december(&events[0]), ["2026-12-31T00:00"]);
        let now = at("2026-12-16T10:00");
        let november = events[0].occurrences(&at("2026-11-01T00:00"), &at("2026-12-01T00:00"), &now);
        assert!(november.is_empty(), "no 31 November");
        assert_eq!(december(&events[1]), ["2026-12-24T00:00"]);
        let leap = events[2].occurrences(&at("2024-01-01T00:00"), &at("2040-01-01T00:00"), &now);
        assert_eq!(leap.iter().map(|o| o.0.year).collect::<Vec<_>>(), [2024, 2028, 2032], "COUNT skips 29 Feb gaps");
        assert_eq!(events[3].rule, None, "an unsupported rule shows only the first occurrence");
        assert_eq!(december(&events[3]), ["2026-12-08T10:00"]);
    }

    #[test]
    fn reads_values() {
        assert_eq!(duration("PT1H30M"), Some(5400));
        assert_eq!(duration("P1W"), Some(7 * DAY));
        assert_eq!(duration("P1DT2H"), Some(DAY + 7200));
        assert_eq!(duration("-PT5M"), None);
        assert_eq!(duration("PT5"), None);
        assert_eq!(unescape("a\\;b\\\\c\\Nd"), "a;b\\c\nd");
        assert_eq!(links("see (https://x.org/a?b=1).").collect::<Vec<_>>(), ["https://x.org/a?b=1"]);
        assert_eq!(links("http://a, <https://b> http://c").collect::<Vec<_>>(), ["http://a", "https://b", "http://c"]);
        assert_eq!(links("no link").next(), None);
        let (name, params, value) = property("DTSTART;TZID=\"America/New_York\":20261216T093000").unwrap();
        assert_eq!((name.as_str(), params[0].1.as_str(), value), ("DTSTART", "America/New_York", "20261216T093000"));
        assert_eq!(stamp("2026121", false), None);
        assert!(stamp("20261216", false).unwrap().date_only);
    }
}
