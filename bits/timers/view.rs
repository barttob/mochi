//! The timers Bit's looks: the running time on the Bar, one row for the Blob, and the timer, stopwatch and focus
//! sessions when open.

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

pub fn open(sections: [Node; 3]) -> Node {
    Node::Column { children: sections.map(Node::card).into(), gap: Some(10.0), align: Align::Start }
}

fn controls(children: impl IntoIterator<Item = Node>) -> Node {
    Node::Wrap { children: children.into_iter().collect(), gap: Some(4.0) }
}

pub fn timer(id: &str, timer: &Timer, left: Option<i64>, draft: &str, bad_draft: bool) -> Node {
    let mut children = Vec::with_capacity(4);
    if let (Timer::Set { total, .. }, Some(left)) = (timer, left) {
        let paused = timer.paused();
        let length = logic::words(*total);
        let description = if paused { format!("Paused · {length}") } else { format!("Total · {length}") };
        children.push(heading(glyph::CLOCK, "Timer", Some(readout(left))));
        children.push(Node::Progress {
            value: left as f32 / *total as f32,
            width: WIDTH,
            tone: if paused { Tone::Muted } else { Tone::Accent },
        });
        let toggle =
            if paused { primary("Resume", command(id, "resume")) } else { primary("Pause", command(id, "pause")) };
        children.push(controls([
            toggle,
            Node::button(Node::text("+1 min").into(), "Add a minute", with_arg(id, "add", "1m")),
            button("Reset", command(id, "reset")),
            caption(description),
        ]));
        return section(children);
    }
    let done = match timer {
        Timer::Done { total } => Some(Node::text(format!("Done · {}", logic::words(*total))).bold().into()),
        _ => None,
    };
    children.push(heading(glyph::CLOCK, "Timer", done));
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

pub fn stopwatch(id: &str, watch: &Stopwatch, elapsed: i64) -> Node {
    let mut row = Vec::with_capacity(3);
    if watch.span.running() {
        row.push(primary("Pause", command(id, "stopwatch_pause")));
        if watch.span.counting() {
            row.push(button("Lap", command(id, "stopwatch_lap")));
        }
    } else {
        let start = if watch.idle() { "Start" } else { "Resume" };
        row.push(primary(start, command(id, "stopwatch_start")));
    }
    if !watch.idle() {
        row.push(button("Reset", command(id, "stopwatch_reset")));
    }
    let mut children = vec![heading(glyph::STOPWATCH, "Stopwatch", Some(readout(elapsed))), controls(row)];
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

pub fn focus(id: &str, focus: Option<Focus>, now: i64, lengths: &Lengths) -> Node {
    if let Some(focus) = focus {
        let left = focus.left(now, lengths);
        let (icon, phase) = match focus.phase {
            Phase::Focus => (glyph::BELL_OFF, "Focus"),
            Phase::ShortBreak => (glyph::BELL, "Break"),
            Phase::LongBreak => (glyph::BELL, "Long break"),
        };
        let round = format!("Round {} of {}", focus.round, lengths.rounds);
        return section(vec![
            heading(icon, phase, Some(readout(left))),
            Node::progress(left as f32 / focus.phase.length(lengths) as f32, WIDTH),
            controls([
                primary("Skip", command(id, "focus_skip")),
                button("Stop", command(id, "focus_stop")),
                caption(round),
            ]),
        ]);
    }

    let start = primary("Start", command(id, "focus_start"));
    let rest = if lengths.rounds == 1 { lengths.long_break } else { lengths.short_break };
    let plan = format!("{} focus · {} break", logic::words(lengths.focus), logic::words(rest));
    let mut children =
        vec![heading(glyph::BELL_OFF, "Focus sessions", Some(start)), Node::text(plan).max_width(WIDTH).into()];
    if lengths.rounds > 1 {
        children.push(caption(format!(
            "{} long break every {} sessions",
            logic::words(lengths.long_break),
            lengths.rounds
        )));
    }
    section(children)
}

fn section(children: Vec<Node>) -> Node {
    Node::Column { children, gap: Some(9.0), align: Align::Start }
}

fn caption(text: String) -> Node {
    Node::text(text).size(TextSize::Caption).tone(Tone::Muted).max_width(WIDTH).into()
}

fn readout(seconds: i64) -> Node {
    Node::text(logic::clock(seconds)).size(TextSize::Title).bold().into()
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

fn button(text: &str, action: Action) -> Node {
    Node::button(Node::text(text).into(), text, action)
}

fn command(id: &str, name: &str) -> Action {
    Action::command(format!("bit.{id}.{name}"))
}

fn with_arg(id: &str, name: &str, arg: &str) -> Action {
    Action::Command(Invocation::with_arg(format!("bit.{id}.{name}"), arg))
}
