//! The AI Bit's Bar labels and subscription cards.

use mochi_core::command::Action;
use mochi_core::events::{AiConnection, ClaudeStatusLine};
use mochi_glaze::TextSize;
use mochi_ui::{Align, Mark, Node, Tone};

use super::config::Period;
use super::logic::{Reading, Shown};
use crate::lane;

/// Nearly used up warns.
fn tone(reading: Reading) -> Tone {
    if reading.percent >= 90 { Tone::Warning } else { Tone::Normal }
}

pub fn closed([codex, claude]: [Shown; 2], period: Period) -> Node {
    let label = |mark, sub: Shown| {
        let value = match sub.reading(period) {
            Some(reading) => Node::text(format!("{}%", reading.percent)).tone(tone(reading)),
            None => Node::text("—"),
        };
        Node::Row { children: vec![Node::Mark { mark, size: TextSize::Body }, value.bold().into()], gap: Some(5.0) }
    };
    // Well over the gap inside a label, so each percentage reads with its own mark.
    Node::Row { children: vec![label(Mark::OpenAi, codex), label(Mark::Claude, claude)], gap: Some(14.0) }
}

const WIDTH: f32 = 324.0;
/// A card's mark and name; its buttons have the rest of the line.
const TITLE: f32 = 132.0;

fn meter(label: &str, reading: Option<Reading>) -> Node {
    let title = lane(76.0, Node::text(label).bold().into(), Align::Start);
    let Some(r) = reading else {
        return Node::row([title, Node::text("No current reading").tone(Tone::Muted).into()]);
    };
    let tone = tone(r);
    let percent = lane(52.0, Node::text(format!("{}%", r.percent)).bold().tone(tone).into(), Align::End);
    let reset = Node::text(format!("Resets in {}", r.reset())).size(TextSize::Caption).tone(Tone::Muted).into();
    let line = Node::Row { children: vec![title, percent, lane(WIDTH - 128.0, reset, Align::End)], gap: Some(0.0) };
    let bar = Node::Progress { value: f32::from(r.percent) / 100.0, width: WIDTH, tone };
    Node::Column { children: vec![line, bar], gap: Some(4.0), align: Align::Start }
}

fn button(text: &str, label: &str, command: &str) -> Node {
    Node::button(Node::text(text).bold().into(), label, Action::command(command))
}

fn status_line(status: ClaudeStatusLine) -> Node {
    let (label, action) = match status {
        ClaudeStatusLine::Enabled | ClaudeStatusLine::Shared => {
            let label =
                if status == ClaudeStatusLine::Shared { "Custom status line + Mochi" } else { "Mochi status line" };
            (label, button("Remove", "Remove Mochi tracking from Claude’s status line", "ai.claude.remove"))
        }
        ClaudeStatusLine::Unsupported => {
            return Node::text("Status line unchanged · see docs/config.md")
                .tone(Tone::Muted)
                .size(TextSize::Caption)
                .into();
        }
        other => {
            let label = match other {
                ClaudeStatusLine::Custom => "Keep your custom status line",
                ClaudeStatusLine::Failed => "Check Claude settings JSON",
                _ => "Optional Claude status line",
            };
            (label, button("Set up", "Set up Claude Code’s status line", "ai.claude.setup"))
        }
    };
    let text = Node::text(label).tone(Tone::Muted).size(TextSize::Caption).into();
    Node::Row { children: vec![lane(WIDTH - 90.0, text, Align::Start), lane(90.0, action, Align::End)], gap: Some(0.0) }
}

fn card(mark: Mark, sub: Shown, codex: bool) -> Node {
    use AiConnection::*;
    let name = Node::text(if codex { "Codex" } else { "Claude Code" }).size(TextSize::Subtitle).heading().into();
    let mut header = Vec::with_capacity(2);
    match sub.connection {
        SigningIn => {}
        _ if sub.online || sub.connection == Refreshing => {
            header.push(if codex {
                button("Disconnect", "Stop Codex usage checks", "ai.codex.disconnect")
            } else {
                button("Pause", "Pause automatic Claude usage checks", "ai.claude.disconnect")
            });
        }
        _ if codex => {
            header.push(button("Sign in", "Sign in to Codex", "ai.codex.login"));
            header.push(button("Use CLI", "Use current Codex sign-in", "ai.codex.connect"));
        }
        _ => {
            header.push(button("Sign in", "Sign in and set up Claude Code usage", "ai.claude.login"));
            header.push(button("Auto refresh", "Check Claude usage every minute", "ai.claude.connect"));
        }
    }
    let title = Node::row([Node::Mark { mark, size: TextSize::Subtitle }, name]);
    let buttons = Node::Row { children: header, gap: Some(2.0) };
    let mut children = vec![Node::Row {
        children: vec![lane(TITLE, title, Align::Start), lane(WIDTH - TITLE, buttons, Align::End)],
        gap: Some(0.0),
    }];
    let empty = sub.short.is_none() && sub.week.is_none();
    let status = match sub.connection {
        Local if empty && codex => "Sign in or use the current Codex account.",
        Local if !codex && empty => "Auto refresh checks usage without a message.",
        Local => "Local usage snapshot",
        SigningIn => "Finish signing in in your browser…",
        SignedIn => "Connected · checks every minute",
        MissingCli => "CLI not found. Install the provider’s CLI on PATH.",
        LoginFailed => "Sign-in failed or timed out. Try again.",
        Refreshing if !codex => "Checking Claude usage…",
        Refreshing => "Checking Codex usage…",
        RefreshFailed if sub.online => "Check failed · retrying in a minute",
        RefreshFailed if !codex => "Check your Claude Code version and sign-in.",
        RefreshFailed => "Usage unavailable. Retry with Use CLI or sign in.",
        StorageFailed => "Couldn’t save the connection setting.",
    };
    children.push(lane(WIDTH, Node::text(status).tone(Tone::Muted).size(TextSize::Caption).into(), Align::Start));
    if !empty {
        children.extend([meter("5 hours", sub.short), meter("Weekly", sub.week)]);
    }
    if !codex && sub.connection != SigningIn {
        children.push(status_line(sub.status_line));
    }
    Node::card(Node::Column { children, gap: Some(8.0), align: Align::Start })
}

pub fn open([codex, claude]: [Shown; 2]) -> Node {
    Node::Column {
        children: vec![
            Node::text("Subscription usage").size(TextSize::Title).heading().into(),
            card(Mark::OpenAi, codex, true),
            card(Mark::Claude, claude, false),
        ],
        gap: Some(10.0),
        align: Align::Start,
    }
}
