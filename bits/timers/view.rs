//! The timers Bit's looks: the running time on the Bar, one row for the Blob, and when open what counts down in a ring
//! with the other clocks in a row each.

use mochi_core::command::{Action, Invocation};
use mochi_glaze::TextSize;
use mochi_ui::{Align, Node, Tone, glyph};

use super::Running;
use super::logic::{self, Focus, Lengths, Phase, Stopwatch, Timer};
use crate::lane;
use mochi_ui::node::GroupStyle;

/// The timer's quick lengths: button text and `start` argument.
const PRESETS: [(&str, &str); 4] = [("1 min", "1m"), ("5 min", "5m"), ("10 min", "10m"), ("25 min", "25m")];

/// Inside a 376-DIP card.
const WIDTH: f32 = 356.0;
const RING: f32 = 128.0;

pub(super) fn closed(first: Option<Running>) -> Node {
    match first {
        Some(run) => {
            Node::row([Node::icon_sized(run.icon, TextSize::Body, Tone::Accent), Node::text(run.short).bold().into()])
        }
        None => Node::icon_sized(glyph::STOPWATCH, TextSize::Body, Tone::Muted),
    }
}

/// Each reading keeps its own icon when several clocks are running together.
pub(super) fn live(first: Running, others: impl Iterator<Item = Running>) -> Node {
    let mut children = vec![
        Node::icon_sized(first.icon, TextSize::Body, Tone::Accent),
        Node::text(first.full).bold().max_width(150.0).into(),
    ];
    for run in others {
        children.push(Node::icon_sized(run.icon, TextSize::Caption, Tone::Muted));
        children.push(Node::text(run.short).tone(Tone::Muted).max_width(96.0).into());
    }
    Node::row(children)
}

pub fn peek(text: String) -> Node {
    Node::row([emblem(glyph::BELL, Tone::Accent), Node::text(text).bold().max_width(440.0).into()])
}

/// The open look's parts, as `Timers` keeps them.
pub(super) struct Clocks<'a> {
    pub id: &'a str,
    pub now: i64,
    pub timer: &'a Timer,
    pub draft: &'a str,
    pub bad_draft: bool,
    pub stopwatch: &'a Stopwatch,
    pub focus: Option<Focus>,
    pub lengths: &'a Lengths,
}

/// The timer, or else the focus session, gets the ring; with neither, a timer can be started in its place.
pub(super) fn open(clocks: &Clocks) -> Node {
    let id = clocks.id;
    let left = clocks.timer.left(clocks.now);
    let session = clocks.focus.map(|focus| Session::new(focus, clocks.now, clocks.lengths));
    let (first, rest) = match (clocks.timer, left, session) {
        (Timer::Set { total, .. }, Some(left), session) => {
            let focus = match session {
                Some(session) => session.line(id),
                None => plan(id, clocks.lengths),
            };
            (countdown(id, clocks.timer.paused(), left, *total), [stopwatch(clocks), focus])
        }
        (timer, _, Some(session)) => (session.ring(id), [timer_line(id, timer), stopwatch(clocks)]),
        (timer, _, None) => {
            let start = new_timer(id, timer, clocks.draft, clocks.bad_draft);
            (start, [stopwatch(clocks), plan(id, clocks.lengths)])
        }
    };
    let children = vec![Node::card(first), Node::card(section(rest.into()))];
    Node::Column { children, gap: Some(10.0), align: Align::Start }
}

/// What the panel is about: a ring with the time left, and beside it what it is and its buttons.
fn ring(name: &str, note: String, (left, total): (i64, i64), tone: Tone, buttons: Vec<Node>) -> Node {
    let time = Node::text(logic::clock(left)).size(TextSize::Display).bold().into();
    let value = left as f32 / total.max(1) as f32;
    let words = vec![
        Node::text(name).size(TextSize::Subtitle).heading().into(),
        caption(note),
        Node::Spacer(4.0),
        controls(buttons),
    ];
    let words = Node::Column { children: words, gap: Some(4.0), align: Align::Start };
    Node::Row {
        children: vec![Node::Ring { value, size: RING, tone, content: Box::new(time) }, words],
        gap: Some(16.0),
    }
}

/// One of the other clocks: its name, `name_width` wide, and at the right edge its time and buttons.
fn line(icon: char, name: &str, note: Option<String>, name_width: f32, right: Vec<Node>) -> Node {
    let mut words = vec![Node::text(name).bold().into()];
    words.extend(note.map(caption));
    let words = Node::Column { children: words, gap: Some(1.0), align: Align::Start };
    let left = Node::row([emblem(icon, Tone::Muted), words]);
    let right = Node::Row { children: right, gap: Some(2.0) };
    Node::Row {
        children: vec![lane(name_width, left, Align::Start), lane(WIDTH - name_width, right, Align::End)],
        gap: Some(0.0),
    }
}

fn controls(children: impl IntoIterator<Item = Node>) -> Node {
    Node::Wrap { children: children.into_iter().collect(), gap: Some(4.0) }
}

fn countdown(id: &str, paused: bool, left: i64, total: i64) -> Node {
    let of = format!("of {}", logic::words(total));
    let (note, tone, toggle) = if paused {
        (format!("Paused · {of}"), Tone::Muted, primary("Resume", command(id, "resume")))
    } else {
        (of, Tone::Normal, primary("Pause", command(id, "pause")))
    };
    let add = Node::button(Node::text("+1 min").into(), "Add a minute", with_arg(id, "add", "1m"));
    ring("Timer", note, (left, total), tone, vec![toggle, add, button("Reset", command(id, "reset"))])
}

fn done(timer: &Timer) -> Option<String> {
    match timer {
        Timer::Done { total } => Some(format!("Done · {}", logic::words(*total))),
        _ => None,
    }
}

/// Starts a timer of a usual length while a focus session has the ring.
fn timer_line(id: &str, timer: &Timer) -> Node {
    let presets = PRESETS.iter().map(|(text, arg)| {
        let face = Node::text(text.trim_end_matches(" min")).bold().into();
        Node::button(face, format!("Start a timer of {text}"), with_arg(id, "start", arg))
    });
    let presets = presets.chain([caption("min".into())]).collect();
    line(glyph::CLOCK, "Timer", done(timer), 160.0, presets)
}

fn new_timer(id: &str, timer: &Timer, draft: &str, bad_draft: bool) -> Node {
    let mut children = Vec::with_capacity(4);
    children.push(heading(glyph::CLOCK, "Timer", done(timer).map(|done| Node::text(done).bold().into())));
    let presets = PRESETS.iter().map(|(text, arg)| {
        let face = lane(69.0, Node::text(*text).bold().into(), Align::Centre);
        Node::button(face, *text, with_arg(id, "start", arg))
    });
    children.push(Node::segments(Node::Wrap { children: presets.collect(), gap: Some(3.0) }));
    let empty = draft.trim().is_empty();
    let input = Node::input(
        draft,
        "Custom duration  ·  90s, 5m or 1h 30m",
        format!("bit.{id}.draft"),
        if empty { WIDTH } else { WIDTH - 84.0 },
    )
    .on_submit(format!("bit.{id}.start"));
    children.push(if empty { input } else { controls([input, primary("Start", command(id, "start"))]) });
    if bad_draft {
        children.push(Node::text("Try 90s, 5m, 1h 30m or 25 (minutes)").tone(Tone::Warning).max_width(WIDTH).into());
    }
    section(children)
}

fn stopwatch(clocks: &Clocks) -> Node {
    let (id, watch) = (clocks.id, clocks.stopwatch);
    let mut row = Vec::with_capacity(4);
    if !watch.idle() {
        row.push(readout(watch.elapsed(clocks.now)));
    }
    if watch.span.running() {
        row.push(quick(glyph::PAUSE, "Pause the stopwatch", command(id, "stopwatch_pause")));
        if watch.span.counting() {
            row.push(button("Lap", command(id, "stopwatch_lap")));
        }
    } else {
        let label = if watch.idle() { "Start the stopwatch" } else { "Resume the stopwatch" };
        row.push(quick(glyph::PLAY, label, command(id, "stopwatch_start")));
    }
    if !watch.idle() {
        let face = Node::text("Reset").into();
        row.push(Node::button(face, "Reset the stopwatch", command(id, "stopwatch_reset")));
    }
    let mut children = vec![line(glyph::STOPWATCH, "Stopwatch", None, 134.0, row)];
    let cells: Vec<Node> = watch
        .laps()
        .map(|(n, length)| {
            Node::text(format!("Lap {n}   {}", logic::clock(length))).size(TextSize::Caption).tone(Tone::Muted).into()
        })
        .collect();
    if !cells.is_empty() {
        children.push(Node::segments(Node::Grid { columns: 3, cells }));
    }
    section(children)
}

/// The focus session or break under way.
struct Session {
    icon: char,
    name: &'static str,
    round: String,
    left: i64,
    total: i64,
}

impl Session {
    fn new(focus: Focus, now: i64, lengths: &Lengths) -> Self {
        let (icon, name) = match focus.phase {
            Phase::Focus => (glyph::BELL_OFF, "Focus"),
            Phase::ShortBreak => (glyph::BELL, "Break"),
            Phase::LongBreak => (glyph::BELL, "Long break"),
        };
        let round = format!("Round {} of {}", focus.round, lengths.rounds);
        Self { icon, name, round, left: focus.left(now, lengths), total: focus.phase.length(lengths) }
    }

    fn ring(self, id: &str) -> Node {
        let buttons = vec![primary("Skip", command(id, "focus_skip")), button("Stop", command(id, "focus_stop"))];
        ring(self.name, self.round, (self.left, self.total), Tone::Normal, buttons)
    }

    fn line(self, id: &str) -> Node {
        let skip = quick(glyph::NEXT, &format!("Skip this {}", self.name.to_lowercase()), command(id, "focus_skip"));
        let stop = Node::button(Node::text("Stop").into(), "Stop the focus sessions", command(id, "focus_stop"));
        line(self.icon, self.name, Some(self.round), 160.0, vec![readout(self.left), skip, stop])
    }
}

/// The focus sessions that would start.
fn plan(id: &str, lengths: &Lengths) -> Node {
    let rest = if lengths.rounds == 1 { lengths.long_break } else { lengths.short_break };
    let plan = format!("{}, {} break", logic::words(lengths.focus), logic::words(rest));
    let start = quick(glyph::PLAY, "Start a focus session", command(id, "focus_start"));
    line(glyph::BELL_OFF, "Focus sessions", Some(plan), 300.0, vec![start])
}

fn section(children: Vec<Node>) -> Node {
    Node::Column { children, gap: Some(9.0), align: Align::Start }
}

fn caption(text: String) -> Node {
    Node::text(text).size(TextSize::Caption).tone(Tone::Muted).max_width(WIDTH).into()
}

fn readout(seconds: i64) -> Node {
    Node::text(logic::clock(seconds)).size(TextSize::Subtitle).bold().into()
}

fn emblem(icon: char, tone: Tone) -> Node {
    Node::Group { style: GroupStyle::Tile(tone), content: Box::new(Node::icon_sized(icon, TextSize::Body, tone)) }
}

fn heading(icon: char, text: &str, trailing: Option<Node>) -> Node {
    let title = Node::row([emblem(icon, Tone::Muted), Node::text(text).size(TextSize::Subtitle).heading().into()]);
    let Some(trailing) = trailing else { return lane(WIDTH, title, Align::Start) };
    controls([lane(202.0, title, Align::Start), lane(WIDTH - 206.0, trailing, Align::End)])
}

fn primary(text: &str, action: Action) -> Node {
    let icon = match text {
        "Pause" => glyph::PAUSE,
        "Skip" => glyph::NEXT,
        _ => glyph::PLAY,
    };
    let face = Node::row([Node::icon_sized(icon, TextSize::Caption, Tone::Normal), Node::text(text).bold().into()]);
    Node::Button { content: Box::new(face), label: text.into(), action, filled: true, on: None }
}

/// A button of a row, which is no main action: only its icon, with `label` for screen readers.
fn quick(icon: char, label: &str, action: Action) -> Node {
    Node::button(Node::icon(icon), label, action)
}

fn button(text: &str, action: Action) -> Node {
    Node::button(Node::text(text).into(), text, action)
}

fn command(id: &str, name: &str) -> Action {
    Action::command(format!("bit.{id}.{name}"))
}

fn with_arg(id: &str, name: &str, arg: &str) -> Action {
    Action::Command(Invocation::with_arg(format!("bit.{id}.{name}"), arg))
}
