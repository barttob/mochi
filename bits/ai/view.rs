//! The AI Bit's Bar labels and subscription cards.

use mochi_core::command::Action;
use mochi_core::events::{AiConnection, ClaudeStatusLine};
use mochi_glaze::TextSize;
use mochi_ui::{Align, Node, Tone};

use super::config::Period;
use super::logic::{Reading, Shown};
use crate::lane;

pub fn closed([codex, claude]: [Shown; 2], period: Period) -> Node {
    let label = |name, sub: Shown| Node::text(format!("{name} {}", sub.value(period))).bold().into();
    Node::row([label("Codex", codex), label("Claude", claude)])
}

const WIDTH: f32 = 324.0;

fn meter(label: &str, reading: Option<Reading>) -> Node {
    let title = lane(76.0, Node::text(label).bold().into(), Align::Start);
    let Some(r) = reading else {
        return Node::row([title, Node::text("No current reading").tone(Tone::Muted).into()]);
    };
    let tone = if r.percent >= 90 { Tone::Warning } else { Tone::Accent };
    let percent = lane(52.0, Node::text(format!("{}%", r.percent)).bold().tone(tone).into(), Align::End);
    let reset = Node::text(format!("Resets in {}", r.reset())).size(TextSize::Caption).tone(Tone::Muted).into();
    let line = Node::Row { children: vec![title, percent, lane(WIDTH - 128.0, reset, Align::End)], gap: Some(0.0) };
    let bar = Node::Progress { value: f32::from(r.percent) / 100.0, width: WIDTH, tone };
    Node::Column { children: vec![line, bar], gap: Some(4.0), align: Align::Start }
}

fn button(text: &str, label: &str, command: &str) -> Node {
    Node::button(Node::text(text).bold().into(), label, Action::command(command))
}

fn card(name: &str, sub: Shown, codex: bool) -> Node {
    use AiConnection::*;
    let mut header = vec![lane(128.0, Node::text(name).size(TextSize::Subtitle).bold().into(), Align::Start)];
    match sub.connection {
        SigningIn => {}
        _ if sub.online || sub.connection == Refreshing => {
            header.push(button("Disconnect", "Stop Codex usage checks", "ai.codex.disconnect"));
        }
        _ if codex => {
            header.push(button("Sign in", "Sign in to Codex", "ai.codex.login"));
            header.push(button("Use CLI", "Use current Codex sign-in", "ai.codex.connect"));
        }
        _ => {
            header.push(button("Sign in", "Sign in and set up Claude Code usage", "ai.claude.login"));
            if matches!(sub.status_line, ClaudeStatusLine::Enabled | ClaudeStatusLine::Shared) {
                header.push(button("Remove", "Remove Mochi tracking from Claude’s status line", "ai.claude.remove"));
            } else if sub.status_line != ClaudeStatusLine::Unsupported {
                header.push(button("Set up", "Set up Claude Code’s status line", "ai.claude.setup"));
            }
        }
    }
    let mut children = vec![Node::row(header)];
    let empty = sub.short.is_none() && sub.week.is_none();
    let status = match sub.connection {
        Local if empty && codex => "Sign in or use the current Codex account.",
        Local | SignedIn if !codex => match sub.status_line {
            ClaudeStatusLine::Enabled if empty => "Status line ready · send a message in Claude Code",
            ClaudeStatusLine::Enabled => "Mochi status line enabled",
            ClaudeStatusLine::Custom => "Set up tracking without changing your display.",
            ClaudeStatusLine::Shared => "Tracking alongside your custom status line",
            ClaudeStatusLine::Unsupported => "Status line left unchanged · see docs/config.md",
            ClaudeStatusLine::Failed => "Check permissions and JSON in Claude’s settings.",
            ClaudeStatusLine::Unset => "Sign in to set up usage, or Set up if signed in.",
        },
        Local => "Local usage snapshot",
        SigningIn => "Finish signing in in your browser…",
        SignedIn => "Connected · checks every 5 minutes",
        MissingCli => "CLI not found. Install the provider’s CLI on PATH.",
        LoginFailed => "Sign-in failed or timed out. Try again.",
        Refreshing => "Checking Codex usage…",
        RefreshFailed if sub.online => "Check failed · retrying in 5 minutes",
        RefreshFailed => "Usage unavailable. Retry with Use CLI or sign in.",
        StorageFailed => "Couldn’t save the connection setting.",
    };
    children.push(lane(WIDTH, Node::text(status).tone(Tone::Muted).size(TextSize::Caption).into(), Align::Start));
    if !empty {
        children.extend([meter("5 hours", sub.short), meter("Weekly", sub.week)]);
    }
    Node::card(Node::Column { children, gap: Some(8.0), align: Align::Start })
}

pub fn open([codex, claude]: [Shown; 2]) -> Node {
    Node::Column {
        children: vec![
            Node::text("Subscription usage").size(TextSize::Title).bold().into(),
            card("Codex", codex, true),
            card("Claude Code", claude, false),
        ],
        gap: Some(10.0),
        align: Align::Start,
    }
}
