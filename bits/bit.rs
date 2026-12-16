//! The interface every Bit implements: a closed look for the Bar, an optional open look, and what clicks do.

use mochi_core::command::Action;
use mochi_core::events::{Event, Need};
use mochi_core::time::LocaleNames;
use mochi_ui::Node;

use crate::options::{OptionError, Options};

/// What a Bit is given when it is created.
pub struct BitContext<'a> {
    /// Its id in mochi.toml, e.g. `clock` or `vpn`; commands for it are `bit.<id>.open` and `bit.<id>.refresh`.
    pub id: &'a str,
    pub locale: &'a LocaleNames,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Left,
    Right,
    Middle,
}

/// What the host does after a click.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Response {
    /// Open the open look, or close it if it is showing.
    ToggleOpen,
    Do(Action),
    Nothing,
}

/// A widget. Bits hold only plain data and never call Windows: services feed them `Event`s, and the host turns
/// their `Node`s into pixels and their `Action`s into effects.
pub trait Bit: Send {
    /// Services this Bit needs while it is on screen. Asked again after every `update`.
    fn needs(&self) -> Vec<Need>;

    /// Takes in an event (every event goes to every Bit); returns true when a look changed.
    fn update(&mut self, event: &Event) -> bool;

    /// What the pill on the Bar shows. Keep it one row: the Bar is 24 to 96 DIPs thick.
    fn closed(&self) -> Node;

    /// The popover's content, or None when the Bit has no open look.
    fn open(&self) -> Option<Node> {
        None
    }

    fn tooltip(&self) -> Option<String> {
        None
    }

    /// What a click on the pill does when mochi.toml does not say. Left click opens the open look by default.
    fn click(&self, click: Click) -> Response {
        match click {
            Click::Left if self.open().is_some() => Response::ToggleOpen,
            _ => Response::Nothing,
        }
    }

    /// Handles `bit.<id>.<name> [arg]` for names other than `open` and `refresh` (which the host handles), such as
    /// a calendar's `next_month`. Returns true when a look changed.
    fn command(&mut self, name: &str, arg: Option<&str>) -> bool {
        let _ = (name, arg);
        false
    }

    /// What `steps` wheel notches do (positive is away from the user) when mochi.toml does not say.
    fn wheel(&self, steps: i32) -> Option<Action> {
        let _ = steps;
        None
    }
}

/// Creates a Bit from its mochi.toml options (the host has already removed `type` and the `on_*` keys).
pub type Create = fn(&Options, &BitContext) -> Result<Box<dyn Bit>, OptionError>;

/// A kind of Bit, as listed in `KINDS`.
#[derive(Clone, Copy)]
pub struct Kind {
    pub name: &'static str,
    /// One line for documentation and `mochi bits`.
    pub summary: &'static str,
    pub create: Create,
    /// Events that put a freshly created Bit into a typical state, for previews and visual tests.
    pub sample: fn() -> Vec<Event>,
}
