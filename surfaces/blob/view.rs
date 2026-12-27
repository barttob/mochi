//! The Blob's looks in each state: the line at rest, activities side by side, a peek, and tabs when open.

use mochi_bits::{Activity, Level};
use mochi_core::command::{Action, Invocation};
use mochi_glaze::{TextSize, Theme};
use mochi_ui::{Align, DrawOp, Measure, Node, RectF, Tone, glyph, layout};

use crate::logic::{Mode, Sourced};

/// Room for the close button, DIPs.
const CLOSE: f32 = 36.0;
/// What it is left at least when there are many tabs.
const CLOSE_LEAST: f32 = 26.0;

/// The configured id routes clicks; the kind supplies the glyph even for renamed Bits.
pub struct Tab<'a> {
    pub id: &'a str,
    pub kind: &'a str,
    pub title: String,
}

fn icon(kind: &str) -> char {
    match kind {
        "home" => glyph::HOME,
        "media" => glyph::MUSIC,
        "clock" => glyph::CLOCK,
        "calendar" => glyph::CALENDAR,
        "weather" => glyph::CLOUD,
        "todo" => glyph::CHECKLIST,
        "notes" => glyph::NOTE,
        "capture" => glyph::CAMERA,
        "wallpapers" => glyph::WALLPAPER,
        "mirror" => glyph::WEBCAM,
        "world" => glyph::GLOBE,
        "timers" => glyph::STOPWATCH,
        "clipboard" => glyph::CLIPBOARD,
        "pocket" => glyph::POCKET,
        "pings" => glyph::BELL,
        "system" => glyph::PROCESSOR,
        "power" => glyph::POWER,
        "tray" => glyph::TRAY,
        "status" => glyph::SETTINGS,
        "launcher" => glyph::SEARCH,
        "keyboard" => glyph::KEYBOARD,
        "custom" => glyph::TERMINAL,
        _ => glyph::APP,
    }
}

/// At rest the elongated mark and glyph identify the tab a click will reopen.
/// A narrow gap or a long tab list gets just the handle rather than a partial set of dots.
pub fn line(kind: Option<&str>, count: usize, chosen: usize, width: f32) -> Node {
    let Some(kind) = kind else { return Node::progress(0.0, 30.0) };
    let dash = 22.0;
    let marks = dash + count.saturating_sub(1) as f32 * 10.0;
    if width < marks + 64.0 {
        return Node::progress(1.0, dash);
    }
    let dots = (0..count).map(|i| if i == chosen { Node::progress(1.0, dash) } else { Node::progress(0.0, 4.0) });
    let indicator = Node::Row { children: dots.collect(), gap: Some(6.0) };
    Node::Row { children: vec![Node::icon_sized(icon(kind), TextSize::Body, Tone::Accent), indicator], gap: Some(12.0) }
}

/// The inner edge stays inside the compositor's clip. An attached shape extends beyond the screen.
pub fn rim(bounds: RectF, radius: f32, mode: Mode, hovered: bool, theme: &Theme) -> Option<DrawOp> {
    let mut rim = DrawOp::border(bounds, radius, theme)?;
    if let DrawOp::Stroke { colour, .. } = &mut rim {
        match mode {
            Mode::Rest if hovered => *colour = theme.palette.accent.with_alpha(colour.a.saturating_mul(3)),
            Mode::Peek => *colour = theme.palette.accent.with_alpha(colour.a.saturating_mul(2)),
            _ => {}
        }
    }
    Some(rim)
}

/// One or two activities side by side; clicking one opens its tab.
pub fn live(activities: &[Sourced]) -> Node {
    let looks = activities.iter().map(|s| match &s.id {
        Some(id) => Node::button(s.activity.look.clone(), id.clone(), Action::Command(open_tab(id))),
        None => s.activity.look.clone(),
    });
    let mut children = Vec::with_capacity(activities.len() * 2);
    for look in looks {
        if !children.is_empty() {
            children.push(Node::progress(0.0, 4.0));
        }
        children.push(look);
    }
    Node::Row { children, gap: Some(6.0) }
}

/// `live` with `rest`, the look of the Bit at rest, at the right; without it when both do not fit in `room` DIPs.
pub fn live_beside(activities: &[Sourced], rest: Node, room: f32, theme: &Theme, measure: &dyn Measure) -> Node {
    const GAP: f32 = 12.0;
    let live = live(activities);
    let width = |node: &Node| layout(node, room, theme, measure).width;
    if width(&live) + GAP + width(&rest) > room {
        return live;
    }
    Node::Row { children: vec![live, rest], gap: Some(GAP) }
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
            Node::text(text).bold().max_width(360.0).into(),
        ]),
        level: Level::Alert,
    }
}

/// The tabs at the left, closing at the right, and the chosen tab's content under them. Only the chosen tab says its
/// name, so many fit. `width` is how far apart the two sides are, DIPs.
pub fn open(tabs: &[Tab<'_>], chosen: usize, content: Node, width: f32) -> Node {
    let button = |face, label, action, on: bool| Node::Button {
        content: Box::new(face),
        action,
        label,
        filled: false,
        on: Some(on),
    };
    let buttons = tabs.iter().enumerate().map(|(i, tab)| {
        let icon = |tone| Node::icon_sized(icon(tab.kind), TextSize::Body, tone);
        let action = Action::Command(Invocation::with_arg("blob.tab", tab.id));
        let label = format!("{} tab", tab.title);
        if i == chosen {
            let face =
                Node::Row { children: vec![icon(Tone::Normal), Node::text(&tab.title).bold().into()], gap: Some(6.0) };
            Node::raised(button(face, label, action, true))
        } else {
            button(icon(Tone::Muted), label, action, false)
        }
    });
    let tabs = Node::Wrap { children: buttons.collect(), gap: Some(2.0) };
    let close = Node::Button {
        content: Box::new(Node::icon_sized(glyph::CLOSE, TextSize::Body, Tone::Muted)),
        action: Action::command("blob.close"),
        label: "Close Blob".into(),
        filled: false,
        on: None,
    };
    // With many tabs or a long name, the tabs go on in a second line instead of pushing the button out.
    let tabs = Node::LeaveRoom { content: Box::new(side(width - CLOSE, tabs, Align::Start)), room: CLOSE_LEAST };
    let header = Node::Row { children: vec![tabs, side(CLOSE, close, Align::End)], gap: Some(0.0) };
    Node::Column { children: vec![header, content], gap: Some(12.0), align: Align::Centre }
}

/// `content` in a column at least `width` DIPs wide.
fn side(width: f32, content: Node, align: Align) -> Node {
    let strut = Node::Row { children: vec![Node::Spacer(0.0), Node::Spacer(0.0)], gap: Some(width.max(0.0)) };
    Node::Column { children: vec![strut, content], gap: Some(0.0), align }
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
    fn the_rest_look_stays_at_the_right_only_where_it_fits() {
        struct TenEach;
        impl Measure for TenEach {
            fn text(&self, text: &str, _: &mochi_ui::Font) -> (f32, f32) {
                (text.chars().count() as f32 * 10.0, 16.0)
            }
        }
        let texts = |room| {
            let rest = Node::text("09:41").into();
            let node = live_beside(&[sourced(Some("media"), "Song")], rest, room, &Theme::default(), &TenEach);
            assert_eq!(node.actions(), [Action::Command(open_tab("media"))]);
            node.texts().into_iter().map(String::from).collect::<Vec<_>>()
        };
        assert_eq!(texts(200.0), ["Song", "09:41"]);
        assert_eq!(texts(90.0), ["Song"], "the activity keeps its room");
    }

    #[test]
    fn tabs_switch_and_mark_the_chosen_one() {
        let tabs = [
            Tab { id: "media", kind: "media", title: "Media".into() },
            Tab { id: "clock", kind: "calendar", title: "Calendar".into() },
        ];
        let node = open(&tabs, 1, Node::text("content").into(), 328.0);
        assert_eq!(node.texts(), ["Calendar", "content"], "only the chosen tab has its name beside it");
        let switch = |id: &str| Action::Command(Invocation::with_arg("blob.tab", id));
        assert_eq!(node.actions(), [switch("media"), switch("clock"), Action::command("blob.close")]);
        let mut labels = Vec::new();
        node.visit(&mut |node| {
            if let Node::Button { label, .. } = node {
                labels.push(label.clone());
            }
        });
        assert_eq!(labels, ["Media tab", "Calendar tab", "Close Blob"], "each still has it for screen readers");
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
