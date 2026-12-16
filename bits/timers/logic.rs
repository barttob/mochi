//! Timer, stopwatch and focus-session arithmetic in whole seconds, moved on only by the clock's ticks.

use mochi_core::time::parse_duration;

/// The longest timer the text field takes: a day.
pub const LONGEST: i64 = 24 * 3600;

/// How many laps the stopwatch keeps.
pub const LAPS: usize = 5;

/// Seconds that count while running: those banked by earlier runs plus the current run's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    banked: i64,
    run: Run,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Run {
    #[default]
    Stopped,
    /// Started, but the last known time may be stale, so counting begins at the next tick.
    Waiting,
    /// Counting since this moment (seconds since 1970 UTC).
    Since(i64),
}

impl Span {
    pub fn elapsed(&self, now: i64) -> i64 {
        self.banked + if let Run::Since(start) = self.run { (now - start).max(0) } else { 0 }
    }

    pub fn running(&self) -> bool {
        self.run != Run::Stopped
    }

    /// Running with a known start, so ticks are coming and the last known time is fresh.
    pub fn counting(&self) -> bool {
        matches!(self.run, Run::Since(_))
    }

    /// Starts counting at `now`, or at the next tick when `now` is None.
    fn start(&mut self, now: Option<i64>) {
        if !self.running() {
            self.run = now.map_or(Run::Waiting, Run::Since);
        }
    }

    fn pause(&mut self, now: i64) {
        self.banked = self.elapsed(now);
        self.run = Run::Stopped;
    }

    fn tick(&mut self, now: i64) {
        if self.run == Run::Waiting {
            self.run = Run::Since(now);
        }
    }
}

/// The countdown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Timer {
    #[default]
    Idle,
    /// Counting down (or paused) from `total` seconds.
    Set { total: i64, span: Span },
    /// Ran out; `total` was its length.
    Done { total: i64 },
}

impl Timer {
    /// Seconds left while set.
    pub fn left(&self, now: i64) -> Option<i64> {
        match self {
            Timer::Set { total, span } => Some((total - span.elapsed(now)).max(0)),
            _ => None,
        }
    }

    pub fn running(&self) -> bool {
        matches!(self, Timer::Set { span, .. } if span.running())
    }

    pub fn paused(&self) -> bool {
        matches!(self, Timer::Set { span, .. } if !span.running())
    }

    pub fn counting(&self) -> bool {
        matches!(self, Timer::Set { span, .. } if span.counting())
    }

    /// Starts a new countdown of `seconds`, replacing any other.
    pub fn start(&mut self, seconds: i64, now: Option<i64>) {
        let mut span = Span::default();
        span.start(now);
        *self = Timer::Set { total: seconds, span };
    }

    /// Adds `seconds` to a set timer, or starts one that long.
    pub fn add(&mut self, seconds: i64, now: Option<i64>) {
        match self {
            Timer::Set { total, .. } => *total = total.saturating_add(seconds),
            _ => self.start(seconds, now),
        }
    }

    pub fn pause(&mut self, now: i64) -> bool {
        match self {
            Timer::Set { span, .. } if span.running() => {
                span.pause(now);
                true
            }
            _ => false,
        }
    }

    pub fn resume(&mut self, now: Option<i64>) -> bool {
        match self {
            Timer::Set { span, .. } if !span.running() => {
                span.start(now);
                true
            }
            _ => false,
        }
    }

    pub fn reset(&mut self) -> bool {
        std::mem::take(self) != Timer::Idle
    }

    /// Moves on to `now`; returns the timer's length when it has just run out.
    pub fn tick(&mut self, now: i64) -> Option<i64> {
        let Timer::Set { total, span } = self else { return None };
        span.tick(now);
        let total = *total;
        (span.counting() && span.elapsed(now) >= total).then(|| {
            *self = Timer::Done { total };
            total
        })
    }
}

/// The stopwatch and its last few laps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stopwatch {
    pub span: Span,
    /// Lap number and length, oldest first; at most `LAPS`.
    laps: Vec<(u32, i64)>,
    /// How many laps were taken and where the last one ended.
    count: u32,
    split: i64,
}

impl Stopwatch {
    pub fn elapsed(&self, now: i64) -> i64 {
        self.span.elapsed(now)
    }

    /// Lap number and length, newest first.
    pub fn laps(&self) -> impl Iterator<Item = (u32, i64)> + '_ {
        self.laps.iter().rev().copied()
    }

    /// Neither running nor holding a time.
    pub fn idle(&self) -> bool {
        *self == Stopwatch::default()
    }

    /// Starts or resumes; false when already running.
    pub fn start(&mut self, now: Option<i64>) -> bool {
        let was = self.span.running();
        self.span.start(now);
        !was
    }

    pub fn pause(&mut self, now: i64) -> bool {
        let was = self.span.running();
        self.span.pause(now);
        was
    }

    /// Notes a lap while counting.
    pub fn lap(&mut self, now: i64) -> bool {
        if !self.span.counting() {
            return false;
        }
        let elapsed = self.elapsed(now);
        self.count += 1;
        self.laps.push((self.count, elapsed - self.split));
        self.split = elapsed;
        if self.laps.len() > LAPS {
            self.laps.remove(0);
        }
        true
    }

    pub fn reset(&mut self) -> bool {
        std::mem::take(self) != Stopwatch::default()
    }

    pub fn tick(&mut self, now: i64) {
        self.span.tick(now);
    }
}

/// How long focus sessions and breaks last, in seconds, and how many sessions come before a long break.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lengths {
    pub focus: i64,
    pub short_break: i64,
    pub long_break: i64,
    pub rounds: u8,
}

impl Default for Lengths {
    fn default() -> Self {
        Self { focus: 25 * 60, short_break: 5 * 60, long_break: 15 * 60, rounds: 4 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Focus,
    ShortBreak,
    LongBreak,
}

impl Phase {
    pub fn length(self, lengths: &Lengths) -> i64 {
        match self {
            Phase::Focus => lengths.focus,
            Phase::ShortBreak => lengths.short_break,
            Phase::LongBreak => lengths.long_break,
        }
    }
}

/// A running series of focus sessions and breaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Focus {
    pub phase: Phase,
    /// Which focus session of the series, from 1 to `rounds`.
    pub round: u8,
    /// When this phase began; None until the next tick.
    start: Option<i64>,
}

impl Focus {
    /// The first focus session, starting at `now` or at the next tick.
    pub fn new(now: Option<i64>) -> Self {
        Self { phase: Phase::Focus, round: 1, start: now }
    }

    pub fn counting(&self) -> bool {
        self.start.is_some()
    }

    pub fn left(&self, now: i64, lengths: &Lengths) -> i64 {
        let length = self.phase.length(lengths);
        self.start.map_or(length, |start| (length - (now - start).max(0)).max(0))
    }

    /// Moves on to `now`, through as many phases as have ended; true when the phase changed.
    pub fn tick(&mut self, now: i64, lengths: &Lengths) -> bool {
        let start = self.start.get_or_insert(now);
        let mut changed = false;
        while now - *start >= self.phase.length(lengths) {
            *start += self.phase.length(lengths);
            (self.phase, self.round) = next(self.phase, self.round, lengths.rounds);
            changed = true;
        }
        changed
    }

    /// Ends this phase early; the next starts at `now`, or at the next tick.
    pub fn skip(&mut self, now: Option<i64>, lengths: &Lengths) {
        (self.phase, self.round) = next(self.phase, self.round, lengths.rounds);
        self.start = now;
    }
}

/// What follows `phase` in round `round`: a long break after every `rounds` focus sessions.
fn next(phase: Phase, round: u8, rounds: u8) -> (Phase, u8) {
    match phase {
        Phase::Focus if round >= rounds => (Phase::LongBreak, round),
        Phase::Focus => (Phase::ShortBreak, round),
        Phase::ShortBreak => (Phase::Focus, round + 1),
        Phase::LongBreak => (Phase::Focus, 1),
    }
}

/// Reads a timer length: `90s`, `5m`, `1h 30m`, `1h30m`, or a plain number of minutes (`25`). Between a second
/// and a day.
pub fn parse(text: &str) -> Option<i64> {
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
    let seconds = if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        text.parse::<i64>().ok()?.checked_mul(60)?
    } else {
        let mut total = 0i64;
        let mut rest = text.as_str();
        while !rest.is_empty() {
            let unit = rest.find(|c: char| !c.is_ascii_digit())?;
            let end = rest[unit..].find(|c: char| c.is_ascii_digit()).map_or(rest.len(), |i| unit + i);
            let piece = parse_duration(&rest[..end]).filter(|d| d.subsec_nanos() == 0)?;
            total = total.checked_add(i64::try_from(piece.as_secs()).ok()?)?;
            rest = &rest[end..];
        }
        total
    };
    (1..=LONGEST).contains(&seconds).then_some(seconds)
}

/// `4:32`, or `1:04:32` from an hour.
pub fn clock(seconds: i64) -> String {
    let s = seconds.max(0);
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// A length in words: `5 min`, `1 h 30 min`, `45 s`.
pub fn words(seconds: i64) -> String {
    let s = seconds.max(0);
    let parts = [(s / 3600, "h"), (s / 60 % 60, "min"), (s % 60, "s")];
    let text: Vec<String> = parts.iter().filter(|(n, _)| *n > 0).map(|(n, unit)| format!("{n} {unit}")).collect();
    if text.is_empty() { "0 s".into() } else { text.join(" ") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_durations() {
        let cases = [("90s", 90), ("5m", 300), ("1h 30m", 5400), ("1h30m", 5400), ("25", 1500), (" 2H ", 7200)];
        for (text, seconds) in cases {
            assert_eq!(parse(text), Some(seconds), "{text}");
        }
        assert_eq!(parse("1m 30s"), Some(90));
        assert_eq!(parse("24h"), Some(LONGEST));
        for bad in ["", "soon", "5x", "m5", "0", "0m", "1h30", "25h", "500ms", "-5", "1440m1s"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn formats_times() {
        assert_eq!(clock(272), "4:32");
        assert_eq!(clock(0), "0:00");
        assert_eq!(clock(-3), "0:00");
        assert_eq!(clock(3872), "1:04:32");
        assert_eq!(words(300), "5 min");
        assert_eq!(words(5400), "1 h 30 min");
        assert_eq!(words(90), "1 min 30 s");
        assert_eq!(words(3600), "1 h");
    }

    #[test]
    fn a_timer_waits_for_a_fresh_time_and_pauses_exactly() {
        let mut timer = Timer::default();
        timer.start(300, None);
        assert_eq!(timer.left(1_000), Some(300), "not counting before a tick");
        assert_eq!(timer.tick(1_000), None);
        assert_eq!(timer.left(1_100), Some(200));
        assert!(timer.pause(1_100));
        assert!(!timer.pause(1_100));
        assert_eq!(timer.left(9_000), Some(200));
        assert!(timer.resume(None));
        timer.tick(9_000);
        assert_eq!(timer.left(9_050), Some(150));
        timer.add(60, Some(9_050));
        assert_eq!(timer.left(9_050), Some(210));
        assert_eq!(timer.tick(9_259), None);
        assert_eq!(timer.tick(9_260), Some(360));
        assert_eq!(timer, Timer::Done { total: 360 });
        assert_eq!(timer.tick(9_261), None);
        assert!(timer.reset());
        assert!(!timer.reset());
    }

    #[test]
    fn a_paused_timer_never_ends() {
        let mut timer = Timer::default();
        timer.start(60, Some(0));
        timer.pause(30);
        assert_eq!(timer.tick(10_000), None);
        assert!(timer.paused());
    }

    #[test]
    fn the_stopwatch_keeps_the_last_laps() {
        let mut watch = Stopwatch::default();
        assert!(watch.idle());
        assert!(!watch.lap(0), "no laps before counting");
        assert!(watch.start(Some(0)));
        assert!(!watch.start(Some(0)));
        for lap in 1..=7 {
            assert!(watch.lap(lap * 10));
        }
        let laps: Vec<_> = watch.laps().collect();
        assert_eq!(laps, [(7, 10), (6, 10), (5, 10), (4, 10), (3, 10)]);
        assert!(watch.pause(75));
        assert!(!watch.lap(80));
        assert_eq!(watch.elapsed(500), 75);
        watch.start(None);
        watch.tick(600);
        assert!(watch.lap(605));
        assert_eq!(watch.laps().next(), Some((8, 10)));
        assert!(watch.reset());
        assert!(watch.idle());
    }

    #[test]
    fn focus_cycles_through_breaks_and_a_long_break() {
        let lengths = Lengths { focus: 1500, short_break: 300, long_break: 900, rounds: 2 };
        let mut focus = Focus::new(None);
        assert_eq!(focus.left(0, &lengths), 1500);
        assert!(!focus.tick(0, &lengths));
        assert_eq!(focus.left(60, &lengths), 1440);
        assert!(focus.tick(1500, &lengths));
        assert_eq!((focus.phase, focus.round, focus.left(1510, &lengths)), (Phase::ShortBreak, 1, 290));
        assert!(focus.tick(1800, &lengths));
        assert_eq!((focus.phase, focus.round), (Phase::Focus, 2));
        assert!(focus.tick(3300, &lengths));
        assert_eq!((focus.phase, focus.round), (Phase::LongBreak, 2));
        assert!(focus.tick(4200, &lengths));
        assert_eq!((focus.phase, focus.round), (Phase::Focus, 1));
        // A long sleep passes several phases at once, keeping their exact boundaries.
        assert!(focus.tick(4200 + 1500 + 300 + 10, &lengths));
        assert_eq!((focus.phase, focus.round, focus.left(6010, &lengths)), (Phase::Focus, 2, 1490));
        focus.skip(Some(6010), &lengths);
        assert_eq!((focus.phase, focus.left(6010, &lengths)), (Phase::LongBreak, 900));
    }
}
