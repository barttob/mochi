//! Pop in words, for screen readers: the text and the results, or a result's actions. The keyboard stays in the text, so
//! what Enter would run is said (`chosen`).

use mochi_core::events::PopKind;
use mochi_ui::aloud::{Act, Node, Role, Scene, Spot, id_of};

use crate::logic::{Effect, State};
use crate::view::RowHit;

fn text_id() -> u64 {
    id_of("text")
}

/// The action list's rows are other things than the results they are in place of.
fn row_id(state: &State, index: usize) -> u64 {
    match &state.menu {
        Some(menu) => id_of(("action", menu.item, index)),
        None => id_of(("result", index)),
    }
}

fn kind(kind: PopKind) -> &'static str {
    match kind {
        PopKind::App => "app",
        PopKind::File => "file",
        PopKind::Folder => "folder",
        PopKind::Bookmark => "bookmark",
        PopKind::History => "visited page",
        PopKind::Profile => "browser profile",
        PopKind::Web => "web",
        PopKind::Answer => "answer",
        PopKind::Timer => "timer",
        PopKind::Colour => "colour",
        PopKind::Command => "command",
        PopKind::Setting => "settings",
        PopKind::Window => "window",
        PopKind::Process => "process",
        PopKind::Snippet => "snippet",
        PopKind::Script => "script",
        PopKind::Hint => "hint",
    }
}

/// The name of row `index` of the list on show, and what else there is to know.
fn row(state: &State, index: usize) -> Option<(&str, String)> {
    match &state.menu {
        Some(menu) => Some((&state.items.get(menu.item)?.actions.get(index)?.label, String::new())),
        None => {
            let item = state.items.get(index)?;
            let kind = kind(item.kind);
            let about = if item.subtitle.is_empty() { kind.into() } else { format!("{kind}, {}", item.subtitle) };
            Some((&item.title, about))
        }
    }
}

pub fn scene(state: &State, rows: &[RowHit], scale: f32) -> Scene {
    let mut scene = Scene::window("Pop");
    let spot = Spot { scale, ..Spot::default() };
    scene.push(Node {
        id: text_id(),
        role: Role::Field,
        name: "Search apps, files and the web".into(),
        text: Some(state.text.to_string()),
        focusable: true,
        ..Node::default()
    });
    let name = match state.menu.as_ref().and_then(|menu| state.items.get(menu.item)) {
        Some(item) => format!("Actions for {}", item.title),
        None => "Results".into(),
    };
    let parent = scene.push(Node { id: id_of("list"), role: Role::List, name, ..Node::default() });
    let (selected, _) = state.cursor();
    for index in 0..state.len() {
        let Some((name, help)) = row(state, index) else { continue };
        let hit = rows.iter().find(|hit| hit.index == index);
        scene.push(Node {
            id: row_id(state, index),
            parent,
            role: Role::Item,
            name: name.into(),
            help,
            rect: hit.and_then(|hit| spot.pixels(hit.rect)),
            chosen: Some(index == selected),
            place: Some((index + 1, state.len())),
            acts: true,
            ..Node::default()
        });
    }
    scene.enclose(parent);
    scene.focus = Some(text_id());
    scene
}

/// What Enter would run now, as `Notepad, app, 1 of 8`; None until the results are those of the text.
pub fn chosen(state: &State) -> Option<String> {
    if !state.answered() || state.searching && state.items.is_empty() {
        return None;
    }
    let (selected, _) = state.cursor();
    let Some((name, about)) = row(state, selected) else {
        return (!state.text.is_empty()).then(|| "No results".into());
    };
    let about = if about.is_empty() { about } else { format!(", {about}") };
    Some(format!("{name}{about}, {} of {}", selected + 1, state.len()))
}

/// Does what a reader wants with the text or a row.
pub fn act(state: &mut State, id: u64, act: &Act) -> Effect {
    if id == text_id() {
        return match act {
            Act::Type(text) => state.set_text(text),
            _ => Effect::None,
        };
    }
    let Some(index) = (0..state.len()).find(|&index| row_id(state, index) == id) else { return Effect::None };
    match act {
        Act::Do => state.click(index),
        Act::Focus | Act::Choose | Act::Show => state.choose(index),
        _ => Effect::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mochi_core::command::Action;
    use mochi_core::events::{PopAction, PopIcon, PopItem, PopResults};

    fn state() -> State {
        let item = |title: &str, kind, subtitle: &str| PopItem {
            key: String::new(),
            kind,
            title: title.into(),
            subtitle: subtitle.into(),
            icon: PopIcon::Kind,
            actions: ["Open", "Copy path"].map(|label| PopAction::new(label, Action::command("bar.focus"))).into(),
        };
        let mut state = State::new(8);
        state.reset("note");
        let seq = state.next_query();
        assert_eq!(chosen(&state), None, "nobody knows yet");
        let items = vec![item("Notepad", PopKind::App, ""), item("notes.txt", PopKind::File, "D:\\notes.txt")];
        state.results(PopResults { seq, items, searching: false });
        state
    }

    #[test]
    fn says_what_enter_would_run() {
        let mut state = state();
        assert_eq!(chosen(&state).as_deref(), Some("Notepad, app, 1 of 2"));
        let scene = scene(&state, &[], 1.0);
        assert_eq!(scene.focus, Some(text_id()));
        assert_eq!(scene.nodes[1].text.as_deref(), Some("note"));
        let file = scene.nodes.iter().find(|node| node.name == "notes.txt").unwrap();
        assert_eq!(act(&mut state, file.id, &Act::Focus), Effect::Redraw);
        assert_eq!(chosen(&state).as_deref(), Some("notes.txt, file, D:\\notes.txt, 2 of 2"));
        state.open_menu(1);
        assert_eq!(chosen(&state).as_deref(), Some("Open, 1 of 2"));
        assert_eq!(act(&mut state, file.id, &Act::Do), Effect::None, "the results are not on show");
        assert_eq!(act(&mut state, text_id(), &Act::Type("x".into())), Effect::Query);
    }
}
