//! Flip in words, for screen readers: the filter and the windows, the chosen one with the keyboard.

use mochi_core::events::FlipWindow;
use mochi_ui::aloud::{Act, Node, Role, Scene, Spot, id_of};

use crate::logic::{Effect, State};
use crate::view::TileHit;

fn window_id(window: &FlipWindow) -> u64 {
    id_of(("window", window.id))
}

fn filter_id() -> u64 {
    id_of("filter")
}

/// `Spotify, minimised, workspace 3`: what the title does not say.
fn about(window: &FlipWindow) -> String {
    let mut about = Vec::new();
    if !window.app.is_empty() && !window.title.contains(&window.app) {
        about.push(window.app.clone());
    }
    for (is, words) in
        [(window.minimised, "minimised"), (window.topmost, "stays on top"), (window.elsewhere, "on another desktop")]
    {
        about.extend(is.then(|| words.to_string()));
    }
    about.extend(window.workspace.as_ref().map(|name| format!("workspace {name}")));
    about.join(", ")
}

/// Adds the filter and the windows, of which `tiles` are in sight.
pub fn windows(scene: &mut Scene, state: &State, tiles: &[TileHit], spot: &Spot) {
    scene.push(Node {
        id: filter_id(),
        role: Role::Field,
        name: "Filter".into(),
        text: Some(state.filter.to_string()),
        focusable: true,
        ..Node::default()
    });
    let shown = state.shown();
    let parent = scene.push(Node { id: id_of("windows"), role: Role::List, name: "Windows".into(), ..Node::default() });
    for (at, &index) in shown.iter().enumerate() {
        let window = &state.windows[index];
        let tile = tiles.iter().find(|tile| tile.index == index);
        scene.push(Node {
            id: window_id(window),
            parent,
            role: Role::Item,
            name: window.title.clone(),
            help: about(window),
            rect: tile.and_then(|tile| spot.pixels(tile.rect)),
            focusable: true,
            chosen: Some(state.selected == Some(index)),
            place: Some((at + 1, shown.len())),
            acts: true,
            ..Node::default()
        });
    }
    scene.enclose(parent);
    // With nothing found, what is typed is all there is.
    scene.focus = Some(state.selected.and_then(|i| state.windows.get(i)).map_or_else(filter_id, window_id));
}

pub fn scene(state: &State, tiles: &[TileHit], scale: f32) -> Scene {
    let mut scene = Scene::window("Switch windows");
    windows(&mut scene, state, tiles, &Spot { scale, ..Spot::default() });
    scene
}

/// Does what a reader wants with a window or the filter.
pub fn act(state: &mut State, id: u64, act: &Act) -> Effect {
    if id == filter_id() {
        return match act {
            Act::Type(text) => state.set_filter(text),
            _ => Effect::None,
        };
    }
    let Some(index) = state.windows.iter().position(|window| window_id(window) == id) else { return Effect::None };
    match act {
        Act::Do => state.click(index),
        Act::Focus | Act::Choose | Act::Show if state.selected != Some(index) => {
            state.selected = Some(index);
            Effect::Redraw
        }
        _ => Effect::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mochi_ui::RectF;

    fn state() -> State {
        let window = |id, title: &str, app: &str| FlipWindow {
            id,
            title: title.into(),
            app: app.into(),
            icon: None,
            minimised: id == 2,
            topmost: false,
            elsewhere: false,
            workspace: (id == 2).then(|| "3".to_string()),
        };
        let windows =
            vec![window(1, "notes - Notepad", "Notepad"), window(2, "Song", "Spotify"), window(3, "", "Files")];
        let mut state = State::default();
        state.open(windows, false, true, true);
        state
    }

    #[test]
    fn the_chosen_window_has_the_keyboard() {
        let mut state = state();
        let tiles = [TileHit { rect: RectF::new(5.0, 5.0, 50.0, 40.0), index: 0 }];
        let scene = scene(&state, &tiles, 2.0);
        let items: Vec<&Node> = scene.nodes.iter().filter(|node| node.role == Role::Item).collect();
        let song = items[1];
        assert_eq!((song.name.as_str(), song.help.as_str()), ("Song", "Spotify, minimised, workspace 3"));
        assert_eq!((song.place, song.chosen, song.rect), (Some((2, 3)), Some(true), None));
        assert_eq!(scene.focus, Some(song.id));
        assert_eq!((items[0].help.as_str(), items[0].rect), ("", Some([10.0, 10.0, 100.0, 80.0])));

        assert_eq!(act(&mut state, items[0].id, &Act::Focus), Effect::Redraw);
        assert_eq!(state.selected, Some(0));
        assert_eq!(act(&mut state, song.id, &Act::Do), Effect::Switch(2));
        assert_eq!(act(&mut state, 77, &Act::Do), Effect::None, "gone");
        assert_eq!(act(&mut state, filter_id(), &Act::Type("nothing like it".into())), Effect::Redraw);
        assert_eq!(super::scene(&state, &tiles, 2.0).focus, Some(filter_id()));
    }
}
