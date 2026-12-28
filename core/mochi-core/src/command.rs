//! Named commands: every action has a name that a click, a shortcut or a script can use.
//!
//! An `Action` is what a click or key does: a Mochi command (`power.lock`, `bit.clock.open`), a link or settings
//! page to open (`https://…`, `ms-settings:…`), or a command line to run.

use std::fmt;

/// A command name with an optional argument, written `name` or `name argument`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Invocation {
    pub name: String,
    pub arg: Option<String>,
}

impl Invocation {
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into(), arg: None }
    }

    pub fn with_arg(name: impl Into<String>, arg: impl Into<String>) -> Self {
        Self { name: name.into(), arg: Some(arg.into()) }
    }

    /// Splits `name argument` at the first space.
    pub fn parse(text: &str) -> Self {
        let text = text.trim();
        match text.split_once(char::is_whitespace) {
            Some((name, arg)) => Self::with_arg(name, arg.trim()),
            None => Self::new(text),
        }
    }
}

impl fmt::Display for Invocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.arg {
            Some(arg) => write!(f, "{} {arg}", self.name),
            None => f.write_str(&self.name),
        }
    }
}

/// Commands Mochi always has, with what they do. Bits add `bit.<id>.open` and `bit.<id>.refresh`.
pub const BUILT_IN: &[(&str, &str)] = &[
    ("mochi.quit", "Quit Mochi"),
    ("config.open", "Open mochi.toml in the default editor, creating it first if needed"),
    ("config.reload", "Read mochi.toml again"),
    ("tune.open", "Open Mochi Tune, the settings window"),
    ("flavour.use", "Use a flavour, as Tune does: argument is its name, `mochi` for Mochi's own look"),
    ("profile.use", "Hold a profile on, alone and whatever its conditions, until profile.auto: argument is its name"),
    ("profile.auto", "Let the profiles' conditions choose again after profile.use"),
    ("fresh.check", "Look for a newer Mochi now (it is installed only from Tune, after a click)"),
    ("bar.focus", "Move keyboard focus to the Bar; arrows move, Enter clicks, Esc leaves"),
    ("blob.open", "Open the Blob, or close it when open; argument: the Bit id of the tab to show"),
    ("blob.close", "Close the Blob"),
    ("blob.tab", "Show another tab of the open Blob: a Bit id, next or previous"),
    ("blob.peek", "Show the argument's text in the Blob for a moment"),
    ("pop.open", "Open Pop, the launcher, or close it when open; argument: text to start with, such as `>`"),
    ("pop.close", "Close Pop"),
    ("pop.forget", "Stop suggesting a result Pop learned: argument is its key"),
    ("flip.open", "Open Flip, the window switcher, staying open until a window is picked; or close it when open"),
    ("flip.close", "Close Flip without switching"),
    ("box.open", "Open Box, the start menu, or close it when open"),
    ("box.close", "Close Box"),
    ("box.pin", "Pin to Box: argument is an app's id in shell:AppsFolder, or a file's or folder's full path"),
    ("box.unpin", "Unpin from Box: argument is the app's id or the path"),
    ("spread.open", "Open Spread, every window at once, or close it when open"),
    ("spread.close", "Close Spread without switching"),
    ("desktops.switch", "Show another virtual desktop: argument is its number, 1 is the first"),
    ("desktops.next", "Show the virtual desktop to the right"),
    ("desktops.previous", "Show the virtual desktop to the left"),
    ("desktops.new", "Add a virtual desktop and show it"),
    ("desktops.close", "Close the virtual desktop shown; its windows move to the one beside it"),
    ("tiles.run", "Have Mochi Tiles do one of its commands: argument is the command, such as workspace.show 2"),
    ("keyboard.next", "Type with the next keyboard layout, in the window in front"),
    ("keyboard.previous", "Type with the previous keyboard layout, in the window in front"),
    ("keyboard.use", "Type with a keyboard layout: argument is its handle, such as 04090409 for US English"),
    ("snap.left", "Move the window in front to the zone to the left, or on to the screen there"),
    ("snap.right", "Move the window in front to the zone to the right, or on to the screen there"),
    ("snap.up", "Move the window in front to the zone above"),
    ("snap.down", "Move the window in front to the zone below"),
    ("snap.next", "Move the window in front to the next zone of its screen"),
    ("snap.zone", "Move the window in front to a zone of its screen: argument is its number or name"),
    ("snap.restore", "Put the window in front back where it was before Snap moved it"),
    ("snap.save", "Save the open windows and their places: argument is a name"),
    ("snap.open", "Put saved windows back in place, starting missing apps: argument is the name"),
    ("snap.forget", "Forget saved windows: argument is the name"),
    ("ai.codex.login", "Sign in with Codex in the browser and enable background usage checks"),
    ("ai.codex.connect", "Enable background usage checks with the current Codex sign-in"),
    ("ai.codex.disconnect", "Stop background usage checks without signing out of Codex"),
    ("ai.claude.login", "Sign in to Claude Code and enable status-line and background usage checks"),
    ("ai.claude.connect", "Refresh Claude usage automatically with the current Claude Code sign-in"),
    ("ai.claude.disconnect", "Pause automatic Claude usage checks without changing the status line"),
    ("ai.claude.setup", "Set up Claude Code status-line and background usage checks without signing in again"),
    ("ai.claude.remove", "Remove Mochi’s Claude Code status line"),
    ("shell.launch", "Start an app, file or folder as Explorer would: a path, a shortcut or shell:AppsFolder\\<id>"),
    ("shell.admin", "Run a program or shortcut as administrator (Windows asks first)"),
    (
        "shell.reveal",
        "Show a file or folder in its folder, selected: in File Explorer, or in the program that opens folders instead",
    ),
    ("text.copy", "Put the argument's text on the clipboard"),
    ("text.paste", "Put the argument's text on the clipboard and paste it into the window in front"),
    ("process.end", "End a process: argument is its id"),
    ("power.lock", "Lock the PC"),
    ("power.sleep", "Sleep"),
    ("power.hibernate", "Hibernate"),
    ("power.restart", "Restart"),
    ("power.shutdown", "Shut down"),
    ("power.signout", "Sign out"),
    ("media.play_pause", "Play or pause the current media"),
    ("media.next", "Next track"),
    ("media.previous", "Previous track"),
    ("media.seek", "Jump to a position: argument from 0 to 1"),
    ("media.output", "Make an audio device the default output: argument is its id"),
    ("clipboard.copy", "Put a clipboard history entry back on the clipboard: argument is its id"),
    ("clipboard.pin", "Keep a clipboard history entry: argument is its id"),
    ("clipboard.unpin", "Stop keeping a clipboard history entry: argument is its id"),
    ("clipboard.remove", "Forget a clipboard history entry: argument is its id"),
    ("clipboard.clear", "Forget every clipboard history entry that is not pinned"),
    ("reminders.add", "Add a reminder in plain words, e.g. `reminders.add call Ana tomorrow at 5pm`"),
    ("reminders.remove", "Remove a reminder: argument is its id"),
    ("todo.add", "Add something to the to-do list, e.g. `todo.add buy milk`"),
    ("todo.done", "Tick a to-do off: argument is its id"),
    ("todo.undo", "Put a to-do that is done back: argument is its id"),
    ("todo.remove", "Remove a to-do: argument is its id"),
    ("todo.clear", "Remove every to-do that is done"),
    ("notes.new", "Write a note, e.g. `notes.new idea for the garden`"),
    ("notes.append", "Add a line to the note open in the Notes Bit"),
    ("notes.show", "Open a note in the Notes Bit: argument is its id, or nothing for the list"),
    ("notes.write", "Replace a note's text: its id, a space and the new text"),
    ("notes.edit", "Open a note in the program for its kind of file: argument is its id"),
    ("notes.remove", "Move a note to the Recycle Bin: argument is its id"),
    ("capture.region", "Choose a part of the screen to capture; argument: seconds to wait first"),
    ("capture.window", "Capture the window in front; argument: seconds to wait first"),
    ("capture.screen", "Capture the screen under the pointer; argument: seconds to wait first"),
    ("capture.record", "Record a part of the screen as a video; argument: seconds to wait first"),
    ("capture.text", "Choose a part of the screen and copy the text in it; argument: seconds to wait first"),
    ("wallpapers.set", "Make a picture the wallpaper: argument is its full path"),
    ("wallpapers.next", "Show the next picture of the wallpapers Bit's folder"),
    ("wallpapers.previous", "Show the previous picture of the wallpapers Bit's folder"),
    ("wallpapers.page", "Show another page of the wallpapers Bit: argument is its number, 1 is the first"),
    ("pocket.add", "Put a file path, link or text in the pocket shown"),
    ("pocket.paste", "Put what is on the clipboard in the pocket shown"),
    ("pocket.copy", "Put a pocket item on the clipboard: argument is its id, or nothing for every file"),
    ("pocket.remove", "Take an item out of its pocket (files stay where they are): argument is its id"),
    ("pocket.clear", "Take everything out of the pocket shown"),
    ("pocket.mode", "What dragging files out of Pocket does: copy or move"),
    ("pocket.new", "Make a pocket: argument is its name"),
    ("pocket.switch", "Show another pocket: argument is its name"),
    ("pocket.rename", "Rename the pocket shown: argument is the new name"),
    ("pocket.delete", "Forget the pocket shown (its files stay where they are)"),
    ("pocket.dragged", "Sent after a drag out of Pocket: item ids, comma separated, then the drop's effect"),
    ("window.focus", "Bring a window to the front: argument is its id"),
    ("window.minimise", "Minimise a window: argument is its id, default the one in front"),
    ("window.maximise", "Maximise or restore a window"),
    ("window.pin", "Keep a window on top, or stop keeping it on top"),
    ("window.close", "Close a window"),
    ("tasks.activate", "Bring a window to the front, or minimise it when it is in front: argument is its id"),
    ("tasks.launch", "Start an app on the taskbar (another window when it runs): argument is its key"),
    ("tasks.pin", "Keep an app on the taskbar: argument is its key"),
    ("tasks.unpin", "Stop keeping an app on the taskbar: argument is its key"),
    ("tasks.move", "Move an app on the taskbar: a position (1 is first), then its key"),
    ("tasks.close", "Close every window of an app: argument is its key"),
    ("tasks.number", "What Win+number does: argument 1 to 10, `new 3` starts another instance"),
    ("tasks.jumplist", "Fetch an app's jump list: argument is its key"),
    ("tasks.jump", "Open an entry of the jump list shown: argument is its id"),
    ("tray.click", "Click a tray icon: left, right, middle, double or key, then the icon's key"),
    ("tray.hover", "Tell a tray icon's app the pointer is over it (on) or left (off), then the icon's key"),
    ("tray.rule", "Where a tray icon shows: always (on the Bar), active or never (only in Crumbs), then its key"),
    ("tray.move", "Move a tray icon: a position (1 is first), then its key"),
    ("tray.windows", "Hand the tray back to Windows and show the Windows taskbar if Mochi hid it"),
    ("tray.mochi", "Take the tray from Windows again"),
    (
        "pings.dismiss",
        "Remove a notification from Windows' notification centre (it stays in history): argument is its id",
    ),
    ("pings.clear", "Remove every notification from Windows' notification centre (they stay in history)"),
    ("pings.forget", "Forget a notification, removing it from Windows too: argument is its id"),
    ("pings.forget_history", "Forget every notification that is no longer in Windows' notification centre"),
    ("pings.rule", "What Pings does with an app's notifications: show, quiet (no peek) or hide, then the app's id"),
];

/// Suffixes every Bit gets as `bit.<id>.<suffix>`; Bits may handle more of their own (`bit.clock.next_month`).
pub const BIT_COMMANDS: &[(&str, &str)] =
    &[("open", "Open or close the Bit's open look"), ("refresh", "Fetch the Bit's data now")];

/// True for built-in names and for `bit.<id>.<name>` where `name` is lowercase letters and underscores.
pub fn is_command(name: &str) -> bool {
    if BUILT_IN.iter().chain(crate::panel::COMMANDS).any(|(n, _)| *n == name) {
        return true;
    }
    match name.strip_prefix("bit.").and_then(|rest| rest.rsplit_once('.')) {
        Some((id, suffix)) => {
            !id.is_empty() && !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_lowercase() || c == '_')
        }
        None => false,
    }
}

/// Something a surface asks the app to do. Surfaces never call the app directly: they queue these and wake it.
#[derive(Clone, Debug, PartialEq)]
pub enum Outgoing {
    Action(Action),
    /// Things were dropped on a surface, for the Bit that takes drops (Pocket).
    Dropped(Vec<crate::drag::Carried>),
    /// What is on screen moved or changed (a Bar was shown, hidden or placed again): ask for needs and the Blob's
    /// slot again.
    Rearranged,
    /// A request for the service a surface itself needs (Pop's searches), routed by what it asks.
    Request(crate::events::ServiceCommand),
}

/// What a click, wheel step or key does.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    Command(Invocation),
    /// Opened with the shell: web links, `ms-settings:` pages, files and folders.
    Open(String),
    /// Run with `cmd /d /c`, without a window.
    Run(String),
}

impl Action {
    pub fn command(name: impl Into<String>) -> Self {
        Self::Command(Invocation::new(name))
    }

    /// Reads an action as written in mochi.toml: a command name (with an optional argument), a URI with a scheme
    /// (`https:`, `ms-settings:`, `mailto:` …), or else a command line.
    pub fn parse(text: &str) -> Self {
        let text = text.trim();
        let invocation = Invocation::parse(text);
        if is_command(&invocation.name) {
            return Self::Command(invocation);
        }
        if has_uri_scheme(text) {
            return Self::Open(text.to_string());
        }
        Self::Run(text.to_string())
    }
}

/// A scheme is letters, digits, `+`, `-` or `.` before the first `:`; one letter is a drive (`C:`), not a scheme.
fn has_uri_scheme(text: &str) -> bool {
    let Some((scheme, rest)) = text.split_once(':') else { return false };
    scheme.len() > 1
        && !rest.is_empty()
        && !text.contains(' ')
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_invocations() {
        assert_eq!(Invocation::parse("power.lock"), Invocation::new("power.lock"));
        assert_eq!(Invocation::parse(" media.seek  0.5 "), Invocation::with_arg("media.seek", "0.5"));
        assert_eq!(Invocation::with_arg("window.close", "42").to_string(), "window.close 42");
    }

    #[test]
    fn knows_bit_commands() {
        assert!(is_command("bit.vpn.refresh"));
        assert!(is_command("bit.my.clock.open"));
        assert!(is_command("bit.clock.next_month"));
        assert!(!is_command("bit..open"));
        assert!(!is_command("bit.clock."));
        assert!(!is_command("bit.clock.Open"));
        assert!(!is_command("power.dance"));
    }

    #[test]
    fn reads_actions_the_way_mochi_toml_writes_them() {
        assert_eq!(Action::parse("bit.clock.open"), Action::command("bit.clock.open"));
        assert_eq!(Action::parse("https://github.com"), Action::Open("https://github.com".into()));
        assert_eq!(Action::parse("ms-settings:dateandtime"), Action::Open("ms-settings:dateandtime".into()));
        assert_eq!(Action::parse("C:\\tools\\vpn.exe toggle"), Action::Run("C:\\tools\\vpn.exe toggle".into()));
        assert_eq!(Action::parse("pwsh -File vpn.ps1"), Action::Run("pwsh -File vpn.ps1".into()));
        assert_eq!(Action::parse("echo a:b"), Action::Run("echo a:b".into()));
    }
}
