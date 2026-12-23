//! Mochi Bits: small widgets for the Bar and the Blob. Adding one is one folder here and one line in `KINDS`.

pub mod bit;
pub mod format;
mod month;
pub mod options;
mod pages;
pub mod resolve;

pub mod ai;
pub mod calendar;
pub mod clipboard;
pub mod clock;
pub mod custom;
pub mod desktops;
pub mod home;
pub mod launcher;
pub mod media;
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
pub mod weather;
pub mod window;
pub mod world;

pub use bit::{Activity, Bit, BitContext, Click, Glance, Kind, Level, Response, Tile};

/// Reserve a column without adding height or stretching the content's own hit targets.
fn lane(width: f32, content: mochi_ui::Node, align: mochi_ui::Align) -> mochi_ui::Node {
    use mochi_ui::Node;
    let strut = Node::Row { children: vec![Node::Spacer(0.0), Node::Spacer(0.0)], gap: Some(width) };
    Node::Column { children: vec![strut, content], gap: Some(0.0), align }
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
    timers::KIND,
    clipboard::KIND,
    pocket::KIND,
    home::KIND,
    calendar::KIND,
    weather::KIND,
    todo::KIND,
    world::KIND,
    tasks::KIND,
    tray::KIND,
    status::KIND,
    launcher::KIND,
    pings::KIND,
    desktops::KIND,
    snap::KIND,
];
