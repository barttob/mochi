//! The timers Bit's looks: the running time on the Bar, one row for the Blob, and the timer, stopwatch and focus
//! sessions when open.

use mochi_core::command::{Action, Invocation};
use mochi_glaze::TextSize;
use mochi_ui::{Node, Tone, glyph};

use super::logic::{self, Lengths, Stopwatch, Timer};

/// The timer's quick lengths: button text and `start` argument.
const PRESETS: [(&str, &str); 4] = [("1 min", "1m"), ("5 min", "5m"), ("10 min", "10m"), ("25 min", "25m")];

/// How wide the open look's text may grow.
const WIDTH: f32 = 340.0;

pub fn closed(time: Option<&str>) -> Node {
    match time {
        Some(time) => Node::row([Node::icon(glyph::STOPWATCH), Node::text(time).into()]),
        None => Node::icon_sized(glyph::STOPWATCH, TextSize::Body, Tone::Muted),
    }
}

/// One row for the Blob: the most important running thing, then the others muted.
pub fn live(first: String, others: Vec<String>) -> Node {
    let mut children = vec![Node::icon_sized(glyph::STOPWATCH, TextSize::Body, Tone::Accent)];
    children.push(Node::text(first).max_width(150.0).into());
    children.extend(others.into_iter().map(|o| Node::text(o).tone(Tone::Muted).max_width(60.0).into()));
    Node::row(children)
}

pub fn peek(text: String) -> Node {
    Node::row([Node::icon_sized(glyph::STOPWATCH, TextSize::Body, Tone::Accent), Node::text(text).bold().into()])
}

pub fn open(sections: [Node; 3]) -> Node {
    let [timer, stopwatch, focus] = sections;
    Node::column([timer, Node::Spacer(4.0), stopwatch, Node::Spacer(4.0), focus])
}

pub fn timer(id: &str, timer: &Timer, left: Option<i64>, draft: &str, bad_draft: bool) -> Node {
    let mut children = vec![heading("Timer")];
    if let Some(left) = left {
        let mut row = vec![Node::text(logic::clock(left)).size(TextSize::Title).into()];
        if timer.paused() {
            row.push(Node::text("Paused").tone(Tone::Muted).into());
        }
        children.push(Node::row(row));
        let toggle = if timer.paused() {
            button("Resume", command(id, "resume"))
        } else {
            button("Pause", command(id, "pause"))
        };
        children.push(Node::row([
            toggle,
            Node::button(Node::text("+1 min").into(), "Add a minute", with_arg(id, "add", "1m")),
            button("Reset", command(id, "reset")),
        ]));
        return Node::column(children);
    }
    if let Timer::Done { total } = timer {
        children.push(Node::text(format!("Done · {}", logic::words(*total))).tone(Tone::Accent).into());
    }
    children.push(Node::row(
        PRESETS.iter().map(|(text, arg)| Node::button(Node::text(*text).into(), *text, with_arg(id, "start", arg))),
    ));
    children.push(
        Node::input(draft, "90s, 5m or 1h 30m", format!("bit.{id}.draft"), 200.0).on_submit(format!("bit.{id}.start")),
    );
    if bad_draft {
        children.push(Node::text("Try 90s, 5m, 1h 30m or 25 (minutes)").tone(Tone::Warning).max_width(WIDTH).into());
    }
    Node::column(children)
}

pub fn stopwatch(id: &str, watch: &Stopwatch, elapsed: i64) -> Node {
    let mut row = vec![Node::text(logic::clock(elapsed)).size(TextSize::Subtitle).into()];
    if watch.span.running() {
        row.push(button("Pause", command(id, "stopwatch_pause")));
        if watch.span.counting() {
            row.push(button("Lap", command(id, "stopwatch_lap")));
        }
    } else {
        let start = if watch.idle() { "Start" } else { "Resume" };
        row.push(button(start, command(id, "stopwatch_start")));
    }
    if !watch.idle() {
        row.push(button("Reset", command(id, "stopwatch_reset")));
    }
    let mut children = vec![heading("Stopwatch"), Node::row(row)];
    children.extend(
        watch
            .laps()
            .map(|(n, length)| Node::text(format!("Lap {n}   {}", logic::clock(length))).tone(Tone::Muted).into()),
    );
    Node::column(children)
}

/// The focus sessions; `label` says the phase and time left while they run.
pub fn focus(id: &str, label: Option<String>, lengths: &Lengths) -> Node {
    let mut children = vec![heading("Focus sessions")];
    match label {
        Some(label) => {
            children.push(Node::text(label).size(TextSize::Subtitle).into());
            children.push(Node::row([
                button("Skip", command(id, "focus_skip")),
                button("Stop", command(id, "focus_stop")),
            ]));
        }
        None => {
            let plan = format!(
                "{} focus · {} break · long break after {}",
                logic::words(lengths.focus),
                logic::words(lengths.short_break),
                lengths.rounds
            );
            children.push(Node::text(plan).tone(Tone::Muted).max_width(WIDTH).into());
            children.push(button("Start", command(id, "focus_start")));
        }
    }
    Node::column(children)
}

fn heading(text: &str) -> Node {
    Node::text(text).bold().into()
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
