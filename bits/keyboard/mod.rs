//! The Keyboard Bit: the language being typed in. A click switches to the next one, a right click lists them.

mod view;

use mochi_core::command::Action;
use mochi_core::events::{Event, Need};
use mochi_core::layouts::{Layout, Layouts};
use mochi_ui::{Node, glyph};

use crate::bit::{Bit, BitContext, Click, Glance, Kind, Response, Tile};
use crate::options::{self, OptionError, Options};

pub const KIND: Kind = Kind {
    name: "keyboard",
    summary: "The language you type in: click for the next keyboard layout, right-click for all of them",
    create,
    sample,
};

fn sample() -> Vec<Event> {
    let layout = |id, code: &str, language: &str, keyboard: &str| Layout {
        id,
        code: code.into(),
        language: language.into(),
        keyboard: keyboard.into(),
    };
    let list = vec![
        layout(0x0409_0409, "ENG", "English (United States)", "US"),
        layout(0x0415_0415, "POL", "Polish (Poland)", "Polish (Programmers)"),
        layout(0x0407_0407, "DEU", "German (Germany)", "German"),
    ];
    vec![Event::Layouts(Layouts { list, current: 0x0409_0409 })]
}

fn create(options: &Options, _ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    options::only(options, &[])?;
    Ok(Box::new(Keyboard { state: Layouts::default() }))
}

struct Keyboard {
    state: Layouts,
}

impl Bit for Keyboard {
    fn title(&self) -> String {
        "Keyboard".into()
    }

    fn needs(&self) -> Vec<Need> {
        vec![Need::Layouts]
    }

    fn update(&mut self, event: &Event) -> bool {
        match event {
            Event::Layouts(state) if *state != self.state => {
                self.state = state.clone();
                true
            }
            _ => false,
        }
    }

    fn closed(&self) -> Node {
        view::closed(self.state.current())
    }

    fn open(&self) -> Option<Node> {
        Some(view::open(&self.state))
    }

    fn tooltip(&self) -> Option<String> {
        self.state.current().map(view::words)
    }

    fn click(&self, click: Click) -> Response {
        match click {
            Click::Left if self.state.neighbour(false).is_some() => Response::Do(Action::command("keyboard.next")),
            Click::Left | Click::Right => Response::ToggleOpen,
            Click::Middle => Response::Nothing,
        }
    }

    fn wheel(&self, steps: i32) -> Option<Action> {
        let name = match steps {
            0 => return None,
            1.. => "keyboard.previous",
            _ => "keyboard.next",
        };
        self.state.neighbour(false).map(|_| Action::command(name))
    }

    fn glance(&self) -> Vec<Glance> {
        let Some(layout) = self.state.current() else { return Vec::new() };
        let line = layout.language.clone();
        vec![Glance::Tile(Tile { line, ..Tile::new(glyph::KEYBOARD, "Keyboard") })]
    }
}

#[cfg(test)]
mod tests {
    use mochi_core::command::Invocation;

    use super::*;

    fn bit() -> Box<dyn Bit> {
        let locale = mochi_core::time::LocaleNames::english();
        create(&Options::new(), &BitContext { id: "keyboard", locale: &locale }).unwrap()
    }

    #[test]
    fn shows_the_language_and_switches() {
        let mut bit = bit();
        let event = sample().remove(0);
        assert!(bit.update(&event) && !bit.update(&event));
        assert_eq!(bit.closed().texts().last(), Some(&"ENG"));
        assert_eq!(bit.tooltip().unwrap(), "English (United States) · US");
        assert_eq!(bit.click(Click::Left), Response::Do(Action::command("keyboard.next")));
        assert_eq!(bit.click(Click::Right), Response::ToggleOpen);
        assert_eq!(bit.wheel(1), Some(Action::command("keyboard.previous")));
        assert_eq!(bit.wheel(-1), Some(Action::command("keyboard.next")));
        let open = bit.open().unwrap();
        assert!(open.texts().contains(&"Polish (Programmers)"));
        assert!(open.actions().contains(&Action::Command(Invocation::with_arg("keyboard.use", "04150415"))));
    }

    #[test]
    fn with_one_layout_there_is_nothing_to_switch_to() {
        let mut bit = bit();
        assert_eq!(bit.click(Click::Left), Response::ToggleOpen, "before the first answer");
        let Event::Layouts(mut state) = sample().remove(0) else { unreachable!() };
        state.list.truncate(1);
        bit.update(&Event::Layouts(state));
        assert_eq!(bit.click(Click::Left), Response::ToggleOpen);
        assert_eq!(bit.wheel(1), None);
    }
}
