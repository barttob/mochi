//! Mochi Bits: small widgets for the Bar and the Blob. Adding one is one folder here and one line in `KINDS`.

pub mod bit;
pub mod format;
pub mod options;
pub mod resolve;

pub mod calendar;
pub mod clipboard;
pub mod clock;
pub mod custom;
pub mod launcher;
pub mod media;
pub mod pings;
pub mod pocket;
pub mod power;
pub mod status;
pub mod system;
pub mod tasks;
pub mod timers;
pub mod tray;
pub mod window;

pub use bit::{Activity, Bit, BitContext, Click, Kind, Level, Response};

/// Every kind of Bit. The name is what mochi.toml uses, as a Bit id or as `type = "<name>"`.
pub const KINDS: &[Kind] = &[
    clock::KIND,
    window::KIND,
    media::KIND,
    system::KIND,
    power::KIND,
    custom::KIND,
    timers::KIND,
    clipboard::KIND,
    pocket::KIND,
    calendar::KIND,
    tasks::KIND,
    tray::KIND,
    status::KIND,
    launcher::KIND,
    pings::KIND,
];
