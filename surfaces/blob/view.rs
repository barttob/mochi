//! The Blob's looks in each state: the line at rest, activities side by side, a peek, and tabs when open.

use mochi_bits::{Activity, Level};
use mochi_core::command::{Action, Invocation};
use mochi_glaze::TextSize;
use mochi_ui::{Node, Tone, glyph};

use crate::logic::Sourced;

/// Space between two activities, DIPs.
const BETWEEN: f32 = 18.0;

/// The thin line shown at rest when no Bit is picked for it.
pub fn line() -> Node {
    Node::Progress { value: 0.0, width: 44.0 }
}

/// One or two activities side by side; clicking one opens its tab.
pub fn live(activities: &[Sourced]) -> Node {
    let looks = activities.iter().map(|s| match &s.id {
        Some(id) => Node::button(s.activity.look.clone(), id.clone(), Action::Command(open_tab(id))),
        None => s.activity.look.clone(),
    });
    Node::Row { children: looks.collect(), gap: Some(BETWEEN) }
}

/// A peek; clicking one from a Bit opens its tab.
pub fn peek(peek: &Sourced) -> Node {
    live(std::slice::from_ref(peek))
}

/// What `blob.peek <text>` shows.
pub fn text_peek(text: &str) -> Activity {
    Activity {
        look: Node::row([
            Node::icon_sized(glyph::INFO, TextSize::Body, Tone::Accent),
            Node::text(text).max_width(360.0).into(),
        ]),
        level: Level::Alert,
    }
}

/// The open Blob: a row of tabs, by title, over the chosen tab's content.
pub fn open(tabs: &[(String, String)], chosen: usize, content: Node) -> Node {
    let row = tabs.iter().enumerate().map(|(i, (id, title))| {
        let label = if i == chosen { Node::text(title).bold() } else { Node::text(title).tone(Tone::Muted) };
        Node::Button {
            content: Box::new(label.into()),
            action: Action::Command(Invocation::with_arg("blob.tab", id.clone())),
            label: format!("{title} tab"),
            filled: i == chosen,
        }
    });
    Node::column([Node::row(row), Node::Spacer(4.0), content])
}

/// A tab for a Bit with no open look: its Bar look, and the lines of its tooltip that say more.
pub fn without_open_look(closed: Node, tooltip: Option<String>) -> Node {
    let tooltip = tooltip.unwrap_or_default();
    let shown = closed.texts().join(" ");
    let more: Vec<Node> = tooltip
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !shown.contains(line))
        .map(|line| Node::text(line).tone(Tone::Muted).max_width(400.0).into())
        .collect();
    Node::column(std::iter::once(closed).chain(more))
}

fn open_tab(id: &str) -> Invocation {
    Invocation::with_arg("blob.open", id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sourced(id: Option<&str>, text: &str) -> Sourced {
        Sourced {
            id: id.map(String::from),
            activity: Activity { look: Node::text(text).into(), level: Level::Running },
        }
    }

    #[test]
    fn activities_open_their_tab() {
        let node = live(&[sourced(Some("media"), "Song"), sourced(Some("build"), "Compiling")]);
        assert_eq!(node.texts(), ["Song", "Compiling"]);
        assert_eq!(node.actions(), [Action::Command(open_tab("media")), Action::Command(open_tab("build"))]);
        assert!(peek(&sourced(None, "Saved")).actions().is_empty(), "text peeks have no tab");
    }

    #[test]
    fn tabs_switch_and_mark_the_chosen_one() {
        let tabs = vec![("media".to_string(), "Media".to_string()), ("clock".to_string(), "Calendar".to_string())];
        let node = open(&tabs, 1, Node::text("content").into());
        assert_eq!(node.texts(), ["Media", "Calendar", "content"]);
        let switch = |id: &str| Action::Command(Invocation::with_arg("blob.tab", id));
        assert_eq!(node.actions(), [switch("media"), switch("clock")]);
        let Node::Column { children, .. } = node else { panic!("a column") };
        let Node::Row { children: buttons, .. } = &children[0] else { panic!("a row of tabs") };
        let filled: Vec<bool> = buttons.iter().map(|b| matches!(b, Node::Button { filled: true, .. })).collect();
        assert_eq!(filled, [false, true]);
    }

    #[test]
    fn tabs_without_an_open_look_add_only_new_lines() {
        let node = without_open_look(Node::text("VPN up").into(), Some("VPN up\nWork network\n".into()));
        assert_eq!(node.texts(), ["VPN up", "Work network"]);
        assert_eq!(without_open_look(Node::text("x").into(), None).texts(), ["x"]);
    }

    #[test]
    fn text_peeks_are_alerts() {
        let peek = text_peek("Download finished");
        assert_eq!((peek.look.texts(), peek.level), (vec!["Download finished"], Level::Alert));
    }
}
