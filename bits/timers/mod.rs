//! The timers Bit: a countdown, a stopwatch and focus sessions with breaks, all counted from the clock's ticks.

mod config;
mod logic;
mod view;

use mochi_core::command::Invocation;
use mochi_core::events::{Event, Need};
use mochi_core::time::{FOCUS_LENGTHS, LocalTime};
use mochi_ui::{Node, glyph};

use crate::bit::{Activity, Art, Bit, BitContext, Glance, Kind, Level, Tile};
use crate::options::{OptionError, Options};
use logic::{Focus, Lengths, Phase, Stopwatch, Timer};

pub const KIND: Kind = Kind {
    name: "timers",
    summary: "A countdown timer, a stopwatch and focus sessions with breaks",
    create,
    sample: || {
        let start = LocalTime {
            year: 2026,
            month: 12,
            day: 16,
            weekday: 3,
            hour: 9,
            minute: 41,
            second: 0,
            utc_offset_minutes: 60,
        };
        let command = |name: &str, arg: Option<&str>| {
            let name = format!("bit.timers.{name}");
            Event::Command(arg.map_or_else(|| Invocation::new(&name), |arg| Invocation::with_arg(&name, arg)))
        };
        vec![
            Event::Time(start),
            command("start", Some("5m")),
            command("stopwatch_start", None),
            Event::Time(start.plus_seconds(1)),
            Event::Time(start.plus_seconds(29)),
        ]
    },
};

fn create(options: &Options, ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    Ok(Box::new(Timers::new(ctx.id, config::read(options)?)))
}

struct Timers {
    id: String,
    lengths: Lengths,
    /// The lengths of the focus series under way, whose sessions may be longer or shorter than usual.
    series: Lengths,
    /// Seconds since 1970 UTC at the last `Event::Time`; UTC so a daylight-saving change does not move timers.
    now: Option<i64>,
    timer: Timer,
    stopwatch: Stopwatch,
    focus: Option<Focus>,
    /// The timer's text field.
    draft: String,
    /// The last `start` text was not a length.
    bad_draft: bool,
    peek: Option<String>,
}

/// One running thing as the Blob and the Bar show it.
struct Running {
    icon: char,
    /// For the Blob when it comes first, e.g. `Focus 18:22 · 2/4`.
    full: String,
    /// For the Bar, or the Blob when something else comes first, e.g. `Focus 18:22`.
    short: String,
    level: Level,
}

impl Timers {
    fn new(id: &str, lengths: Lengths) -> Self {
        Self {
            id: id.to_string(),
            lengths,
            series: lengths,
            now: None,
            timer: Timer::Idle,
            stopwatch: Stopwatch::default(),
            focus: None,
            draft: String::new(),
            bad_draft: false,
            peek: None,
        }
    }

    fn now(&self) -> i64 {
        self.now.unwrap_or_default()
    }

    /// The last known time when ticks are coming in (something counts), so it is at most a tick old; otherwise
    /// None, and whatever starts now begins at the next tick.
    fn fresh(&self) -> Option<i64> {
        let ticking =
            self.timer.counting() || self.stopwatch.span.counting() || self.focus.is_some_and(|f| f.counting());
        self.now.filter(|_| ticking)
    }

    fn running(&self) -> bool {
        self.timer.running() || self.stopwatch.span.running() || self.focus.is_some()
    }

    /// What the looks show of the clock, to tell whether a tick changed anything.
    fn shown(&self) -> (Option<i64>, i64, Option<(Phase, u8, i64)>) {
        let now = self.now();
        let focus = self.focus.map(|f| (f.phase, f.round, f.left(now, &self.series)));
        (self.timer.left(now), self.stopwatch.elapsed(now), focus)
    }

    fn focus_labels(&self, focus: &Focus) -> (String, String) {
        let left = logic::clock(focus.left(self.now(), &self.series));
        match focus.phase {
            Phase::Focus => (format!("Focus {left} · {}/{}", focus.round, self.series.rounds), format!("Focus {left}")),
            Phase::ShortBreak => (format!("Break {left}"), format!("Break {left}")),
            Phase::LongBreak => (format!("Long break {left}"), format!("Break {left}")),
        }
    }

    /// Running things, most important first: the timer, focus sessions, then the stopwatch.
    fn running_list(&self) -> Vec<Running> {
        let now = self.now();
        let mut out = Vec::new();
        if let Some(left) = self.timer.left(now).filter(|_| self.timer.running()) {
            let time = logic::clock(left);
            out.push(Running { icon: glyph::CLOCK, full: time.clone(), short: time, level: Level::Running });
        }
        if let Some(focus) = &self.focus {
            let (full, short) = self.focus_labels(focus);
            let icon = if focus.phase == Phase::Focus { glyph::BELL_OFF } else { glyph::BELL };
            out.push(Running { icon, full, short, level: Level::Running });
        }
        if self.stopwatch.span.running() {
            let time = logic::clock(self.stopwatch.elapsed(now));
            out.push(Running { icon: glyph::STOPWATCH, full: time.clone(), short: time, level: Level::Ambient });
        }
        out
    }

    /// Moves everything on to `now`; true when a timer ended or a focus phase changed (and left a peek).
    fn tick(&mut self, now: i64) -> bool {
        self.now = Some(now);
        let mut news = None;
        if let Some(total) = self.timer.tick(now) {
            news = Some(format!("Timer done · {}", logic::words(total)));
        }
        self.stopwatch.tick(now);
        if let Some(focus) = &mut self.focus
            && focus.tick(now, &self.series)
        {
            let phase = match focus.phase {
                Phase::Focus => format!("Back to focus · {}/{}", focus.round, self.series.rounds),
                phase => format!("Break time · {}", logic::words(phase.length(&self.series))),
            };
            if let Some(timer) = &mut news {
                timer.push_str("  ·  ");
                timer.push_str(&phase);
            } else {
                news = Some(phase);
            }
        }
        let happened = news.is_some();
        if happened {
            self.peek = news;
        }
        happened
    }
}

impl Bit for Timers {
    fn title(&self) -> String {
        "Timers".into()
    }

    fn needs(&self) -> Vec<Need> {
        if self.running() { vec![Need::Clock { seconds: true }] } else { Vec::new() }
    }

    fn update(&mut self, event: &Event) -> bool {
        match event {
            Event::Time(time) => {
                let before = self.shown();
                let lap_enabled = self.stopwatch.span.counting();
                let news = self.tick(time.epoch_seconds() - i64::from(time.utc_offset_minutes) * 60);
                news || lap_enabled != self.stopwatch.span.counting() || self.shown() != before
            }
            // Commands come through `command`; as events they only drive `sample`.
            Event::Command(invocation) => {
                let prefix = format!("bit.{}.", self.id);
                match invocation.name.strip_prefix(&prefix) {
                    Some(name) => self.command(name, invocation.arg.as_deref()),
                    None => false,
                }
            }
            _ => false,
        }
    }

    fn glance(&self) -> Vec<Glance> {
        let tile = |icon, title: &str, line: Option<String>, otherwise: &str, left: f32| {
            let idle = line.is_none();
            let line = line.unwrap_or_else(|| otherwise.into());
            Glance::Tile(Tile { line, idle, art: Art::Ring(left), ..Tile::new(icon, title) })
        };
        let share = |left: i64, whole: i64| left as f32 / whole.max(1) as f32;
        let now = self.now();
        let timer_left = self.timer.left(now).zip(self.timer.total()).map_or(0.0, |(left, total)| share(left, total));
        let timer = self.timer.left(now).map(|left| {
            let paused = if self.timer.paused() { " · paused" } else { "" };
            format!("{}{paused}", logic::clock(left))
        });
        let focus = self.focus.as_ref().map(|focus| {
            let label = self.focus_labels(focus).0;
            // The card's name says it already.
            label.strip_prefix("Focus ").map(str::to_owned).unwrap_or(label)
        });
        let focus_left =
            self.focus.map_or(0.0, |focus| share(focus.left(now, &self.series), focus.phase.length(&self.series)));
        // The stopwatch takes the place of a timer that is not set, so there are always two.
        let first = if timer.is_none() && !self.stopwatch.idle() {
            tile(glyph::STOPWATCH, "Stopwatch", Some(logic::clock(self.stopwatch.elapsed(now))), "", 0.0)
        } else {
            tile(glyph::CLOCK, "Timer", timer, "Start one", timer_left)
        };
        vec![first, tile(glyph::BELL_OFF, "Focus", focus, "Start a session", focus_left)]
    }

    fn focusing(&self) -> bool {
        self.focus.is_some_and(|f| f.phase == Phase::Focus)
    }

    fn closed(&self) -> Node {
        let first = self.running_list().into_iter().next();
        view::closed(first)
    }

    fn open(&self) -> Option<Node> {
        Some(view::open(&view::Clocks {
            id: &self.id,
            now: self.now(),
            timer: &self.timer,
            draft: &self.draft,
            bad_draft: self.bad_draft,
            stopwatch: &self.stopwatch,
            focus: self.focus,
            lengths: if self.focus.is_some() { &self.series } else { &self.lengths },
        }))
    }

    fn tooltip(&self) -> Option<String> {
        let now = self.now();
        let mut lines = Vec::new();
        if let Some(left) = self.timer.left(now) {
            let paused = if self.timer.paused() { " (paused)" } else { "" };
            lines.push(format!("Timer {} left{paused}", logic::clock(left)));
        }
        if let Some(focus) = &self.focus {
            lines.push(self.focus_labels(focus).0);
        }
        if !self.stopwatch.idle() {
            lines.push(format!("Stopwatch {}", logic::clock(self.stopwatch.elapsed(now))));
        }
        Some(if lines.is_empty() { "Timers".into() } else { lines.join("\n") })
    }

    fn command(&mut self, name: &str, arg: Option<&str>) -> bool {
        let fresh = self.fresh();
        let now = self.now();
        match name {
            "draft" => {
                let text = arg.unwrap_or_default();
                if !text.is_empty() {
                    self.bad_draft = false;
                }
                if self.draft == text {
                    return false;
                }
                self.draft = text.to_string();
                true
            }
            "start" | "add" => {
                let text = arg.unwrap_or(self.draft.as_str());
                let Some(seconds) = logic::parse(text) else {
                    // Only the text field's own submit explains itself; a bad script argument changes nothing.
                    let explain = name == "start" && !text.trim().is_empty() && text.trim() == self.draft.trim();
                    let changed = explain && !self.bad_draft;
                    self.bad_draft |= explain;
                    return changed;
                };
                if name == "start" {
                    self.timer.start(seconds, fresh);
                    self.draft.clear();
                } else {
                    self.timer.add(seconds, fresh);
                }
                self.bad_draft = false;
                true
            }
            "pause" => self.timer.pause(now),
            "resume" => self.timer.resume(fresh),
            "reset" => self.timer.reset(),
            "stopwatch_start" => self.stopwatch.start(fresh),
            "stopwatch_pause" => self.stopwatch.pause(now),
            "stopwatch_lap" => self.stopwatch.lap(now),
            "stopwatch_reset" => self.stopwatch.reset(),
            "focus_start" => {
                let focus = match arg {
                    None => self.lengths.focus,
                    Some(text) => match logic::parse(text).filter(|length| FOCUS_LENGTHS.contains(length)) {
                        Some(length) => length,
                        None => return false,
                    },
                };
                self.series = Lengths { focus, ..self.lengths };
                self.focus = Some(Focus::new(fresh));
                true
            }
            "focus_skip" => match &mut self.focus {
                Some(focus) => {
                    focus.skip(fresh, &self.series);
                    true
                }
                None => false,
            },
            "focus_stop" => self.focus.take().is_some(),
            _ => false,
        }
    }

    fn live(&self) -> Option<Activity> {
        let mut list = self.running_list().into_iter();
        let first = list.next()?;
        let level = first.level;
        Some(Activity { look: view::live(first, list), level })
    }

    fn take_peek(&mut self) -> Option<Activity> {
        self.peek.take().map(|text| Activity { look: view::peek(text), level: Level::Alert })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bit(options: &str) -> Box<dyn Bit> {
        let locale = mochi_core::time::LocaleNames::english();
        create(&toml::from_str(options).unwrap(), &BitContext { id: "timers", locale: &locale }).unwrap()
    }

    fn at(year: u16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> Event {
        Event::Time(LocalTime { year, month, day, hour, minute, second, utc_offset_minutes: 60, ..Default::default() })
    }

    /// `at` for 2026-12-16, `seconds` after 09:00:00.
    fn tick(seconds: i64) -> Event {
        let nine = LocalTime { year: 2026, month: 12, day: 16, hour: 9, ..Default::default() };
        Event::Time(nine.plus_seconds(seconds))
    }

    fn live_texts(bit: &dyn Bit) -> Option<(Vec<String>, Level)> {
        bit.live().map(|a| (a.look.texts().into_iter().map(String::from).collect(), a.level))
    }

    #[test]
    fn the_sample_leaves_a_timer_running() {
        let mut bit = bit("");
        for event in (KIND.sample)() {
            bit.update(&event);
        }
        assert_eq!(bit.closed().texts(), ["4:32"]);
        assert_eq!(live_texts(bit.as_ref()), Some((vec!["4:32".into(), "0:28".into()], Level::Running)));
        assert!(bit.open().unwrap().texts().contains(&"4:32"));
    }

    #[test]
    fn starts_before_any_time_begin_at_the_next_tick() {
        let mut bit = bit("");
        assert!(bit.command("start", Some("5m")));
        assert_eq!(bit.closed().texts(), ["5:00"]);
        bit.update(&tick(0));
        bit.update(&tick(10));
        assert_eq!(bit.closed().texts(), ["4:50"]);
    }

    #[test]
    fn counts_down_across_a_minute_and_a_day() {
        let mut bit = bit("");
        bit.update(&at(2026, 12, 31, 23, 59, 30));
        bit.command("start", Some("90s"));
        bit.update(&at(2026, 12, 31, 23, 59, 30));
        assert!(bit.update(&at(2026, 12, 31, 23, 59, 59)));
        assert_eq!(bit.closed().texts(), ["1:01"]);
        assert!(bit.update(&at(2027, 1, 1, 0, 0, 10)));
        assert_eq!(bit.closed().texts(), ["0:50"]);
        // Seconds-only and minute ticks may both arrive for the same second.
        assert!(!bit.update(&at(2027, 1, 1, 0, 0, 10)));
    }

    #[test]
    fn pausing_keeps_the_time_left_exactly() {
        let mut bit = bit("");
        bit.update(&tick(0));
        bit.command("start", Some("5m"));
        bit.update(&tick(1));
        bit.update(&tick(101));
        assert!(bit.command("pause", None));
        assert!(!bit.update(&tick(102)));
        assert_eq!(bit.needs(), []);
        assert_eq!(live_texts(bit.as_ref()), None, "a paused timer is not live");
        bit.update(&tick(5_000));
        assert!(bit.command("resume", None));
        bit.update(&tick(9_000));
        assert!(bit.tooltip().unwrap().starts_with("Timer 3:20 left"));
        bit.update(&tick(9_020));
        assert_eq!(bit.closed().texts(), ["3:00"]);
        assert!(bit.command("add", Some("1m")));
        assert_eq!(bit.closed().texts(), ["4:00"]);
    }

    #[test]
    fn a_finished_timer_peeks_once() {
        let mut bit = bit("");
        bit.update(&tick(0));
        bit.command("start", Some("5m"));
        bit.update(&tick(0));
        assert_eq!(bit.take_peek(), None);
        assert!(bit.update(&tick(300)));
        let peek = bit.take_peek().unwrap();
        assert_eq!((peek.look.texts(), peek.level), (vec!["Timer done · 5 min"], Level::Alert));
        assert_eq!(bit.take_peek(), None);
        assert!(!bit.update(&tick(301)));
        assert_eq!(bit.take_peek(), None);
        assert_eq!(bit.live(), None);
        assert!(bit.open().unwrap().texts().contains(&"Done · 5 min"));
        assert_eq!(bit.needs(), []);
    }

    #[test]
    fn a_single_round_plan_shows_the_break_that_will_run() {
        let mut bit = bit("rounds = 1\nshort_break = \"2m\"\nlong_break = \"7m\"");
        let open = bit.open().unwrap();
        assert!(open.texts().iter().any(|t| t.contains("7 min break")));
        assert!(!open.texts().iter().any(|t| t.contains("2 min break")));
        bit.command("focus_start", None);
        bit.command("focus_skip", None);
        assert_eq!(bit.closed().texts(), ["Break 7:00"]);
    }

    #[test]
    fn focus_card_tracks_each_phase_against_its_own_length() {
        let mut bit = bit("focus = \"2m\"\nshort_break = \"1m\"\nlong_break = \"3m\"\nrounds = 2");
        bit.command("focus_start", None);
        bit.update(&tick(0));
        for (seconds, phase, round, remaining) in [
            (60, "Focus", "Round 1 of 2", "1:00"),
            (150, "Break", "Round 1 of 2", "0:30"),
            (240, "Focus", "Round 2 of 2", "1:00"),
            (390, "Long break", "Round 2 of 2", "1:30"),
        ] {
            bit.update(&tick(seconds));
            let open = bit.open().unwrap();
            let texts = open.texts();
            assert!(texts.contains(&phase) && texts.contains(&round) && texts.contains(&remaining));
            let mut progress = None;
            open.visit(&mut |node| {
                if let Node::Ring { value, .. } = node {
                    progress = Some(*value);
                }
            });
            assert_eq!(progress, Some(0.5));
        }
    }

    #[test]
    fn the_timer_has_the_ring_before_a_focus_session() {
        let ringed = |bit: &dyn Bit| {
            let mut found = Vec::new();
            bit.open().unwrap().visit(&mut |node| {
                if let Node::Ring { content, .. } = node {
                    found.extend(content.texts().into_iter().map(String::from));
                }
            });
            found
        };
        let mut bit = bit("");
        assert!(ringed(bit.as_ref()).is_empty());
        bit.command("focus_start", None);
        bit.update(&tick(0));
        assert_eq!(ringed(bit.as_ref()), ["25:00"]);
        bit.command("start", Some("5m"));
        bit.command("pause", None);
        let open = bit.open().unwrap();
        assert_eq!(ringed(bit.as_ref()), ["5:00"]);
        assert!(open.texts().contains(&"25:00") && open.texts().contains(&"Paused · of 5 min"));
        // The session can still be ended from its row.
        assert!(open.actions().contains(&mochi_core::command::Action::command("bit.timers.focus_stop")));
        bit.command("reset", None);
        assert_eq!(ringed(bit.as_ref()), ["25:00"]);
    }

    #[test]
    fn simultaneous_alerts_keep_the_timer_and_the_break() {
        let mut bit = bit("");
        bit.command("start", Some("25m"));
        bit.command("focus_start", None);
        bit.update(&tick(0));
        bit.update(&tick(1500));
        let peek = bit.take_peek().unwrap();
        let text = peek.look.texts().concat();
        assert!(text.contains("Timer done") && text.contains("Break time"));
        assert!(!bit.focusing());
    }

    #[test]
    fn a_focus_length_given_lasts_for_its_series_only() {
        let mut bit = bit("");
        bit.update(&tick(0));
        for bad in ["soon", "30s", "5h"] {
            assert!(!bit.command("focus_start", Some(bad)), "{bad}");
        }
        assert!(bit.command("focus_start", Some("2700s")));
        bit.update(&tick(0));
        assert_eq!(bit.closed().texts(), ["Focus 45:00"]);
        bit.update(&tick(2700));
        assert_eq!(bit.closed().texts(), ["Break 5:00"]);
        bit.update(&tick(3000));
        assert_eq!(bit.closed().texts(), ["Focus 45:00"], "the next session is as long");
        assert!(bit.command("focus_start", None));
        assert!(bit.closed().texts()[0].starts_with("Focus 25:00"));
    }

    #[test]
    fn focus_sessions_cycle_and_announce_each_phase() {
        let mut bit = bit("rounds = 2");
        bit.update(&tick(0));
        assert!(!bit.focusing());
        assert!(bit.command("focus_start", None));
        assert!(bit.focusing(), "other Bits keep quiet during focus");
        bit.update(&tick(0));
        bit.update(&tick(98));
        assert_eq!(live_texts(bit.as_ref()), Some((vec!["Focus 23:22 · 1/2".into()], Level::Running)));
        let peek = |bit: &mut Box<dyn Bit>, at: i64| {
            bit.update(&tick(at));
            bit.take_peek().map(|p| p.look.texts().concat())
        };
        assert_eq!(peek(&mut bit, 1500).as_deref(), Some("Break time · 5 min"));
        assert_eq!(peek(&mut bit, 1501), None);
        assert_eq!(bit.closed().texts(), ["Break 4:59"]);
        assert!(!bit.focusing(), "breaks are not quiet");
        assert_eq!(peek(&mut bit, 1800).as_deref(), Some("Back to focus · 2/2"));
        assert_eq!(peek(&mut bit, 3300).as_deref(), Some("Break time · 15 min"));
        assert!(bit.tooltip().unwrap().starts_with("Long break 15:00"));
        assert_eq!(peek(&mut bit, 4200).as_deref(), Some("Back to focus · 1/2"));
        assert!(bit.command("focus_skip", None));
        assert_eq!(bit.closed().texts(), ["Break 5:00"]);
        assert!(bit.command("focus_stop", None));
        assert!(!bit.focusing());
        assert!(!bit.command("focus_skip", None));
        assert_eq!(bit.needs(), []);
    }

    #[test]
    fn needs_the_clock_only_while_something_runs() {
        let mut bit = bit("");
        assert_eq!(bit.needs(), []);
        assert!(!bit.update(&tick(0)), "an idle tick changes nothing");
        bit.command("stopwatch_start", None);
        assert_eq!(bit.needs(), [Need::Clock { seconds: true }]);
        assert!(bit.update(&tick(1)), "the first tick enables Lap");
        assert!(bit.open().unwrap().texts().contains(&"Lap"));
        bit.update(&tick(61));
        assert!(bit.command("stopwatch_lap", None));
        assert_eq!(live_texts(bit.as_ref()), Some((vec!["1:00".into()], Level::Ambient)));
        bit.command("stopwatch_pause", None);
        assert_eq!(bit.needs(), []);
        assert!(bit.open().unwrap().texts().contains(&"Lap 1   1:00"));
        assert!(bit.command("stopwatch_reset", None));
        assert!(!bit.command("stopwatch_reset", None));
        bit.command("start", Some("1m"));
        assert_eq!(bit.needs(), [Need::Clock { seconds: true }]);
        bit.command("reset", None);
        assert_eq!(bit.needs(), []);
    }

    #[test]
    fn the_text_field_starts_a_timer_or_explains() {
        let mut bit = bit("");
        let actions = bit.open().unwrap().actions();
        assert!(actions.contains(&mochi_core::command::Action::command("bit.timers.draft")));
        assert!(actions.contains(&mochi_core::command::Action::command("bit.timers.start")));
        assert!(!bit.command("start", Some("never")), "a bad script argument isn't a field error");
        assert!(!bit.open().unwrap().texts().iter().any(|t| t.starts_with("Try ")));
        assert!(bit.command("draft", Some("soon")));
        // Enter: submit with the text, then clear the field.
        assert!(bit.command("start", Some("soon")));
        bit.command("draft", None);
        assert!(bit.open().unwrap().texts().iter().any(|t| t.starts_with("Try ")));
        bit.command("draft", Some("1h 30m"));
        assert!(bit.command("start", Some("1h 30m")));
        bit.command("draft", None);
        assert_eq!(bit.closed().texts(), ["1:30:00"]);
        assert!(!bit.open().unwrap().texts().iter().any(|t| t.starts_with("Try ")));
        assert!(!bit.command("add", Some("never")));
    }
}
