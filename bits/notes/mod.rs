//! The notes Bit: write something down, and read, add to and open the notes in a folder.

mod logic;
mod view;

use mochi_core::events::{Event, Need, Note, NotesState};
use mochi_ui::Node;

use crate::bit::{Bit, BitContext, Kind};
use crate::options::{self, OptionError, Options};
use crate::pages::Page;

pub const KIND: Kind = Kind {
    name: "notes",
    summary: "Notes in a folder of text files: write one, read it, add to it",
    create,
    sample: || {
        let note = |id, title: &str, text: &str| Note {
            id,
            title: title.into(),
            path: format!("C:\\Users\\Ana\\Notes\\{title}.md"),
            text: text.into(),
            cut: false,
        };
        let packing = "# Packing for Gdansk\n\n- the blue coat and the good shoes, because it will snow on Friday\n\
                       - chargers\n- a book for the train";
        let notes = vec![
            note(1, "Packing for Gdansk", packing),
            note(2, "Idea for the garden", "Idea for the garden\nPlant the herbs by the kitchen door"),
            note(3, "Wi-Fi at the office", "Wi-Fi at the office\nAsk Tom for the guest code"),
        ];
        vec![Event::Notes(NotesState { notes, shown: None, problem: None })]
    },
};

fn create(options: &Options, ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    options::only(options, &["folder"])?;
    let folder = options::folder(options, "folder")?;
    Ok(Box::new(Notes {
        id: ctx.id.to_string(),
        folder,
        state: NotesState::default(),
        draft: String::new(),
        page: Page::default(),
    }))
}

struct Notes {
    id: String,
    folder: String,
    state: NotesState,
    draft: String,
    /// Of the list, or of the note shown.
    page: Page,
}

impl Notes {
    fn shown(&self) -> Option<&Note> {
        self.state.notes.iter().find(|note| Some(note.id) == self.state.shown)
    }
}

impl Bit for Notes {
    fn title(&self) -> String {
        "Notes".into()
    }

    fn needs(&self) -> Vec<Need> {
        vec![Need::Notes { folder: self.folder.clone() }]
    }

    fn update(&mut self, event: &Event) -> bool {
        match event {
            Event::Notes(state) => {
                if state.shown != self.state.shown {
                    self.page.set(0);
                    // What was typed for one note is not meant for another.
                    self.draft.clear();
                }
                let changed = *state != self.state;
                self.state = state.clone();
                changed
            }
            Event::Command(invocation) if invocation.name == format!("bit.{}.open", self.id) => self.page.set(0),
            _ => false,
        }
    }

    fn command(&mut self, name: &str, arg: Option<&str>) -> bool {
        match name {
            "draft" => {
                let text = arg.unwrap_or_default();
                std::mem::replace(&mut self.draft, text.to_string()) != text
            }
            "page" => self.page.select(arg),
            _ => false,
        }
    }

    fn closed(&self) -> Node {
        view::closed()
    }

    fn open(&self) -> Option<Node> {
        let problem = self.state.problem.as_deref();
        Some(match self.shown() {
            Some(note) => view::note(&self.id, note, &self.draft, problem, &self.page),
            None => view::list(&self.id, &self.state.notes, &self.draft, problem, &self.page),
        })
    }

    fn tooltip(&self) -> Option<String> {
        Some(match self.state.notes.as_slice() {
            [] => "Write a note".into(),
            [note] => note.title.clone(),
            [note, rest @ ..] => format!("{}\nand {} more", note.title, rest.len()),
        })
    }

    fn refresh_on_open(&self) -> bool {
        // The files may have changed in an editor.
        true
    }
}

#[cfg(test)]
mod tests {
    use mochi_core::command::{Action, Invocation};
    use mochi_core::time::LocaleNames;

    use super::*;

    fn bit(options: &str) -> Result<Box<dyn Bit>, OptionError> {
        create(&toml::from_str(options).unwrap(), &BitContext { id: "notes", locale: &LocaleNames::english() })
    }

    fn sample() -> NotesState {
        match (KIND.sample)().remove(0) {
            Event::Notes(state) => state,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn lists_notes_and_opens_one() {
        let mut bit = bit("").unwrap();
        assert!(bit.open().unwrap().texts().contains(&"Nothing written down yet"));
        assert!(bit.update(&Event::Notes(sample())));
        assert!(!bit.update(&Event::Notes(sample())));
        let open = bit.open().unwrap();
        assert!(open.texts().contains(&"Plant the herbs by the kitchen door"), "{:?}", open.texts());
        let show = |id: &str| Action::Command(Invocation::with_arg("notes.show", id));
        assert!(open.actions().contains(&show("2")) && open.actions().contains(&Action::command("notes.new")));

        bit.command("draft", Some("half a tho"));
        bit.update(&Event::Notes(NotesState { shown: Some(1), ..sample() }));
        let open = bit.open().unwrap();
        assert!(open.texts().contains(&"- chargers"), "{:?}", open.texts());
        for action in [
            Action::command("notes.append"),
            Action::command("notes.show"),
            Action::Command(Invocation::with_arg("notes.edit", "1")),
            Action::Command(Invocation::with_arg("notes.remove", "1")),
        ] {
            assert!(open.actions().contains(&action), "{action:?}");
        }
        let mut drafts = Vec::new();
        open.visit(&mut |node| {
            if let Node::Input { value, .. } = node {
                drafts.push(value.clone());
            }
        });
        assert_eq!(drafts, [""], "a new note's draft does not go to another note");
    }

    #[test]
    fn long_notes_have_pages_and_say_when_there_is_more() {
        let mut bit = bit("").unwrap();
        let text = (1..=40).map(|n| format!("line {n}\n")).collect();
        let long = Note { id: 9, title: "Long".into(), path: "C:\\Long.md".into(), text, cut: true };
        bit.update(&Event::Notes(NotesState { notes: vec![long], shown: Some(9), problem: Some("Oh no".into()) }));
        let shows = |bit: &dyn Bit, text: &str| bit.open().unwrap().texts().contains(&text);
        assert!(shows(bit.as_ref(), "line 1") && !shows(bit.as_ref(), "line 40"));
        assert!(shows(bit.as_ref(), "Oh no"));
        assert!(bit.command("page", Some("2")));
        assert!(shows(bit.as_ref(), "line 40") && shows(bit.as_ref(), view::MORE));
    }

    #[test]
    fn checks_the_folder() {
        assert_eq!(bit("").unwrap().needs(), [Need::Notes { folder: String::new() }]);
        let needs = bit("folder = 'D:\\Notes'").unwrap().needs();
        assert_eq!(needs, [Need::Notes { folder: "D:\\Notes".into() }]);
        for wrong in ["folder = 'Notes'", "folder = 3"] {
            assert_eq!(bit(wrong).err().unwrap().key.as_deref(), Some("folder"), "{wrong}");
        }
    }
}
