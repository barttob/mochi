//! The pocket Bit: named pockets for files, text and links dragged or pasted into the Blob, to drag or copy out again.

mod config;
mod logic;
mod view;

use mochi_core::events::{Event, Need, PocketItem, PocketKind, PocketState};
use mochi_ui::Node;

use crate::bit::{Bit, BitContext, Kind};
use crate::options::{OptionError, Options};

pub const KIND: Kind = Kind {
    name: "pocket",
    summary: "Named pockets for files, text and links dragged or pasted in, to drag or copy out again",
    create,
    sample: || {
        let item = |id, kind, value: &str, missing| PocketItem { id, kind, value: value.into(), missing, saved: false };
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
    Ok(Box::new(Pocket { id: ctx.id.to_string(), state: PocketState::default(), name: String::new() }))
}

struct Pocket {
    id: String,
    state: PocketState,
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
                self.state = state.clone();
                true
            }
            // Opening starts with an empty new-pocket field.
            Event::Command(invocation) if invocation.name == format!("bit.{}.open", self.id) => {
                !std::mem::take(&mut self.name).is_empty()
            }
            _ => false,
        }
    }

    fn closed(&self) -> Node {
        view::closed(&self.state)
    }

    fn open(&self) -> Option<Node> {
        Some(view::open(&self.id, &self.name, &self.state))
    }

    fn command(&mut self, name: &str, arg: Option<&str>) -> bool {
        match name {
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
        collect(node, &mut out);
        out
    }

    fn collect(node: &Node, out: &mut Vec<(Action, Drag)>) {
        match node {
            Node::Drag { content, drag } => match content.as_ref() {
                Node::Button { action, .. } => out.push((action.clone(), drag.clone())),
                _ => panic!("a drag that is not a button"),
            },
            Node::Row { children, .. } | Node::Column { children, .. } => children.iter().for_each(|c| collect(c, out)),
            _ => {}
        }
    }

    /// Every button's filled flag, by its first text.
    fn filled(node: &Node) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        fn walk(node: &Node, out: &mut Vec<(String, bool)>) {
            match node {
                Node::Button { content, filled, .. } => {
                    out.push((content.texts().first().map(|t| t.to_string()).unwrap_or_default(), *filled))
                }
                Node::Row { children, .. } | Node::Column { children, .. } => {
                    children.iter().for_each(|c| walk(c, out))
                }
                Node::Drag { content, .. } => walk(content, out),
                _ => {}
            }
        }
        walk(node, &mut out);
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
        assert_eq!(texts[..7], ["Desk", "6", "Trip", "2", "Copy", "Move", "Paste"]);
        assert_eq!(texts[7..10], ["All files", "Clear", "Forget"]);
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
                vec![command("pocket.remove", "6"), open_it("C:\\Users\\bt\\Pictures\\Screenshots\\blob.png")],
                vec![command("pocket.remove", "5"), open_it("https://www.rust-lang.org/learn")],
                vec![command("pocket.remove", "4"), command("pocket.copy", "4")],
                vec![command("pocket.remove", "3"), Action::command("bit.pocket.refresh")],
                vec![command("pocket.remove", "2"), open_it("D:\\DEV\\mochi")],
                vec![command("pocket.remove", "1"), open_it("C:\\Users\\bt\\Documents\\Invoice 2026-12.pdf")],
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
    fn shows_ten_items_then_how_many_more() {
        let items = (1..=13)
            .rev()
            .map(|id| PocketItem {
                id,
                kind: PocketKind::Text,
                value: format!("note {id}"),
                missing: false,
                saved: false,
            })
            .collect();
        let open = with(PocketState { pockets: vec![("Pocket".into(), 13)], items, ..PocketState::default() }).open();
        let texts = open.unwrap().texts().into_iter().map(String::from).collect::<Vec<_>>();
        assert!(texts.contains(&"note 4".to_string()) && !texts.contains(&"note 3".to_string()));
        assert_eq!(texts.last().map(String::as_str), Some("3 more"));
    }

    #[test]
    fn empty_pocket_says_how_to_fill_it() {
        let open = with(PocketState { pockets: vec![("Pocket".into(), 0)], ..PocketState::default() }).open().unwrap();
        assert_eq!(open.texts(), ["Pocket", "0", "Copy", "Move", "Paste", view::EMPTY]);
        assert!(drags(&open).is_empty());
    }

    #[test]
    fn name_field_resets_on_open() {
        let mut bit = with(sample());
        assert!(bit.command("name", Some("Work")));
        assert!(!bit.command("name", Some("Work")));
        assert!(matches!(bit.open().unwrap(), Node::Column { children, .. }
            if matches!(&children[0], Node::Row { children, .. }
                if matches!(children.last(), Some(Node::Input { value, .. }) if value == "Work"))));
        assert!(bit.update(&Event::Command(Invocation::new("bit.pocket.open"))));
        assert!(!bit.update(&Event::Command(Invocation::new("bit.pocket.open"))));
        assert!(!bit.command("other", None));
    }
}
