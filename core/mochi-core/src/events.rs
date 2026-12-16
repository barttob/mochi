//! What services tell the interface thread, and what Bits ask services for.
//!
//! Every service runs off the interface thread and reports through `Event`s; Bits declare `Need`s, and a service
//! runs exactly while at least one Bit on screen needs it.

use crate::command::Invocation;
use crate::drag::{Carried, Effect};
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

/// An audio output device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDevice {
    /// Windows' endpoint id, as the argument of `media.output`.
    pub id: String,
    /// What Windows' sound settings call it, e.g. `Speakers (Realtek(R) Audio)`.
    pub name: String,
}

/// The audio output devices that are on, and which one is the default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioState {
    pub devices: Vec<AudioDevice>,
    /// The id of the default output device, if there is one.
    pub default: Option<String>,
}

/// What to do with what password managers copy (they mark it as not for clipboard history).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Secrets {
    /// Never record it.
    #[default]
    Skip,
    /// Record it encrypted for the user (DPAPI), show it hidden, and decrypt it only to copy it again.
    Encrypt,
}

/// One clipboard history entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipEntry {
    /// Stable while the entry exists; the argument of `clipboard.*` commands.
    pub id: u64,
    /// The text; empty for a secret.
    pub text: String,
    /// From a password manager, kept encrypted.
    pub secret: bool,
    pub pinned: bool,
    /// When it was copied.
    pub copied: LocalTime,
}

/// A reminder the user typed in plain words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reminder {
    /// Stable while the reminder exists; the argument of `reminders.remove`.
    pub id: u64,
    pub at: LocalTime,
    pub text: String,
}

/// What a pocket item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PocketKind {
    File,
    Folder,
    Text,
    Link,
}

/// One thing in a pocket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PocketItem {
    /// Stable while the item exists; the argument of `pocket.*` commands.
    pub id: u64,
    pub kind: PocketKind,
    /// The full path of a file or folder, the text, or the web address.
    pub value: String,
    /// A file or folder that is no longer where it was.
    pub missing: bool,
    /// A copy Pocket saved itself (something dropped or pasted as data, such as a picture from a browser); taking
    /// the item out deletes it.
    pub saved: bool,
}

/// The pockets, and what the one shown holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PocketState {
    /// Every pocket's name and how many things it holds, in the order they were made. Never empty.
    pub pockets: Vec<(String, usize)>,
    /// The index in `pockets` of the one shown, which drops and pastes go to.
    pub current: usize,
    /// What the pocket shown holds, newest first.
    pub items: Vec<PocketItem>,
    /// Dragging files out moves them (true) or copies them (false).
    pub moves: bool,
}

/// What a Puff pop-up is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PuffKind {
    Volume,
    Microphone,
    Brightness,
    CapsLock,
    Battery,
    /// Drives and audio devices connected or removed.
    Devices,
}

impl PuffKind {
    pub const ALL: [PuffKind; 6] = [
        PuffKind::Volume,
        PuffKind::Microphone,
        PuffKind::Brightness,
        PuffKind::CapsLock,
        PuffKind::Battery,
        PuffKind::Devices,
    ];

    /// Its name in mochi.toml's `[puff] show`.
    pub fn name(self) -> &'static str {
        match self {
            PuffKind::Volume => "volume",
            PuffKind::Microphone => "microphone",
            PuffKind::Brightness => "brightness",
            PuffKind::CapsLock => "caps_lock",
            PuffKind::Battery => "battery",
            PuffKind::Devices => "devices",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }
}

/// Something Puff shows for a moment: a volume, brightness or battery level, a switch, or a device.
#[derive(Clone, Debug, PartialEq)]
pub struct PuffNews {
    pub kind: PuffKind,
    /// From 0 to 1, for news with a level (volume, brightness, battery).
    pub level: Option<f32>,
    /// Muted, switched off, unplugged or removed: shown crossed out or muted.
    pub off: bool,
    /// What happened, in words: the device's name, `Caps Lock on`, `Charging`, `USB drive (E:) connected`.
    pub text: String,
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
    /// `Event::Audio` whenever output devices come, go or the default changes.
    Audio,
    /// `Event::Clipboard` whenever the history changes. Keeps the newest `keep` unpinned entries; `save` keeps the
    /// history on disk, encrypted for the user, between runs (pins are always kept).
    Clipboard { keep: u16, secrets: Secrets, save: bool },
    /// `Event::Reminders` at start and whenever reminders are added or removed.
    Reminders,
    /// `Event::Pocket` at start and whenever a pocket changes.
    Pocket,
    /// `Event::Puff` whenever one of `kinds` changes (never for the state at start). `volume_keys` keeps the volume
    /// keys from Windows, so its own pop-up stays hidden, and changes the volume instead.
    Puff { kinds: Vec<PuffKind>, volume_keys: bool },
}

/// A request to a running service.
#[derive(Clone, Debug, PartialEq)]
pub enum ServiceCommand {
    MediaPlayPause,
    MediaNext,
    MediaPrevious,
    /// Jump to this fraction (0 to 1) of the track.
    MediaSeek(f32),
    /// Make the device with this id the default output.
    SetOutput(String),
    /// Put a history entry back on the clipboard (decrypting a secret).
    ClipCopy(u64),
    ClipPin(u64, bool),
    ClipRemove(u64),
    /// Forget every entry that is not pinned.
    ClipClear,
    /// Add a reminder typed in plain words, read with `when::parse` against the time now.
    ReminderAdd(String),
    ReminderRemove(u64),
    /// Put things in the pocket shown. Text that is one web address or the full path of an existing file becomes
    /// a link or a file; data is saved as a file of Pocket's own.
    PocketAdd(Vec<Carried>),
    /// Put what is on the clipboard in the pocket shown.
    PocketPaste,
    /// Put an item on the clipboard (files as files, to paste in Explorer); None: every file in the pocket shown.
    PocketCopy(Option<u64>),
    /// Take an item out of its pocket. Files stay where they are.
    PocketRemove(u64),
    /// Take everything out of the pocket shown.
    PocketClear,
    /// Dragging files out moves them (true) or copies them (false).
    PocketMoves(bool),
    /// Make a pocket with this name and show it.
    PocketNew(String),
    /// Show the pocket with this name.
    PocketSwitch(String),
    /// Rename the pocket shown.
    PocketRename(String),
    /// Forget the pocket shown; the last one left is emptied instead.
    PocketDelete,
    /// Items were dragged out and the drop ended with this effect.
    PocketDragged(Vec<u64>, Effect),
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
    Audio(AudioState),
    /// The clipboard history, newest first.
    Clipboard(Vec<ClipEntry>),
    /// Every reminder, soonest first.
    Reminders(Vec<Reminder>),
    Pocket(PocketState),
    /// Something Puff shows; news, not state.
    Puff(PuffNews),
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
            Event::Audio(_) => "audio".into(),
            Event::Clipboard(_) => "clipboard".into(),
            Event::Reminders(_) => "reminders".into(),
            Event::Pocket(_) => "pocket".into(),
            Event::Puff(_) | Event::Config(_) | Event::Command(_) => return None,
        })
    }
}
