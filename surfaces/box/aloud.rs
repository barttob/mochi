//! Box in words, for screen readers: the pages, what is on the one shown, recent files, the account and power; a menu
//! or a name being typed while there is one.

use mochi_core::pins::Place;
use mochi_ui::aloud::{Act, Node, Role, Scene, Spot, id_of};

use crate::logic::{Effect, Id, POWER, Page, State, file_name};
use crate::view::Look;

fn name_id() -> u64 {
    id_of("name")
}

fn entry_id(index: usize) -> u64 {
    id_of(("entry", index))
}

/// The name of something, and what kind of thing it is where that is no app.
fn words<'a>(state: &'a State, id: &'a Id) -> (&'a str, &'static str) {
    match id {
        Id::Page(page) => (page.title(), "page"),
        Id::Back => ("Back", ""),
        Id::Group(name) => (name, "group of pins"),
        Id::Pin(key) => (state.look_of(key).map_or(key, |look| look.name), ""),
        Id::Folder(name) => (name, "folder"),
        Id::Recent(path) => (file_name(path), "recent file"),
        Id::Account if state.account.is_empty() => ("Account", ""),
        Id::Account => (&state.account, "account"),
        Id::Power(index) => (POWER[*index].1, ""),
    }
}

pub fn scene(state: &State, look: &Look, scale: f32) -> Scene {
    let title = match &state.page {
        Page::Folder(name) => format!("Start menu, {name}"),
        _ => "Start menu, type to search".into(),
    };
    let mut scene = Scene::window(title);
    let spot = Spot { scale, ..Spot::default() };
    for placed in look.layout.placed() {
        let (name, help) = words(state, placed.id);
        let chosen = match placed.id {
            Id::Page(page) => Some(state.page == *page),
            _ => None,
        };
        scene.push(Node {
            id: id_of(placed.id),
            role: Role::Button,
            name: name.into(),
            help: help.into(),
            rect: spot.pixels(placed.rect).filter(|_| placed.visible),
            focusable: true,
            chosen,
            acts: true,
            ..Node::default()
        });
    }
    if let Some(focus) = &state.focus {
        scene.focus = Some(id_of(focus));
    }
    if let Some(naming) = &state.naming {
        let name = if matches!(naming.what, Place::Group(_)) { "Name of the group" } else { "Name of the folder" };
        scene.push(Node {
            id: name_id(),
            role: Role::Field,
            name: name.into(),
            text: Some(naming.text.to_string()),
            focusable: true,
            ..Node::default()
        });
        scene.focus = Some(name_id());
    }
    if let Some((menu, rows)) = state.menu.as_ref().zip(look.menu.as_ref().map(|menu| &menu.rows)) {
        let parent = scene.push(Node { id: id_of("menu"), role: Role::List, name: "Menu".into(), ..Node::default() });
        for (index, (name, _)) in menu.items.iter().enumerate() {
            let row = rows.iter().find(|(row, _)| *row == index);
            scene.push(Node {
                id: entry_id(index),
                parent,
                role: Role::Item,
                name: name.clone(),
                rect: row.and_then(|(_, rect)| spot.pixels(*rect)),
                focusable: true,
                chosen: Some(index == menu.selected),
                place: Some((index + 1, menu.items.len())),
                acts: true,
                ..Node::default()
            });
        }
        scene.enclose(parent);
        scene.focus = Some(entry_id(menu.selected));
    }
    scene
}

/// Does what a reader wants with something in Box, an entry of the menu or the name being typed.
pub fn act(state: &mut State, look: &Look, id: u64, act: &Act) -> Effect {
    if let Some(naming) = state.naming.as_mut().filter(|_| id == name_id()) {
        return match act {
            Act::Type(text) if naming.text.set(text) => Effect::Redraw,
            _ => Effect::None,
        };
    }
    if let Some(menu) = &mut state.menu {
        let Some(index) = (0..menu.items.len()).find(|&index| entry_id(index) == id) else { return Effect::None };
        return match act {
            Act::Do => state.choose(index),
            Act::Focus | Act::Choose | Act::Show => {
                menu.selected = index;
                Effect::Redraw
            }
            _ => Effect::None,
        };
    }
    let Some(on) = look.layout.placed().map(|placed| placed.id).find(|on| id_of(on) == id) else {
        return Effect::None;
    };
    match act {
        Act::Do => {
            state.naming = None;
            state.focus = Some(on.clone());
            state.activate(on, &look.layout)
        }
        Act::Focus | Act::Choose | Act::Show => state.focus_id(on, &look.layout),
        _ => Effect::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::tests::Fixedwidth;
    use crate::logic::tests::{pin, state};
    use mochi_glaze::Theme;

    fn look(state: &State) -> Look {
        crate::view::look(state, (640.0, 480.0), &Theme::default(), &Fixedwidth)
    }

    #[test]
    fn everything_in_box_can_be_read_and_pressed() {
        let mut state = state(40);
        state.page = Page::All;
        let look = look(&state);
        let scene = scene(&state, &look, 1.0);
        let page = scene.nodes.iter().find(|node| node.name == "All apps").unwrap();
        assert_eq!((page.chosen, page.help.as_str()), (Some(true), "page"));
        assert!(scene.nodes.iter().any(|node| node.name == "Shut down"));
        let far = look.layout.placed().filter(|p| !p.visible && matches!(p.id, Id::Pin(_))).last().unwrap().id;
        let node = scene.nodes.iter().find(|node| node.id == id_of(far)).unwrap();
        assert_eq!(node.rect, None, "out of sight, but there");
        assert_eq!(act(&mut state, &look, node.id, &Act::Focus), Effect::Redraw);
        assert_eq!(state.focus.as_ref(), Some(far));
        assert!(matches!(act(&mut state, &look, node.id, &Act::Do), Effect::Run(_)));
        assert_eq!(act(&mut state, &look, id_of(pin("gone")), &Act::Do), Effect::None);
    }

    #[test]
    fn a_menu_has_the_keyboard_while_it_is_open() {
        let mut state = state(4);
        state.page = Page::All;
        let first = look(&state).layout.placed().find(|p| matches!(p.id, Id::Pin(_))).unwrap().id.clone();
        state.open_menu(&first, (0.0, 0.0));
        let look = look(&state);
        let scene = scene(&state, &look, 1.0);
        let entry = scene.nodes.iter().find(|node| Some(node.id) == scene.focus).unwrap();
        assert_eq!((entry.role, entry.name.as_str()), (Role::Item, "Open"));
        assert!(matches!(act(&mut state, &look, entry.id, &Act::Do), Effect::Run(_)));
    }
}
