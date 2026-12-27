//! The pocket Bit: named pockets for files, text and links dragged or pasted into the Blob, to drag or copy out again.

mod config;
mod logic;
mod view;

use mochi_core::events::{Event, Need, PocketItem, PocketKind, PocketState};
use mochi_ui::{Node, glyph};

use crate::bit::{Art, Bit, BitContext, Glance, Kind, Tile};
use crate::options::{OptionError, Options};

pub const KIND: Kind = Kind {
    name: "pocket",
    summary: "Named pockets for files, text and links dragged or pasted in, to drag or copy out again",
    create,
    sample: || {
        let item = |id, kind, value: &str, missing| PocketItem {
            id,
            kind,
            value: value.into(),
            missing,
            saved: false,
            picture: (id == 6).then(|| crate::capture::sample_picture(3, [[70, 110, 200], [30, 40, 80]])),
        };
        vec![Event::Pocket(PocketState {
            pockets: vec![("Desk".into(), 6), ("Trip".into(), 2)],
            current: 0,
            items: vec![
                item(6, PocketKind::File, "C:\\Users\\bt\\Pictures\\Screenshots\\blob.png", false),
                item(5, PocketKind::Link, "https://www.rust-lang.org/learn", false),
                item(4, PocketKind::Text, "Meeting notes\n- ship the Pocket", false),
                item(3, PocketKind::File, "C:\\Users\\bt\\Downloads\\old-report.pdf", true),
                item(2, PocketKind::Folder, "D:\\DEV\\mochi", false),
                item(1, PocketKind::File, "C:\\Users\\bt\\Documents\\Invoice 2026-12.pdf", false),
            ],
            moves: false,
        })]
    },
};

fn create(options: &Options, ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    config::Config::read(options)?;
    Ok(Box::new(Pocket {
        id: ctx.id.to_string(),
        state: PocketState::default(),
        name: String::new(),
        page: Default::default(),
    }))
}

struct Pocket {
    id: String,
    state: PocketState,
    page: crate::pages::Page,
    /// The new-pocket field's text.
    name: String,
}

impl Bit for Pocket {
    fn title(&self) -> String {
        "Pocket".into()
    }

    fn needs(&self) -> Vec<Need> {
        vec![Need::Pocket]
    }

    fn update(&mut self, event: &Event) -> bool {
        match event {
            Event::Pocket(state) if *state != self.state => {
                if state.current != self.state.current || state.pockets.len() != self.state.pockets.len() {
                    self.page.set(0);
                }
                self.state = state.clone();
                true
            }
            // Opening starts with an empty new-pocket field.
            Event::Command(invocation) if invocation.name == format!("bit.{}.open", self.id) => {
                self.page.set(0) | !std::mem::take(&mut self.name).is_empty()
            }
            _ => false,
        }
    }

    fn closed(&self) -> Node {
        view::closed(&self.state)
    }

    fn open(&self) -> Option<Node> {
        Some(view::open(&self.id, &self.name, &self.state, &self.page))
    }

    fn command(&mut self, name: &str, arg: Option<&str>) -> bool {
        match name {
            "page" => self.page.select(arg),
            "name" => {
                let text = arg.unwrap_or_default();
                let changed = self.name != text;
                if changed {
                    self.name = text.to_string();
                }
                changed
            }
            _ => false,
        }
    }

    fn glance(&self) -> Vec<Glance> {
        let newest = self.state.items.first().map(logic::name);
        let note = match self.state.items.len() {
            0 => String::new(),
            1 => "1 item".into(),
            n => format!("{n} items"),
        };
        let pictures: Vec<_> = self.state.items.iter().filter_map(|item| item.picture.clone()).collect();
        if !pictures.is_empty() {
            let art = Art::Pictures(pictures);
            return vec![Glance::Tile(Tile { line: note, art, ..Tile::new(glyph::POCKET, "Pocket") })];
        }
        vec![Glance::Tile(Tile {
            note,
            line: newest.unwrap_or("Drop things here").into(),
            idle: newest.is_none(),
            ..Tile::new(glyph::POCKET, "Pocket")
        })]
    }

    fn takes_drops(&self) -> bool {
        true
    }

    fn refresh_on_open(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use mochi_core::command::{Action, Invocation};
    use mochi_core::drag::{Carried, Drag};
    use mochi_ui::glyph;

    use super::*;

    fn bit() -> Box<dyn Bit> {
        let locale = mochi_core::time::LocaleNames::english();
        create(&Options::new(), &BitContext { id: "pocket", locale: &locale }).unwrap()
    }

    fn sample() -> PocketState {
        match (KIND.sample)().remove(0) {
            Event::Pocket(state) => state,
            _ => unreachable!(),
        }
    }

    fn with(state: PocketState) -> Box<dyn Bit> {
        let mut bit = bit();
        let event = Event::Pocket(state);
        assert!(bit.update(&event));
        assert!(!bit.update(&event));
        bit
    }

    fn command(name: &str, arg: &str) -> Action {
        Action::Command(Invocation::with_arg(name, arg))
    }

    /// Every draggable button's action and drag, depth first.
    fn drags(node: &Node) -> Vec<(Action, Drag)> {
        let mut out = Vec::new();
        node.visit(&mut |node| {
            if let Node::Drag { content, drag } = node {
                let Node::Button { action, .. } = content.as_ref() else { panic!("a drag that is not a button") };
                out.push((action.clone(), drag.clone()));
            }
        });
        out
    }

    /// Every button's filled flag, by its first text.
    fn filled(node: &Node) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        node.visit(&mut |node| {
            if let Node::Button { content, filled, .. } = node {
                out.push((content.texts().first().map(|t| t.to_string()).unwrap_or_default(), *filled));
            }
        });
        out
    }

    #[test]
    fn needs_the_pocket_and_takes_drops() {
        let bit = bit();
        assert_eq!(bit.needs(), [Need::Pocket]);
        assert_eq!(bit.title(), "Pocket");
        assert!(bit.takes_drops() && bit.refresh_on_open());
        assert!(bit.live().is_none());
    }

    #[test]
    fn unknown_option_is_an_error_naming_it() {
        let locale = mochi_core::time::LocaleNames::english();
        let options = toml::from_str("size = 3").unwrap();
        let error = create(&options, &BitContext { id: "pocket", locale: &locale }).err().unwrap();
        assert_eq!(error.key, Some("size".into()));
    }

    #[test]
    fn closed_shows_the_count_when_there_is_anything() {
        assert_eq!(bit().closed(), Node::icon(glyph::POCKET));
        let closed = with(sample()).closed();
        assert_eq!(closed.texts(), ["6"]);
        assert!(closed.actions().is_empty());
    }

    #[test]
    fn open_has_pockets_mode_and_actions_in_order() {
        let open = with(sample()).open().unwrap();
        let texts = open.texts();
        assert_eq!(texts[..8], ["Desk", "6", "Trip", "2", "Drag files out", "Copy", "Move", "Paste"]);
        assert_eq!(texts[8..11], ["All files", "Clear", "Forget"]);
        let actions = open.actions();
        assert_eq!(
            actions[..10],
            [
                command("pocket.switch", "Desk"),
                command("pocket.switch", "Trip"),
                Action::command("bit.pocket.name"),
                Action::command("pocket.new"),
                command("pocket.mode", "copy"),
                command("pocket.mode", "move"),
                Action::command("pocket.paste"),
                Action::command("pocket.copy"),
                Action::command("pocket.clear"),
                Action::command("pocket.delete"),
            ]
        );
        let filled = filled(&open);
        assert_eq!(
            filled[..4],
            [("Desk".into(), true), ("Trip".into(), false), ("Copy".into(), true), ("Move".into(), false)]
        );
        let moving = with(PocketState { moves: true, current: 1, ..sample() }).open().unwrap();
        let filled = self::filled(&moving);
        assert_eq!(
            filled[..4],
            [("Desk".into(), false), ("Trip".into(), true), ("Copy".into(), false), ("Move".into(), true)]
        );
    }

    #[test]
    fn all_files_drags_and_copies_the_present_files() {
        let open = with(PocketState { moves: true, ..sample() }).open().unwrap();
        let (action, drag) = drags(&open).remove(0);
        assert_eq!(action, Action::command("pocket.copy"));
        let files = [
            "C:\\Users\\bt\\Pictures\\Screenshots\\blob.png",
            "D:\\DEV\\mochi",
            "C:\\Users\\bt\\Documents\\Invoice 2026-12.pdf",
        ];
        assert_eq!(drag.items, files.map(|f| Carried::File(f.into())));
        assert!(drag.moves);
        assert_eq!(drag.after, Some(Invocation::with_arg("pocket.dragged", "6,2,1")));

        // One present file: still offered, carrying only that file; no Forget with one pocket.
        let state = sample();
        let items = state.items.into_iter().filter(|i| [3, 4, 6].contains(&i.id)).collect();
        let one = PocketState { pockets: vec![("Desk".into(), 3)], items, ..PocketState::default() };
        let open = with(one).open().unwrap();
        let texts = open.texts();
        assert!(texts.contains(&"All files") && !texts.contains(&"Forget"));
        let (_, drag) = drags(&open).remove(0);
        assert_eq!(drag.items, [Carried::File(files[0].into())]);

        // Only text and a missing file: nothing to copy as files.
        let items = sample().items.into_iter().filter(|i| [3, 4].contains(&i.id)).collect();
        let none = PocketState { pockets: vec![("Desk".into(), 2)], items, ..PocketState::default() };
        let open = with(none).open().unwrap();
        let texts = open.texts();
        assert!(!texts.contains(&"All files") && texts.contains(&"Clear"));
    }

    #[test]
    fn items_open_copy_or_refresh_by_kind() {
        let open = with(sample()).open().unwrap();
        let actions = open.actions();
        let rows: Vec<_> = actions[10..].chunks(2).map(|pair| pair.to_vec()).collect();
        let open_it = |path: &str| Action::Open(path.into());
        assert_eq!(
            rows,
            [
                vec![open_it("C:\\Users\\bt\\Pictures\\Screenshots\\blob.png"), command("pocket.remove", "6")],
                vec![open_it("https://www.rust-lang.org/learn"), command("pocket.remove", "5")],
                vec![command("pocket.copy", "4"), command("pocket.remove", "4")],
                vec![Action::command("bit.pocket.refresh"), command("pocket.remove", "3")],
                vec![open_it("D:\\DEV\\mochi"), command("pocket.remove", "2")],
                vec![open_it("C:\\Users\\bt\\Documents\\Invoice 2026-12.pdf"), command("pocket.remove", "1")],
            ]
        );
        let texts = open.texts();
        for shown in ["blob.png", "Screenshots", "rust-lang.org/learn", "Meeting notes", "old-report.pdf", "missing"] {
            assert!(texts.contains(&shown), "{shown}");
        }
        assert!(!texts.iter().any(|t| t.contains("ship the Pocket")));
    }

    #[test]
    fn items_drag_themselves_except_missing_files() {
        let open = with(sample()).open().unwrap();
        let drags = drags(&open);
        // All files first, then every item but the missing one.
        let items: Vec<_> = drags[1..].iter().map(|(_, d)| (d.items.clone(), d.after.clone().unwrap())).collect();
        let after = |id: &str| Invocation::with_arg("pocket.dragged", id);
        assert_eq!(
            items,
            [
                (vec![Carried::File("C:\\Users\\bt\\Pictures\\Screenshots\\blob.png".into())], after("6")),
                (vec![Carried::Link("https://www.rust-lang.org/learn".into())], after("5")),
                (vec![Carried::Text("Meeting notes\n- ship the Pocket".into())], after("4")),
                (vec![Carried::File("D:\\DEV\\mochi".into())], after("2")),
                (vec![Carried::File("C:\\Users\\bt\\Documents\\Invoice 2026-12.pdf".into())], after("1")),
            ]
        );
        assert!(drags.iter().all(|(_, d)| !d.moves));
    }

    #[test]
    fn older_items_can_be_copied_and_dragged_without_removing_newer_ones() {
        let items = (1..=13)
            .rev()
            .map(|id| PocketItem {
                id,
                kind: PocketKind::Text,
                value: format!("note {id}"),
                missing: false,
                saved: false,
                picture: None,
            })
            .collect();
        let mut bit = with(PocketState { pockets: vec![("Pocket".into(), 13)], items, ..PocketState::default() });
        let first = bit.open().unwrap();
        assert!(first.texts().contains(&"note 4") && !first.texts().contains(&"note 3"));
        assert!(first.actions().contains(&command("bit.pocket.page", "1")));
        assert!(bit.command("page", Some("1")));
        let last = bit.open().unwrap();
        assert!(last.actions().contains(&command("bit.pocket.page", "0")));
        assert!(last.actions().contains(&command("pocket.copy", "1")));
        assert_eq!(drags(&last).last().unwrap().1.items, [Carried::Text("note 1".into())]);
    }

    #[test]
    fn empty_pocket_says_how_to_fill_it() {
        let open = with(PocketState { pockets: vec![("Pocket".into(), 0)], ..PocketState::default() }).open().unwrap();
        assert!(open.texts().contains(&view::EMPTY));
        assert!(open.actions().contains(&Action::command("pocket.paste")));
        assert!(!open.actions().contains(&Action::command("pocket.clear")));
        assert!(drags(&open).is_empty());
    }

    #[test]
    fn name_field_resets_on_open() {
        let mut bit = with(sample());
        assert!(bit.command("name", Some("Work")));
        assert!(!bit.command("name", Some("Work")));
        assert!(matches!(bit.open().unwrap(), Node::Column { children, .. }
            if matches!(&children[0], Node::Wrap { children, .. }
                if matches!(children.last(), Some(Node::Input { value, .. }) if value == "Work"))));
        assert!(bit.update(&Event::Command(Invocation::new("bit.pocket.open"))));
        assert!(!bit.update(&Event::Command(Invocation::new("bit.pocket.open"))));
        assert!(!bit.command("other", None));
    }
}
