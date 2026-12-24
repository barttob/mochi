//! The wallpapers Bit's looks: an icon on the Bar; open, a page of pictures with the wallpaper marked.

use mochi_core::command::{Action, Invocation};
use mochi_core::events::{PictureFile, WallpapersState};
use mochi_glaze::TextSize;
use mochi_ui::node::GroupStyle;
use mochi_ui::{Align, Node, Tone, glyph};

use crate::lane;

const WIDTH: f32 = 348.0;
const GAP: f32 = 6.0;
const ABREAST: usize = 3;

pub fn closed() -> Node {
    Node::icon_sized(glyph::WALLPAPER, TextSize::Body, Tone::Accent)
}

pub fn open(state: &WallpapersState, current: Option<&str>) -> Node {
    let room = WIDTH - 72.0;
    let names = Node::Column {
        children: vec![
            Node::text(current.unwrap_or("A plain colour")).size(TextSize::Subtitle).heading().max_width(room).into(),
            Node::text(&state.folder).size(TextSize::Caption).tone(Tone::Muted).max_width(room).into(),
        ],
        gap: Some(1.0),
        align: Align::Start,
    };
    let steps = Node::Row {
        children: vec![
            Node::icon_button(glyph::PREVIOUS, "Previous wallpaper", Action::command("wallpapers.previous")),
            Node::icon_button(glyph::NEXT, "Next wallpaper", Action::command("wallpapers.next")),
        ],
        gap: Some(4.0),
    };
    let header =
        Node::Row { children: vec![lane(room, names, Align::Start), lane(72.0, steps, Align::End)], gap: Some(0.0) };
    let mut children = vec![header];
    if let Some(problem) = &state.problem {
        children.push(Node::text(problem).size(TextSize::Caption).tone(Tone::Warning).max_width(WIDTH).into());
    }
    if state.count == 0 {
        let none = Node::text("No pictures in the folder").tone(Tone::Muted).into();
        children.push(Node::card(lane(WIDTH - 20.0, none, Align::Centre)));
    }
    let size = (WIDTH - GAP * (ABREAST - 1) as f32) / ABREAST as f32;
    children.extend(state.shown.chunks(ABREAST).map(|row| Node::Row {
        children: row.iter().map(|file| picture(file, size, state.current.as_deref())).collect(),
        gap: Some(GAP),
    }));
    if state.pages > 1 {
        children.push(lane(WIDTH, pages(state), Align::Centre));
    }
    Node::Column { children, gap: Some(GAP), align: Align::Start }
}

fn picture(file: &PictureFile, size: f32, current: Option<&str>) -> Node {
    let mut face = crate::thumbnail(file, size - 2.0 * mochi_ui::layout::BUTTON_PAD);
    let chosen = current.is_some_and(|current| current.to_lowercase() == file.path.to_lowercase());
    if chosen {
        let mark = crate::square(20.0, Node::icon_sized(glyph::CHECK, TextSize::Caption, Tone::Accent));
        let badge = Node::Group { style: GroupStyle::Filled, content: Box::new(mark) };
        face = Node::Badged { base: Box::new(face), badge: Box::new(badge) };
    }
    let label = if chosen { format!("{}, the wallpaper now", file.name) } else { format!("Use {}", file.name) };
    Node::button(face, label, Action::Command(Invocation::with_arg("wallpapers.set", &file.path)))
}

fn pages(state: &WallpapersState) -> Node {
    // The command counts pages from 1.
    let to = |page: usize| Action::Command(Invocation::with_arg("wallpapers.page", (page + 1).to_string()));
    let mut controls = Vec::with_capacity(3);
    if state.page > 0 {
        controls.push(Node::icon_button(glyph::CHEVRON_LEFT, "Previous page", to(state.page - 1)));
    }
    let words = format!("{} of {}  ·  {} pictures", state.page + 1, state.pages, state.count);
    controls.push(Node::text(words).size(TextSize::Caption).tone(Tone::Muted).into());
    if state.page + 1 < state.pages {
        controls.push(Node::icon_button(glyph::CHEVRON_RIGHT, "Next page", to(state.page + 1)));
    }
    Node::row(controls)
}
