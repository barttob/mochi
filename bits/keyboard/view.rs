//! The Keyboard Bit's looks: the language's short name on the Bar, and every layout to pick from when open.

use mochi_core::command::{Action, Invocation};
use mochi_core::layouts::{Layout, Layouts};
use mochi_glaze::TextSize;
use mochi_ui::{Align, Node, Tone, glyph};

use crate::lane;

const WIDTH: f32 = 260.0;

/// `Polish (Poland) · Polish (Programmers)`; one name when both are the same.
pub fn words(layout: &Layout) -> String {
    if layout.keyboard.is_empty() || layout.keyboard == layout.language {
        return layout.language.clone();
    }
    format!("{} · {}", layout.language, layout.keyboard)
}

pub fn closed(current: Option<&Layout>) -> Node {
    let icon = Node::icon_sized(glyph::KEYBOARD, TextSize::Body, Tone::Normal);
    match current {
        Some(layout) => Node::row([icon, Node::text(&layout.code).bold().max_width(80.0).into()]),
        None => icon,
    }
}

pub fn open(state: &Layouts) -> Node {
    let current = state.current();
    let mut rows = vec![lane(WIDTH, Node::text("Keyboard").size(TextSize::Subtitle).heading().into(), Align::Start)];
    rows.extend(state.list.iter().map(|layout| {
        let mut names = vec![Node::text(&layout.language).bold().max_width(WIDTH - 16.0).into()];
        if !layout.keyboard.is_empty() {
            let keyboard = Node::text(&layout.keyboard).size(TextSize::Caption).tone(Tone::Muted);
            names.push(keyboard.max_width(WIDTH - 16.0).into());
        }
        let names = Node::Column { children: names, gap: Some(1.0), align: Align::Start };
        Node::Button {
            content: Box::new(lane(WIDTH - 16.0, names, Align::Start)),
            action: Action::Command(Invocation::with_arg("keyboard.use", layout.arg())),
            label: words(layout),
            filled: Some(layout) == current,
            on: Some(Some(layout) == current),
        }
    }));
    let settings = Node::text("Language settings").into();
    let settings = Node::button(settings, "Language settings", Action::Open("ms-settings:regionlanguage".into()));
    rows.push(lane(WIDTH, settings, Align::End));
    Node::card(Node::Column { children: rows, gap: Some(6.0), align: Align::Start })
}
