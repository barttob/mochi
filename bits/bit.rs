//! The interface every Bit implements: a closed look for the Bar, an optional open look, what clicks do, and what
//! it shows in the Blob while something runs or happens.

use mochi_core::command::Action;
use mochi_core::events::{Event, Need, Picture};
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
    /// Open a popover with `item_look(key)` next to the item clicked, or close it if it is showing; `fetch` runs as
    /// it opens, to ask a service for what the look shows (such as a jump list). The look is asked for again after
    /// every `update` that returned true.
    OpenItem {
        key: String,
        fetch: Option<Action>,
    },
    Do(Action),
    Nothing,
}

/// How much an activity or a peek matters; when the Blob has no room for all of them, higher wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Background things, such as a song.
    Ambient,
    /// Things the user started and is waiting on, such as a timer.
    Running,
    /// Things that need attention now, such as a reminder.
    Alert,
}

/// A compact look for the Blob: something running (an activity) or something that just happened (a peek).
#[derive(Clone, Debug, PartialEq)]
pub struct Activity {
    /// One row, at most about 200 DIPs wide: the Blob shows two activities side by side.
    pub look: Node,
    pub level: Level,
}

/// What a Bit says at a glance on the Blob's home tab.
#[derive(Clone, Debug, PartialEq)]
pub enum Glance {
    /// A small card; a click on it opens the Bit's tab.
    Tile(Tile),
    /// A card of the Bit's own, as wide as the tab.
    Wide(Node),
    /// Such a card while there are few small ones, else the tile: for one that takes much of the tab's height.
    Tall(Node, Tile),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub icon: char,
    pub title: String,
    /// A word or two at the right of the title, such as a count.
    pub note: String,
    pub line: String,
    /// `line` says that nothing is going on.
    pub idle: bool,
    pub art: Art,
}

/// What a tile shows beside its words, where there is room.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Art {
    #[default]
    None,
    /// The tile's icon in a ring filled this far (0 to 1).
    Ring(f32),
    /// The first two of these.
    Pictures(Vec<Picture>),
}

impl Tile {
    pub fn new(icon: char, title: &str) -> Self {
        Self { icon, title: title.into(), note: String::new(), line: String::new(), idle: false, art: Art::None }
    }
}

/// Gives a new Bit the last state of everything, in no particular order. A Bit may take one answer only after another
/// (Weather finds the place, then takes its forecast), so it hears them again until it asks for nothing new.
pub fn catch_up<'a>(bit: &mut dyn Bit, known: impl Iterator<Item = &'a Event> + Clone) {
    loop {
        let asked = bit.needs();
        known.clone().for_each(|event| {
            bit.update(event);
        });
        if bit.needs() == asked {
            return;
        }
    }
}

/// A widget. Bits hold only plain data and never call Windows: services feed them `Event`s, and the host turns
/// their `Node`s into pixels and their `Action`s into effects.
pub trait Bit: Send {
    /// Services this Bit needs while it is on screen. Asked again after every `update`.
    fn needs(&self) -> Vec<Need>;

    /// Services it needs only while its open look is showing, such as the camera; `needs` has all others.
    fn open_needs(&self) -> Vec<Need> {
        Vec::new()
    }

    /// The name of its tab in the Blob, e.g. `Media`.
    fn title(&self) -> String;

    /// Takes in an event (every event goes to every Bit); returns true when a look changed.
    fn update(&mut self, event: &Event) -> bool;

    /// What the pill on the Bar shows. Keep it one row: the Bar is 24 to 96 DIPs thick. A Bar at the side of the screen
    /// stacks it (`mochi_ui::layout_upright`): give names and titles a `max_width`, which turns them there, and values
    /// none, which breaks them between words.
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

    /// What the Blob shows while something of this Bit runs (a song plays, a timer counts), or None.
    fn live(&self) -> Option<Activity> {
        None
    }

    /// Something that just happened, for the Blob to show for a moment. Asked once after each `update` that
    /// returned true; a Bit hands each peek out only once.
    fn take_peek(&mut self) -> Option<Activity> {
        None
    }

    /// Its cards on the Blob's home tab, while it is one of the Blob's tabs.
    fn glance(&self) -> Vec<Glance> {
        Vec::new()
    }

    /// Whether the user is in a focus session's focus phase (the Timers Bit), so other Bits keep quiet: the
    /// controller tells every Bit through `Event::Focus`.
    fn focusing(&self) -> bool {
        false
    }

    /// Whether things dragged onto the Blob are for this Bit: its tab opens while something is dragged over the
    /// Blob, and what is dropped goes out as `Outgoing::Dropped`. The first such tab takes them.
    fn takes_drops(&self) -> bool {
        false
    }

    /// Whether opening its tab or popover should refresh what its services report (`bit.<id>.refresh`), such as
    /// checking that files are still where they were.
    fn refresh_on_open(&self) -> bool {
        false
    }

    /// What a click on item `key` (a `Node::Item` in its closed or open look) does.
    fn item_click(&self, key: &str, click: Click) -> Response {
        let _ = (key, click);
        Response::Nothing
    }

    /// The popover `Response::OpenItem(key)` asks for, such as a jump list or an app's windows.
    fn item_look(&self, key: &str) -> Option<Node> {
        let _ = key;
        None
    }

    /// What resting the pointer on item `key` shows beside it, such as live previews or a tooltip; it closes when
    /// the pointer leaves both. None shows nothing.
    fn item_peek(&self, key: &str) -> Option<Node> {
        let _ = key;
        None
    }

    /// What to do when the pointer comes to rest on item `key` (true) or leaves it after resting (false), such as
    /// telling a tray icon's app to show its own pop-up.
    fn item_hover(&self, key: &str, resting: bool) -> Option<Action> {
        let _ = (key, resting);
        None
    }

    /// What to do when item `key` was dragged to position `to` (0 is first) among the items of the same look.
    fn item_moved(&self, key: &str, to: usize) -> Option<Action> {
        let _ = (key, to);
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
