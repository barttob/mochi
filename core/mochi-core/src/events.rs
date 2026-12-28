//! What services tell the interface thread, and what Bits ask services for.
//!
//! Every service runs off the interface thread and reports through `Event`s; Bits declare `Need`s, and a service
//! runs exactly while at least one Bit on screen needs it.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use crate::command::Invocation;
use crate::drag::{Carried, Effect};
use crate::time::LocalTime;

/// A window or app icon (an `HICON`), drawn by the painter. Plain data, safe to keep around.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct IconRef {
    pub handle: isize,
    /// Tells apart icons that Windows gave the same handle at different times, so a painter never shows a stale
    /// picture: each copy Mochi makes gets a new serial (`fresh`); handles an app owns have 0 (`borrowed`).
    pub serial: u64,
}

impl IconRef {
    /// An icon an app owns, such as a window's own icon.
    pub const fn borrowed(handle: isize) -> Self {
        Self { handle, serial: 0 }
    }

    /// An icon Mochi created or copied and will destroy itself.
    pub fn fresh(handle: isize) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self { handle, serial: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) }
    }
}

/// How an app's taskbar progress looks (`ITaskbarList3::SetProgressState`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProgressState {
    Normal,
    Paused,
    Error,
    /// Busy without a known amount; `value` means nothing.
    Indeterminate,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TaskProgress {
    pub state: ProgressState,
    /// 0 to 1.
    pub value: f32,
}

/// One window on the taskbar.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskWindow {
    /// The window handle, as the argument of `tasks.activate` and `window.*` commands.
    pub id: isize,
    pub title: String,
    pub icon: Option<IconRef>,
    /// It is the window in front.
    pub active: bool,
    pub minimised: bool,
    /// It asks for attention (`FlashWindowEx`) and has not been activated since.
    pub flashing: bool,
    pub progress: Option<TaskProgress>,
    /// The overlay an app put on its button (`ITaskbarList3::SetOverlayIcon`), such as an unread count, with what
    /// it means.
    pub badge: Option<(IconRef, String)>,
}

/// An app on the taskbar: pinned, running, or both.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskApp {
    /// What identifies it across runs: its AppUserModelID, else its executable's full path in lower case. May
    /// contain spaces, so it comes last in command arguments.
    pub key: String,
    /// What people call it, e.g. `Visual Studio Code`.
    pub name: String,
    pub icon: Option<IconRef>,
    pub pinned: bool,
    /// Its windows, the most recently active first; empty when only pinned.
    pub windows: Vec<TaskWindow>,
}

/// Every app on the taskbar, in the order shown (pins first, in the user's order, then the others as they
/// started, unless moved). `Win+1` is the first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TasksState {
    pub apps: Vec<TaskApp>,
}

/// One entry of a jump list: an app's task (`New window`) or a recent or pinned file.
#[derive(Clone, Debug, PartialEq)]
pub struct JumpItem {
    /// For `tasks.jump`; valid until the next jump list arrives.
    pub id: u64,
    pub title: String,
    pub icon: Option<IconRef>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct JumpCategory {
    /// E.g. `Tasks`, `Recent`, `Pinned`, or an app's own heading.
    pub name: String,
    pub items: Vec<JumpItem>,
}

/// An app's jump list, as asked for with `tasks.jumplist`.
#[derive(Clone, Debug, PartialEq)]
pub struct JumpList {
    /// The `TaskApp::key` it belongs to.
    pub app: String,
    pub categories: Vec<JumpCategory>,
}

/// Where a tray icon shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TrayRule {
    /// On the Bar.
    Always,
    /// On the Bar for a minute after its icon or tooltip changes, else only in Crumbs.
    Active,
    /// Only in Crumbs.
    #[default]
    Never,
}

/// One notification area icon an app added (`Shell_NotifyIcon`).
#[derive(Clone, Debug, PartialEq)]
pub struct TrayIcon {
    /// What identifies it across runs: its GUID, else its app's executable path and its own id. May contain
    /// spaces, so it comes last in command arguments.
    pub key: String,
    pub icon: Option<IconRef>,
    /// Its tooltip; may be several lines.
    pub tip: String,
    /// The app's name, e.g. `Discord`, for search and when the tip is empty.
    pub app: String,
    /// The app shows its own pop-up on hover (`NOTIFYICON_VERSION_4` without `NIF_SHOWTIP`), so Mochi shows none.
    pub own_popup: bool,
    pub rule: TrayRule,
    /// It changed in the last minute; with `TrayRule::Active` it is on the Bar now.
    pub recent: bool,
}

/// The notification area, in the user's order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrayState {
    pub icons: Vec<TrayIcon>,
    /// The tray has been handed back to Windows (`tray.windows`): Mochi receives no icons until `tray.mochi`.
    pub windows_tray: bool,
}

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

/// A small square picture, such as a song's cover. Cheap to clone; the same pixels are the same picture.
#[derive(Clone)]
pub struct Picture(Arc<Pixels>);

struct Pixels {
    /// Made from the pixels, so a painter can keep what it made of them.
    id: u64,
    side: u32,
    /// Blue, green, red and alpha of each pixel, row by row, the colours already multiplied by alpha.
    bytes: Vec<u8>,
    colour: Option<[u8; 3]>,
}

impl Picture {
    /// `bytes` holds `side` × `side` pixels of four bytes; `colour` is the one that stands for the whole picture.
    pub fn new(side: u32, bytes: Vec<u8>, colour: Option<[u8; 3]>) -> Self {
        debug_assert_eq!(bytes.len(), (side * side * 4) as usize);
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        Self(Arc::new(Pixels { id: hasher.finish(), side, bytes, colour }))
    }

    pub fn id(&self) -> u64 {
        self.0.id
    }

    pub fn side(&self) -> u32 {
        self.0.side
    }

    pub fn pixels(&self) -> &[u8] {
        &self.0.bytes
    }

    /// Red, green and blue of the colour that stands for it.
    pub fn colour(&self) -> Option<[u8; 3]> {
        self.0.colour
    }
}

impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        self.0.id == other.0.id
    }
}

impl Eq for Picture {}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Picture({:x}, {} px)", self.0.id, self.0.side)
    }
}

/// What the current media session is playing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MediaState {
    /// The app that owns the session, e.g. `Spotify`.
    pub app: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// The cover, when the app gives one.
    pub art: Option<Picture>,
    pub playing: bool,
    pub can_previous: bool,
    pub can_next: bool,
    pub can_play_pause: bool,
    pub can_seek: bool,
    pub position_ms: Option<u64>,
    pub duration_ms: Option<u64>,
}

/// A graphics card.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GpuStats {
    pub name: String,
    /// Its busiest engine, 0 to 100, as in Task Manager.
    pub percent: f32,
    /// Degrees Celsius; None when the driver does not say, or the card did nothing since the last sample.
    pub temperature: Option<f32>,
    /// Memory of its own, in bytes.
    pub memory_used: u64,
    pub memory_total: u64,
}

/// A built-in drive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DriveStats {
    /// `C:`.
    pub name: String,
    pub used: u64,
    pub total: u64,
}

/// The readings of `SystemStats` that cost Windows far more than the others, so they are only taken while they show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SystemDetail {
    pub network: bool,
    pub gpus: bool,
}

impl SystemDetail {
    pub const ALL: Self = Self { network: true, gpus: true };

    pub fn or(self, other: Self) -> Self {
        Self { network: self.network || other.network, gpus: self.gpus || other.gpus }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SystemStats {
    /// All processors together, 0 to 100.
    pub cpu_percent: f32,
    pub memory_used: u64,
    pub memory_total: u64,
    /// Bytes per second over all network adapters since the last sample.
    pub net_down: u64,
    pub net_up: u64,
    /// The one with the most memory first.
    pub gpus: Vec<GpuStats>,
    /// The one with Windows on it first.
    pub drives: Vec<DriveStats>,
    /// Bytes per second over all drives since the last sample.
    pub disk_read: u64,
    pub disk_written: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PowerState {
    pub on_battery: bool,
    /// None on machines without a battery.
    pub battery_percent: Option<u8>,
    pub charging: bool,
    pub saver: bool,
    /// Windows' power mode (the overlay of the Balanced plan); None when this PC or plan has none.
    pub mode: Option<PowerMode>,
    /// Mochi keeps the PC and screen awake (`ServiceCommand::KeepAwake`).
    pub keep_awake: bool,
}

/// Windows' power mode, as Settings › System › Power shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PowerMode {
    BestEfficiency,
    Balanced,
    BestPerformance,
}

/// A Wi-Fi network in range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WifiNetwork {
    pub ssid: String,
    /// Signal quality, 0 to 100.
    pub signal: u8,
    /// Needs a password or other sign-in.
    pub secured: bool,
    /// Windows has a saved profile for it, so connecting needs nothing more.
    pub known: bool,
    pub connected: bool,
}

/// The Wi-Fi adapter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WifiState {
    /// Its radio is on.
    pub on: bool,
    /// The network it is connected to.
    pub connected: Option<String>,
    /// Signal quality of that network, 0 to 100.
    pub signal: u8,
    /// Networks in range, strongest first; filled after `ServiceCommand::Refresh` (opening the Panel scans).
    pub networks: Vec<WifiNetwork>,
    /// Windows refused the list of networks (location access is off for desktop apps): Settings › Privacy ›
    /// Location turns it on.
    pub list_denied: bool,
}

/// A VPN connection Windows knows (Settings › Network › VPN).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpnConnection {
    pub name: String,
    pub connected: bool,
}

/// The connections the Panel shows. `None` fields are things this PC lacks; the Panel leaves them out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetworkState {
    pub wifi: Option<WifiState>,
    /// A cable is plugged in and connected.
    pub wired: bool,
    /// Windows reports a connection to the internet.
    pub internet: bool,
    pub vpns: Vec<VpnConnection>,
    /// Mobile hotspot: on or off; None when it cannot be shared (no connection or adapter for it).
    pub hotspot: Option<bool>,
    pub airplane: Option<bool>,
}

/// What kind of thing a Bluetooth device is, for its icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BluetoothKind {
    Audio,
    Input,
    Phone,
    Other,
}

/// A paired Bluetooth device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BluetoothDevice {
    /// Windows' device id, the argument of `bluetooth.connect` and `bluetooth.disconnect`.
    pub id: String,
    pub name: String,
    pub kind: BluetoothKind,
    pub connected: bool,
    /// Battery level, 0 to 100, when the device reports one.
    pub battery: Option<u8>,
}

/// Bluetooth; `radio` None means this PC has no Bluetooth.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BluetoothState {
    pub radio: Option<bool>,
    pub devices: Vec<BluetoothDevice>,
}

/// A screen whose brightness Mochi can set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenBrightness {
    /// Stable while the screen is connected; the first word of `display.brightness`'s argument.
    pub id: String,
    /// What Windows calls the screen, e.g. `DELL U2720Q`.
    pub name: String,
    /// The built-in screen (set through Windows), not an external one (set over DDC/CI).
    pub internal: bool,
    /// 0 to 100.
    pub level: u8,
}

/// How Windows uses several screens (Win+P).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Projection {
    PcOnly,
    Duplicate,
    Extend,
    SecondOnly,
}

/// The screens' settings the Panel shows. `None` fields are things this PC lacks or Windows did not report.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DisplayState {
    pub screens: Vec<ScreenBrightness>,
    pub night_light: Option<bool>,
    /// Apps use the dark theme (Settings › Personalisation › Colours).
    pub dark: bool,
    /// None with a single screen.
    pub projection: Option<Projection>,
}

/// An audio output device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDevice {
    /// Windows' endpoint id, as the argument of `media.output`.
    pub id: String,
    /// What Windows' sound settings call it, e.g. `Speakers (Realtek(R) Audio)`.
    pub name: String,
}

/// A level and mute, as Windows' volume mixer shows them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VolumeLevel {
    /// 0 to 1.
    pub level: f32,
    pub muted: bool,
}

/// An app playing sound, with its own volume.
#[derive(Clone, Debug, PartialEq)]
pub struct AppVolume {
    /// Stable while the app plays: the first word of `audio.app_volume`'s and `audio.app_mute`'s argument.
    pub id: String,
    /// What Windows' volume mixer calls it.
    pub name: String,
    pub volume: VolumeLevel,
}

/// The audio devices that are on, which ones are the defaults, their volumes, and the apps playing sound.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioState {
    /// Output devices.
    pub devices: Vec<AudioDevice>,
    /// The id of the default output device, if there is one.
    pub default: Option<String>,
    /// Input devices (microphones).
    pub inputs: Vec<AudioDevice>,
    pub default_input: Option<String>,
    /// The default output's volume.
    pub output: Option<VolumeLevel>,
    /// The default input's volume.
    pub input: Option<VolumeLevel>,
    /// Apps with an audio session on the default output: system sounds first, then in the order Windows lists them.
    pub apps: Vec<AppVolume>,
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

/// Something to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Todo {
    /// Stable while Mochi runs; the argument of `todo.*` commands.
    pub id: u64,
    pub text: String,
    pub done: bool,
}

/// A note: a text file of the user's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// Stable while Mochi runs; the argument of `notes.*` commands.
    pub id: u64,
    /// Its file's name without the extension.
    pub title: String,
    pub path: String,
    /// What is in it, or how it starts when it is long.
    pub text: String,
    /// The file has more than `text`.
    pub cut: bool,
    /// The Notes Bit can change it: `text` is all of it, and no longer than `notes::LONGEST`.
    pub editable: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotesState {
    /// The one changed last first.
    pub notes: Vec<Note>,
    /// The id of the note open in the Notes Bit, which `notes.append` adds to.
    pub shown: Option<u64>,
    /// Why the last change, or reading the folder, did not work.
    pub problem: Option<String>,
}

/// A picture file, with a small square of it once read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PictureFile {
    pub path: String,
    /// Its name without the extension.
    pub name: String,
    pub picture: Option<Picture>,
}

/// What to take a picture of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureKind {
    /// A part of the screen chosen in Windows' snipping tool.
    Region,
    /// The window in front.
    Window,
    /// The screen under the pointer.
    Screen,
    /// A video, made with Windows' snipping tool.
    Record,
}

/// The screenshots taken last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CapturesState {
    pub folder: String,
    /// The newest first.
    pub shots: Vec<PictureFile>,
}

/// The pictures to choose a wallpaper from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WallpapersState {
    pub folder: String,
    /// How many there are.
    pub count: usize,
    /// The page of them shown, from 0, and how many pages there are.
    pub page: usize,
    pub pages: usize,
    pub shown: Vec<PictureFile>,
    /// The full path of the wallpaper now.
    pub current: Option<String>,
    pub problem: Option<String>,
}

/// What the camera shows, or why it shows nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MirrorNews {
    Frame(Picture),
    /// There is no such camera.
    Missing,
    /// Windows' privacy settings keep Mochi from the camera.
    Denied,
    Failed(String),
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
    /// What a picture file shows, for the newest few.
    pub picture: Option<Picture>,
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

/// What Pings does with an app's notifications.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PingRule {
    /// In the list, and a peek in the Blob when one arrives.
    #[default]
    Show,
    /// In the list only.
    Quiet,
    /// Left out of Mochi; Windows still shows them.
    Hide,
}

impl PingRule {
    pub const ALL: [PingRule; 3] = [PingRule::Show, PingRule::Quiet, PingRule::Hide];

    /// Its name in `pings.rule`.
    pub fn name(self) -> &'static str {
        match self {
            PingRule::Show => "show",
            PingRule::Quiet => "quiet",
            PingRule::Hide => "hide",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|rule| rule.name() == name)
    }
}

/// Whether Mochi can read notifications.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PingsAccess {
    /// Reading works.
    #[default]
    Allowed,
    /// This copy of Mochi runs without its identity package (a build that is not installed, or installed without
    /// a signed package), so Windows will not let it read notifications.
    NoIdentity,
    /// The user or a policy said no (Settings › Privacy & security › Notifications).
    Denied,
    /// Windows' notification listener failed or is missing.
    Unavailable,
}

/// One notification an app sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ping {
    /// Stable while Mochi runs and in the saved history; the argument of `pings.*` commands.
    pub id: u64,
    /// The app's AppUserModelID: what rules are kept by. May contain spaces, so it comes last in command arguments.
    pub app: String,
    /// What people call the app, e.g. `Outlook`.
    pub app_name: String,
    /// The first line of the notification.
    pub title: String,
    /// The other lines, joined by line breaks.
    pub body: String,
    pub arrived: LocalTime,
    /// Still in Windows' notification centre; false once dismissed there or in Mochi (history).
    pub current: bool,
    /// A login code found in it (`pings::login_code`), for its Copy button.
    pub code: Option<String>,
}

/// The notifications Pings shows, and the rules the user gave apps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PingsState {
    pub access: PingsAccess,
    /// Newest first: the ones in Windows' notification centre and the history, apps with `PingRule::Hide` included.
    pub pings: Vec<Ping>,
    /// Apps the user gave a rule other than `Show`, by AppUserModelID, with the app's name.
    pub rules: Vec<(String, String, PingRule)>,
    /// A fullscreen app, a game or a presentation was in front when this was sent (Windows'
    /// `SHQueryUserNotificationState`), so a ping arriving now should not peek.
    pub busy: bool,
}

/// What a Pop result is, for its icon, its label and how it ranks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PopKind {
    /// A Start menu app, desktop or Store.
    App,
    File,
    Folder,
    Bookmark,
    /// A page from a browser's history.
    History,
    /// A browser profile, opened in its own window.
    Profile,
    /// A web shortcut (`gh mochi`) or the web search fallback.
    Web,
    /// A calculation, a unit conversion, a date or a time somewhere else.
    Answer,
    Colour,
    /// A Mochi command.
    Command,
    /// A timer or focus session to start.
    Timer,
    /// A Windows settings page.
    Setting,
    /// An open window.
    Window,
    /// A running process.
    Process,
    /// Text from `[pop.snippets]`, pasted into the window that was in front.
    Snippet,
    /// A command line from `[pop.scripts]`.
    Script,
    /// Words about Pop itself: the prefixes, what is being searched.
    Hint,
}

impl PopKind {
    /// What the result list says the result is, e.g. `App`.
    pub fn label(self) -> &'static str {
        match self {
            PopKind::App => "App",
            PopKind::File => "File",
            PopKind::Folder => "Folder",
            PopKind::Bookmark => "Bookmark",
            PopKind::History => "History",
            PopKind::Profile => "Profile",
            PopKind::Web => "Web",
            PopKind::Answer => "Answer",
            PopKind::Timer => "Timer",
            PopKind::Colour => "Colour",
            PopKind::Command => "Command",
            PopKind::Setting => "Settings",
            PopKind::Window => "Window",
            PopKind::Process => "Process",
            PopKind::Snippet => "Snippet",
            PopKind::Script => "Script",
            PopKind::Hint => "",
        }
    }
}

/// The picture beside a Pop result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PopIcon {
    /// The glyph for its kind.
    Kind,
    /// An app's, file's or window's own icon, owned by the Pop service.
    App(IconRef),
    /// A swatch of this colour.
    Colour([u8; 3]),
}

/// Something a Pop result can do; the first of a result's actions is what Enter does, the rest are on Ctrl+K.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PopAction {
    /// E.g. `Open`, `Run as administrator`, `Copy path`.
    pub label: String,
    pub action: crate::command::Action,
}

impl PopAction {
    pub fn new(label: impl Into<String>, action: crate::command::Action) -> Self {
        Self { label: label.into(), action }
    }
}

/// One Pop result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PopItem {
    /// What Pop learns picks by, written `<kind>:<what>` (`app:<id>`, `file:<path>`, `url:<address>` …); empty for
    /// results that are not learned (answers, windows, processes).
    pub key: String,
    pub kind: PopKind,
    pub title: String,
    /// A second, muted line: a path, an address, what an answer was worked out from.
    pub subtitle: String,
    pub icon: PopIcon,
    /// Never empty: the first is what Enter does.
    pub actions: Vec<PopAction>,
}

/// What Pop shows for one query.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PopResults {
    /// The `seq` of the `ServiceCommand::PopQuery` these answer; older ones are dropped.
    pub seq: u64,
    /// Best first.
    pub items: Vec<PopItem>,
    /// Files are still being looked for; another `Event::Pop` with the same `seq` follows.
    pub searching: bool,
}

/// Where Pop finds files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PopFiles {
    /// Everything when it runs, else Windows' search index.
    #[default]
    Auto,
    Everything,
    /// Windows' search index.
    Windows,
    Off,
}

/// What the Pop service indexes and offers, from `[pop]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PopSettings {
    pub files: PopFiles,
    /// Bookmarks, history and profiles of the browsers installed.
    pub browsers: bool,
    /// Remember picks (in `pop.txt`) and rank them higher next time.
    pub learn: bool,
    /// Fetch exchange rates when an amount of money is typed.
    pub currency: bool,
    /// Web shortcuts: keyword and address with `{query}`, in keyword order.
    pub web: Vec<(String, String)>,
    /// The web shortcut offered when a query matches little, if any.
    pub search: Option<String>,
    /// Snippets: name and text.
    pub snippets: Vec<(String, String)>,
    /// Scripts: keyword and command line, `{args}` standing for what is typed after the keyword.
    pub scripts: Vec<(String, String)>,
    /// The ids of the Bits on the Bars and in the Blob, offered as `bit.<id>.open`.
    pub bits: Vec<String>,
    /// The one of them that is a Timers Bit, for `timer 10 min` and `focus 25`.
    pub timers: Option<String>,
}

/// A window Flip offers, as the Flip service lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlipWindow {
    /// The window handle, as the argument of the `window.*` commands.
    pub id: isize,
    pub title: String,
    /// What people call its app, e.g. `Visual Studio Code`; empty when unknown.
    pub app: String,
    pub icon: Option<IconRef>,
    pub minimised: bool,
    /// Kept above other windows (`window.pin`).
    pub topmost: bool,
    /// On another virtual desktop; switching to it moves to that desktop.
    pub elsewhere: bool,
    /// The workspace Mochi Tiles hides it with; switching to it shows that workspace.
    pub workspace: Option<String>,
}

/// What the Flip service tells Flip: the keyboard hook's Alt+Tab, and the windows to show. News, not state.
#[derive(Clone, Debug, PartialEq)]
pub enum FlipNews {
    /// Alt+Tab was pressed (or `flip.open` asked): the windows, the most recently used first. `reverse` starts at
    /// the last window instead of the second; `sticky` stays open after Alt is released (Ctrl+Alt+Tab,
    /// `flip.open`). `at` is when the key was pressed.
    Open { windows: Vec<FlipWindow>, reverse: bool, sticky: bool, at: std::time::Instant },
    /// Tab again (`reverse` with Shift) while Alt is held.
    Step { reverse: bool },
    /// Alt was released: switch to the window chosen.
    Commit,
    /// Escape while Alt is held, or the switch went to Windows: close without switching.
    Cancel,
}

/// What the Flip service lists, from `[flip]`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FlipSettings {
    /// Windows on every virtual desktop, not only the one shown.
    pub all_desktops: bool,
    /// Only windows on the screen of the window in front.
    pub this_screen: bool,
}

/// An app in Start's list, as Box shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoxApp {
    /// Its name inside `shell:AppsFolder`; what a pin names it by.
    pub id: String,
    pub name: String,
    /// The program or shortcut on disk; None for Store apps.
    pub path: Option<String>,
    /// Whether it can run as administrator; Store apps in their container cannot.
    pub admin: bool,
}

/// What the Box service tells Box; each part replaces what Box had of it.
#[derive(Clone, Debug, PartialEq)]
pub enum BoxNews {
    /// Every app in Start's list, by name.
    Apps(std::sync::Arc<[BoxApp]>),
    Pins(crate::pins::Pins),
    /// Full paths of the files opened last, newest first.
    Recent(Vec<String>),
    /// What to call the user.
    Account(String),
    /// Icons asked for with `ServiceCommand::BoxIcons`, by target, owned by the service; None when there is none.
    Icons(Vec<(String, Option<IconRef>)>),
}

/// What the Box service does, from `[box]`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct BoxSettings {
    /// Take the Win key pressed alone from Windows, to open Box instead of Start.
    pub win_key: bool,
    /// Read the files opened last.
    pub recent: bool,
}

/// A window Spread shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpreadWindow {
    pub window: FlipWindow,
    /// The virtual desktop it is on, as an index in `SpreadNews::desktops`.
    pub desktop: usize,
}

/// The windows and desktops to show, for `ServiceCommand::SpreadList`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpreadNews {
    /// Those of the desktop shown first, then the others' in order; each desktop's front to back.
    pub windows: Vec<SpreadWindow>,
    pub desktops: crate::desktops::Desktops,
}

/// What the Spread service does, from `[spread]`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SpreadSettings {
    /// Take Win+Tab from Windows.
    pub win_tab: bool,
    /// Windows on every virtual desktop, not only the one shown.
    pub all_desktops: bool,
}

/// The zones to show while a window is dragged with Shift held; news, not state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapNews {
    Show {
        /// The screen's work area and its zones with their names, pixels.
        work: crate::geometry::Rect,
        zones: Vec<(crate::geometry::Rect, String)>,
        /// Pixels per DIP there.
        scale_percent: u32,
        /// The zone the window goes to if let go now.
        active: Option<usize>,
    },
    Hide,
}

/// What the Snap service does, from `[snap]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct SnapSettings {
    /// Show the zones while a window is dragged with Shift held.
    pub drag: bool,
    /// Between zones and around them, DIPs.
    pub gap: u16,
    /// The zones of screens that have none of their own.
    pub zones: crate::snap::Layout,
    /// Zones by screen, counted from 1, the main one.
    pub screens: Vec<(usize, crate::snap::Layout)>,
}

/// Where to move the window in front.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapMove {
    To(crate::snap::Dir),
    /// The zone after its own, going round.
    Next,
    /// A zone of its screen, by number (from 1) or name.
    Zone(String),
    /// Back to where it was before Snap first moved it.
    Restore,
}

/// A saved set of windows, for the Snap Bit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceSummary {
    pub name: String,
    pub windows: usize,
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

/// A subscription window reported by a CLI, with its reset in Unix seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UsageWindow {
    pub percent: u8,
    pub resets_at: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Subscription {
    pub five_hour: Option<UsageWindow>,
    pub weekly: Option<UsageWindow>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AiConnection {
    #[default]
    Local,
    SigningIn,
    SignedIn,
    MissingCli,
    LoginFailed,
    Refreshing,
    RefreshFailed,
    StorageFailed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClaudeStatusLine {
    #[default]
    Unset,
    Enabled,
    Custom,
    Shared,
    Unsupported,
    Failed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AiUsage {
    pub codex: Subscription,
    pub claude: Subscription,
    pub codex_connection: AiConnection,
    pub codex_online: bool,
    pub claude_connection: AiConnection,
    pub claude_online: bool,
    pub claude_status_line: ClaudeStatusLine,
    pub now: i64,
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
    /// `Event::System` every `every_ms` milliseconds, with the readings of `SystemDetail` as they last were unless
    /// something needs those too.
    System { every_ms: u32 },
    /// These costly readings show; no service of its own, those of `System` hear of it.
    SystemDetail(SystemDetail),
    /// Local subscription snapshots for Codex and Claude Code.
    Ai,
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
    /// `Event::Todos` at start and whenever the to-do list changes.
    Todos,
    /// `Event::Notes` at start and whenever the notes change. `folder` is where they are, "" for Mochi's own.
    Notes { folder: String },
    /// `Event::Captures` for `Refresh` and after each capture, and `Event::Captured` for how one went. `folder` is
    /// where they are kept, "" for Windows' Screenshots; `copy` puts each on the clipboard too.
    Captures { folder: String, copy: bool },
    /// `Event::Wallpapers` for `Refresh` and whenever the page or the wallpaper changes. Shows the next picture of
    /// `folder` ("" for those that come with Windows) every `every_s` seconds (0: never), or any with `shuffle`.
    Wallpapers { folder: String, every_s: u32, shuffle: bool },
    /// `Event::Mirror` about 15 times a second: the camera is on exactly while this is needed. `camera` is part of
    /// its name, "" for the first one; `flip` shows it as a mirror does.
    Mirror { camera: String, flip: bool },
    /// `Event::Zones` once, for these Windows time zone keys, with their clock changes in the year to come.
    Zones(Vec<String>),
    /// `Event::Pocket` at start and whenever a pocket changes.
    Pocket,
    /// `Event::Puff` whenever one of `kinds` changes (never for the state at start). `volume_keys` keeps the volume
    /// keys from Windows, so its own pop-up stays hidden, and changes the volume instead.
    Puff { kinds: Vec<PuffKind>, volume_keys: bool },
    /// `Event::Tasks` whenever the taskbar's windows or pins change, and `Event::JumpList` when asked. `numbers`
    /// takes Win+1 to Win+9 (and Win+Shift+number) from Windows; `progress` poses as the taskbar to receive the
    /// progress and overlay badges apps set (`ITaskbarList3`).
    Tasks { numbers: bool, progress: bool },
    /// `Event::Tray` whenever a notification area icon, its rule or the order changes. Poses as the taskbar to
    /// receive the icons.
    Tray,
    /// `Event::Network` whenever Wi-Fi, the cable, VPNs, the hotspot or airplane mode change; `Refresh` scans for
    /// Wi-Fi networks.
    Network,
    /// `Event::Bluetooth` whenever the radio or a paired device changes.
    Bluetooth,
    /// `Event::Display` whenever brightness, night light, the theme or the screens change; `Refresh` reads
    /// external screens' brightness again (they report no changes).
    Display,
    /// `Event::Pop` for each `ServiceCommand::PopQuery`: Pop's app, browser and file index and its answers.
    Pop(PopSettings),
    /// `Event::Flip` for each Alt+Tab, which the keyboard hook takes from Windows, and for each
    /// `ServiceCommand::FlipList`. Follows which window was used last.
    Flip(FlipSettings),
    /// `Event::Box` with the apps, the pins, recent files and the account at start and when they change, and the
    /// command `box.open` whenever Win is pressed alone (with `win_key`).
    Box(BoxSettings),
    /// `Event::Desktops` at start and whenever a virtual desktop is added, removed, renamed or shown.
    Desktops,
    /// `Event::Tiles` at start and whenever a workspace of Mochi Tiles changes, or it starts or ends; `Refresh` asks it.
    Tiles,
    /// `Event::Layouts` at start and whenever another keyboard layout is typed with, or one is added or removed.
    Layouts,
    /// `Event::Spread` for each `ServiceCommand::SpreadList`, and the command `spread.open` for Win+Tab.
    Spread(SpreadSettings),
    /// Moves windows to zones, `Event::Snap` while one is dragged there, and `Event::Workspaces` at start and
    /// whenever a saved set of windows changes.
    Snap(SnapSettings),
    /// `Event::Pings` at start and whenever a notification arrives or goes, or a rule changes. Keeps the newest
    /// `keep` past notifications as history; `save` keeps it on disk, encrypted for the user, between runs (rules
    /// are always kept).
    Pings { keep: u16, save: bool },
    /// The Mod `name` running for the Bit `bit`: `Event::Mod` at start and whenever what it shows or how it is doing
    /// changes, `Event::ModPeek` for its news. `options` is the Bit's options as JSON.
    Mod { bit: String, name: String, options: String },
    /// The open look of the Mod's Bit `bit` is showing; no service of its own, its Mod hears of it.
    ModOpen { bit: String },
}

/// A request to a running service.
#[derive(Clone, Debug, PartialEq)]
pub enum ServiceCommand {
    CodexLogin,
    CodexConnect,
    CodexDisconnect,
    ClaudeLogin,
    ClaudeConnect,
    ClaudeDisconnect,
    ClaudeStatusLine(bool),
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
    TodoAdd(String),
    /// Tick a to-do off (true) or put it back.
    TodoDone(u64, bool),
    TodoRemove(u64),
    /// Forget every to-do that is done.
    TodoClear,
    /// Write a new note.
    NoteNew(String),
    /// Add a line to the note shown.
    NoteAppend(String),
    /// Show a note in the Notes Bit, or the list.
    NoteShow(Option<u64>),
    /// Replace a note's text.
    NoteWrite {
        id: u64,
        text: String,
    },
    /// Open a note in the program for its kind of file.
    NoteEdit(u64),
    /// Move a note to the Recycle Bin.
    NoteRemove(u64),
    /// Take a picture of the screen after this many seconds.
    Capture {
        kind: CaptureKind,
        wait: u8,
    },
    /// Make the picture at this path the wallpaper.
    WallpaperSet(String),
    /// Go this many pictures on from the wallpaper (back below zero).
    WallpaperStep(isize),
    /// Show this page of pictures, from 0.
    WallpaperPage(usize),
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
    /// Start the app (a new window when it runs), by `TaskApp::key`.
    TaskLaunch(String),
    /// Keep an app on the taskbar (true) or stop keeping it.
    TaskPin(String, bool),
    /// Show an app at this position (0 is first) among the apps.
    TaskMove(String, usize),
    /// Ask every window of an app to close.
    TaskClose(String),
    /// What Win+`number` does (1 to 10, 10 being Win+0): bring that app's window to the front, cycle its windows
    /// when one is already in front, or start it; with `new`, start another instance.
    TaskNumber {
        number: u8,
        new: bool,
    },
    /// Send the app's jump list as `Event::JumpList`.
    TaskJumpList(String),
    /// Open an entry of the last jump list sent, by `JumpItem::id`.
    TaskJump(u64),
    /// A click on a tray icon, passed to its app as the Windows tray would.
    TrayClick(String, TrayClick),
    /// The pointer came over a tray icon (true) or left it: its app may show or hide its own pop-up.
    TrayHover(String, bool),
    TrayRule(String, TrayRule),
    /// Show a tray icon at this position (0 is first).
    TrayMove(String, usize),
    /// Hand the tray back to Windows (false) or take it again (true); remembered between runs.
    TrayMochi(bool),
    /// Make the device with this id the default input.
    SetInput(String),
    /// Set the default output's (false) or input's (true) volume, 0 to 1.
    SetVolume {
        input: bool,
        level: f32,
    },
    /// Mute the default output (false) or input (true); None toggles.
    SetMute {
        input: bool,
        muted: Option<bool>,
    },
    /// Set an app's volume, by `AppVolume::id`.
    SetAppVolume(String, f32),
    /// Mute an app; None toggles.
    SetAppMute(String, Option<bool>),
    /// Turn the Wi-Fi radio on or off.
    WifiPower(bool),
    /// Connect to a network by SSID (Windows' sign-in page when it is new and secured).
    WifiConnect(String),
    WifiDisconnect,
    VpnConnect(String),
    VpnDisconnect(String),
    Hotspot(bool),
    Airplane(bool),
    BluetoothPower(bool),
    BluetoothConnect(String),
    BluetoothDisconnect(String),
    /// Set a screen's brightness (by `ScreenBrightness::id`), 0 to 100.
    SetBrightness(String, u8),
    NightLight(bool),
    DarkMode(bool),
    SetProjection(Projection),
    SetPowerMode(PowerMode),
    /// Keep the PC and screen awake while Mochi runs (true), or let them sleep again.
    KeepAwake(bool),
    /// Pop opened: look at the open windows, the processes and the apps again.
    PopOpened,
    /// Search for `text` as typed in Pop (prefix included); the answer carries `seq`.
    PopQuery {
        seq: u64,
        text: String,
    },
    /// The result with `PopItem::key` was picked after typing `query`.
    PopPicked {
        query: String,
        key: String,
    },
    /// Forget the picks of a result.
    PopForget(String),
    /// List the windows for Flip, staying open (`flip.open`).
    FlipList,
    /// Flip received the windows of an Alt+Tab; without this soon after, the service gives the Alt+Tab to Windows.
    FlipAck,
    /// Flip cannot show: give the Alt+Tab under way to Windows' own switcher.
    FlipHandOver,
    /// Box opened: look at the recent files again.
    BoxOpened,
    /// Send the icons of these targets (what `shell.launch` takes).
    BoxIcons(Vec<String>),
    /// Change what is pinned to Box.
    BoxEdit(crate::pins::PinEdit),
    /// Box cannot show: open Windows' Start instead.
    BoxHandOver,
    /// List the windows and desktops for Spread.
    SpreadList,
    /// Move a window to the desktop with this GUID, then list again.
    SpreadMove {
        window: isize,
        desktop: String,
    },
    SnapMove(SnapMove),
    /// Save the open windows and their places under this name.
    SnapSave(String),
    /// Put a saved set of windows back in place, starting the apps that are missing.
    SnapOpen(String),
    /// Put those windows of a saved set back in place that are open, starting nothing.
    SnapArrange(String),
    SnapForget(String),
    /// Remove a notification from Windows' notification centre; it stays in the history.
    PingDismiss(u64),
    /// Remove every notification from Windows' notification centre; they stay in the history.
    PingClear,
    /// Forget a notification (removing it from Windows' notification centre too).
    PingForget(u64),
    /// Forget every notification that is no longer in Windows' notification centre.
    PingForgetHistory,
    /// What Pings does with an app's notifications, by AppUserModelID.
    PingRule(String, PingRule),
    /// Something the user did with a Mod's Bit.
    Mod(crate::mods::Input),
    /// The costly readings something shows now.
    SystemDetail(SystemDetail),
    /// Fetch now instead of waiting for the next interval.
    Refresh,
}

/// Which click a tray icon got.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrayClick {
    Left,
    Right,
    Middle,
    Double,
    /// Enter or Space on a focused icon.
    Key,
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
    Ai(AiUsage),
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
    /// Every to-do, in the order added.
    Todos(Vec<Todo>),
    Notes(NotesState),
    Captures(CapturesState),
    /// A screenshot was saved, or why not; news, not state.
    Captured(Result<PictureFile, String>),
    Wallpapers(WallpapersState),
    /// What the camera shows; never kept, so no old picture of anyone comes back.
    Mirror(MirrorNews),
    /// The zones one `Need::Zones` asked for.
    Zones(Vec<crate::time::ZoneOffsets>),
    Pocket(PocketState),
    /// Something Puff shows; news, not state.
    Puff(PuffNews),
    /// mochi.toml was created, changed or removed.
    Config(ConfigFile),
    /// A command from another thread of the shell.
    Command(Invocation),
    /// A request from another process, and where its answer goes.
    Poke(crate::poke::Request, crate::poke::Answer),
    Tasks(TasksState),
    JumpList(JumpList),
    Tray(TrayState),
    Network(NetworkState),
    Bluetooth(BluetoothState),
    Display(DisplayState),
    /// Pop's results for a query; answers, not state.
    Pop(PopResults),
    /// Alt+Tab and the windows Flip shows; news, not state.
    Flip(FlipNews),
    /// What Box shows; kept by Box itself.
    Box(BoxNews),
    Desktops(crate::desktops::Desktops),
    /// The workspaces of Mochi Tiles; None when it does not run.
    Tiles(Option<crate::tiles::Tiles>),
    Layouts(crate::layouts::Layouts),
    /// What Spread shows; an answer, not state.
    Spread(SpreadNews),
    Snap(SnapNews),
    /// The saved sets of windows.
    Workspaces(Vec<WorkspaceSummary>),
    Pings(PingsState),
    /// A focus session (the Timers Bit) is in its focus phase (true) or not; the controller sends it on change.
    Focus(bool),
    /// What a Mod shows and how it is doing.
    Mod(crate::mods::State),
    /// A Mod's news for the Blob; news, not state.
    ModPeek {
        bit: String,
        peek: crate::mods::Short,
    },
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
            Event::Ai(_) => "ai".into(),
            Event::Power(_) => "power".into(),
            Event::Output { key, .. } => format!("output:{key}"),
            Event::Audio(_) => "audio".into(),
            Event::Clipboard(_) => "clipboard".into(),
            Event::Reminders(_) => "reminders".into(),
            Event::Todos(_) => "todos".into(),
            Event::Notes(_) => "notes".into(),
            Event::Captures(_) => "captures".into(),
            Event::Wallpapers(_) => "wallpapers".into(),
            Event::Zones(zones) => zones.iter().fold("zones".to_string(), |key, zone| format!("{key}:{}", zone.zone)),
            Event::Pocket(_) => "pocket".into(),
            Event::Tasks(_) => "tasks".into(),
            Event::Tray(_) => "tray".into(),
            Event::Network(_) => "network".into(),
            Event::Bluetooth(_) => "bluetooth".into(),
            Event::Display(_) => "display".into(),
            Event::Pings(_) => "pings".into(),
            Event::Focus(_) => "focus".into(),
            Event::Desktops(_) => "desktops".into(),
            Event::Tiles(_) => "tiles".into(),
            Event::Layouts(_) => "layouts".into(),
            Event::Workspaces(_) => "workspaces".into(),
            Event::Mod(state) => format!("mod:{}", state.bit),
            Event::JumpList(_)
            | Event::Captured(_)
            | Event::Mirror(_)
            | Event::Puff(_)
            | Event::Pop(_)
            | Event::Flip(_)
            | Event::Box(_)
            | Event::Spread(_)
            | Event::Snap(_)
            | Event::ModPeek { .. }
            | Event::Config(_)
            | Event::Command(_)
            | Event::Poke(..) => {
                return None;
            }
        })
    }
}
