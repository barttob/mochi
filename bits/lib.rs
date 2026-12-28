//! Mochi Bits: small widgets for the Bar and the Blob. Adding one is one folder here and one line in `KINDS`.

pub mod bit;
pub mod format;
mod month;
pub mod options;
mod pages;
pub mod resolve;

pub mod ai;
pub mod calendar;
pub mod capture;
pub mod clipboard;
pub mod clock;
pub mod custom;
pub mod desktops;
pub mod home;
pub mod keyboard;
pub mod launcher;
pub mod media;
pub mod mirror;
pub mod mods;
pub mod notes;
pub mod pings;
pub mod pocket;
pub mod power;
pub mod snap;
pub mod status;
pub mod system;
pub mod tasks;
pub mod timers;
pub mod todo;
pub mod tray;
pub mod wallpapers;
pub mod weather;
pub mod window;
pub mod workspaces;
pub mod world;

pub use bit::{Activity, Art, Bit, BitContext, Click, Glance, Kind, Level, Response, Tile, catch_up};

/// Reserve a column without adding height or stretching the content's own hit targets.
fn lane(width: f32, content: mochi_ui::Node, align: mochi_ui::Align) -> mochi_ui::Node {
    use mochi_ui::Node;
    let strut = Node::Row { children: vec![Node::Spacer(0.0), Node::Spacer(0.0)], gap: Some(width) };
    Node::Column { children: vec![strut, content], gap: Some(0.0), align }
}

/// A text field that adds to a list, after a + that does what Enter does in it. `label` says what the + adds.
fn adding(field: mochi_ui::Node, label: &str) -> mochi_ui::Node {
    use mochi_ui::{Node, Tone, glyph, node::GroupStyle};
    let add = Node::icon_sized(glyph::ADD, mochi_glaze::TextSize::Body, Tone::Accent);
    let tile = Node::Group { style: GroupStyle::Tile(Tone::Accent), content: Box::new(add) };
    let button = Node::Submit { content: Box::new(tile), label: label.into() };
    Node::Row { children: vec![button, field], gap: Some(8.0) }
}

/// A picture file as a square `size` DIPs wide; its name while there is no picture of it.
fn thumbnail(file: &mochi_core::events::PictureFile, size: f32) -> mochi_ui::Node {
    use mochi_ui::{Align, Node, Tone, glyph};
    if let Some(picture) = &file.picture {
        return Node::Picture { picture: picture.clone(), size, radius: 8.0 };
    }
    let words = Node::Column {
        children: vec![
            Node::icon_sized(glyph::PICTURE, mochi_glaze::TextSize::Title, Tone::Muted),
            Node::text(&file.name).size(mochi_glaze::TextSize::Caption).tone(Tone::Muted).max_width(size).into(),
        ],
        gap: Some(4.0),
        align: Align::Centre,
    };
    square(size, words)
}

/// `content` in the middle of a square `size` DIPs wide.
fn square(size: f32, content: mochi_ui::Node) -> mochi_ui::Node {
    use mochi_ui::{Align, Node};
    // Tall without being wide: a spacer takes as much room both ways.
    let ends = vec![Node::Spacer(0.0), Node::Spacer(0.0)];
    let strut = Node::Column { children: ends, gap: Some(size), align: Align::Start };
    lane(size, Node::Row { children: vec![strut, content], gap: Some(0.0) }, Align::Centre)
}

/// Every kind of Bit. The name is what mochi.toml uses, as a Bit id or as `type = "<name>"`.
pub const KINDS: &[Kind] = &[
    clock::KIND,
    window::KIND,
    media::KIND,
    system::KIND,
    ai::KIND,
    power::KIND,
    custom::KIND,
    mods::KIND,
    timers::KIND,
    clipboard::KIND,
    pocket::KIND,
    home::KIND,
    calendar::KIND,
    weather::KIND,
    todo::KIND,
    notes::KIND,
    capture::KIND,
    wallpapers::KIND,
    mirror::KIND,
    world::KIND,
    tasks::KIND,
    tray::KIND,
    status::KIND,
    launcher::KIND,
    pings::KIND,
    desktops::KIND,
    workspaces::KIND,
    keyboard::KIND,
    snap::KIND,
];

/// Whether a Bit of this kind shows nothing until mochi.toml says what, so its name alone does not make one.
pub fn needs_setup(kind: &str) -> bool {
    kind == custom::KIND.name || kind == mods::KIND.name
}

#[cfg(test)]
mod tests {
    use mochi_ui::{DrawOp, Font, Measure, Node, layout};

    struct TenEach;
    impl Measure for TenEach {
        fn text(&self, text: &str, _: &Font) -> (f32, f32) {
            (text.chars().count() as f32 * 10.0, 16.0)
        }
    }

    #[test]
    fn a_square_keeps_its_size_with_its_content_in_the_middle() {
        let laid = layout(&super::square(100.0, Node::text("four").into()), 500.0, &Default::default(), &TenEach);
        assert_eq!((laid.width, laid.height), (100.0, 100.0));
        let Some(DrawOp::Text { rect, .. }) = laid.ops.first() else { panic!("{:?}", laid.ops) };
        assert_eq!((rect.x, rect.y), (30.0, 42.0));
    }
}
