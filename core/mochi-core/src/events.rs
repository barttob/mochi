//! What services tell the interface thread, and what Bits ask services for.
//!
//! Every service runs off the interface thread and reports through `Event`s; Bits declare `Need`s, and a service
//! runs exactly while at least one Bit on screen needs it.

use crate::command::Invocation;
use crate::time::LocalTime;

/// A window or app icon owned by Windows (an `HICON`), drawn by the painter. Plain data, safe to keep around.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct IconRef(pub isize);

/// The application window in front, as the Window Bit shows it. Mochi's own windows are never reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowSummary {
    /// The window handle, as the `arg` of `window.*` commands.
    pub id: isize,
    pub title: String,
    /// Executable name without extension, e.g. `Code`.
    pub app: String,
    pub icon: Option<IconRef>,
    pub maximised: bool,
    pub topmost: bool,
}

/// What the current media session is playing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MediaState {
    /// The app that owns the session, e.g. `Spotify`.
    pub app: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub can_previous: bool,
    pub can_next: bool,
    pub can_play_pause: bool,
    pub can_seek: bool,
    pub position_ms: Option<u64>,
    pub duration_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SystemStats {
    /// All processors together, 0 to 100.
    pub cpu_percent: f32,
    pub memory_used: u64,
    pub memory_total: u64,
    /// Bytes per second over all network adapters since the last sample.
    pub net_down: u64,
    pub net_up: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PowerState {
    pub on_battery: bool,
    /// None on machines without a battery.
    pub battery_percent: Option<u8>,
    pub charging: bool,
    pub saver: bool,
}

/// Where a Custom Bit's text comes from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// A command line run with `cmd /d /c`, without a window; its standard output is the result.
    Command(String),
    /// A file read as UTF-8.
    File(String),
    /// An http or https address fetched with GET.
    Url(String),
}

/// Something a Bit needs while it is on screen. Equal needs share one service.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Need {
    /// `Event::Time` every minute, or every second with `seconds`.
    Clock { seconds: bool },
    /// `Event::Foreground` whenever the window in front or its title changes.
    Foreground,
    /// `Event::Media` whenever the media session changes.
    Media,
    /// `Event::System` every `every_ms` milliseconds.
    System { every_ms: u32 },
    /// `Event::Power` whenever the power state changes.
    Power,
    /// `Event::Output { key, .. }` now and then every `every_ms` (0: only on `ServiceCommand::Refresh`).
    Output { key: String, source: Source, every_ms: u32 },
}

/// A request to a running service.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ServiceCommand {
    MediaPlayPause,
    MediaNext,
    MediaPrevious,
    /// Jump to this fraction (0 to 1) of the track.
    MediaSeek(f32),
    /// Fetch now instead of waiting for the next interval.
    Refresh,
}

/// The state of mochi.toml as read from disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigFile {
    Missing,
    Text(String),
    Unreadable(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Time(LocalTime),
    Foreground(Option<WindowSummary>),
    Media(Option<MediaState>),
    System(SystemStats),
    Power(PowerState),
    Output {
        key: String,
        result: Result<String, String>,
    },
    /// mochi.toml was created, changed or removed.
    Config(ConfigFile),
    /// A command from a hotkey, `mochi run`, or another thread.
    Command(Invocation),
}

impl Event {
    /// Which kind of state this event carries, so surfaces can keep the latest of each and hand it to Bits they
    /// create later; None for events that are not state.
    pub fn state_key(&self) -> Option<String> {
        Some(match self {
            Event::Time(_) => "time".into(),
            Event::Foreground(_) => "foreground".into(),
            Event::Media(_) => "media".into(),
            Event::System(_) => "system".into(),
            Event::Power(_) => "power".into(),
            Event::Output { key, .. } => format!("output:{key}"),
            Event::Config(_) | Event::Command(_) => return None,
        })
    }
}
