//! What Mochi and Mochi Tiles, the tiling window manager beside it, agree on: how Tiles marks the windows it hides
//! with their workspace, and how Mochi has it show one again (docs/decisions/0042-tiles-workspaces.md).
//!
//! The mark is a window property, so whoever lists windows reads it without asking Tiles anything. It counts only
//! while the window is out of sight: one left behind on a window that shows means nothing.

use std::time::Duration;

use mochi_core::command::Invocation;
use mochi_core::poke::{self, Request};
use mochi_core::tiles::Tiles;
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::System::DataExchange::{GlobalAddAtomW, GlobalDeleteAtom, GlobalGetAtomNameW};
use windows::Win32::UI::WindowsAndMessaging::{GetPropW, RemovePropW, SW_SHOWNA, SetPropW, ShowWindowAsync};
use windows::core::{HSTRING, PCWSTR, w};

use crate::pipe;
use crate::toplevel::{self, WindowId};

/// The property's value is a global atom with the workspace's name.
const PROPERTY: PCWSTR = w!("MochiTiles.Workspace");
/// The longest name an atom holds.
const LONGEST: usize = 255;
/// How long Tiles may take to answer. Only a thread made for it waits.
const PATIENCE: Duration = Duration::from_millis(500);

/// Marks a window as hidden with workspace `name` (1 to 255 characters). For Mochi Tiles: before it hides the window,
/// or Mochi's taskbar drops it for a moment. Windows refuses for programs running as administrator.
pub fn mark(id: WindowId, name: &str) -> crate::Result<()> {
    let atom = unsafe { GlobalAddAtomW(&HSTRING::from(name)) };
    if atom == 0 {
        return Err(crate::Error::from_thread());
    }
    let old = atom_of(id.hwnd());
    let set = unsafe { SetPropW(id.hwnd(), PROPERTY, Some(HANDLE(usize::from(atom) as _))) };
    // Atoms are counted: let go of the one not in use now.
    let unused = if set.is_ok() { old } else { Some(atom) };
    if let Some(unused) = unused {
        unsafe { GlobalDeleteAtom(unused) };
    }
    set
}

/// Takes the mark off. For Mochi Tiles: after it shows the window, when it lets go of it, and before it quits.
pub fn unmark(id: WindowId) {
    let atom = atom_of(id.hwnd());
    if unsafe { RemovePropW(id.hwnd(), PROPERTY) }.is_ok()
        && let Some(atom) = atom
    {
        unsafe { GlobalDeleteAtom(atom) };
    }
}

/// The workspace a window is marked with. Never waits on the window's program.
pub(crate) fn marked(hwnd: HWND) -> Option<String> {
    let atom = atom_of(hwnd)?;
    let mut name = [0u16; LONGEST + 1];
    let length = unsafe { GlobalGetAtomNameW(atom, &mut name) } as usize;
    (length > 0).then(|| String::from_utf16_lossy(&name[..length]).replace(char::is_control, " "))
}

fn atom_of(hwnd: HWND) -> Option<u16> {
    let value = unsafe { GetPropW(hwnd, PROPERTY) };
    u16::try_from(value.0 as usize).ok().filter(|atom| *atom != 0)
}

/// Brings a window to the front, wherever it is: Mochi Tiles shows the workspace of one it hides, any other comes as
/// with `toplevel::force_to_front`. Returns whether it came or was asked for.
pub fn switch_to(id: WindowId) -> bool {
    show(id) || toplevel::force_to_front(id)
}

/// Has Mochi Tiles show the workspace of a window it hides and bring the window to the front, without waiting for it;
/// false when Tiles hides no such window. Should Tiles not do it, Mochi shows the window itself.
pub fn show(id: WindowId) -> bool {
    if crate::tasks::workspace(id).is_none() {
        return false;
    }
    // While Mochi may choose the window in front, it lets Tiles do so.
    toplevel::hand_on_front();
    let ask = move || {
        if let Err(problem) = ask(&pipe_name(), id) {
            eprintln!("mochi: Mochi Tiles does not show a window it hides: {problem}");
            // In front but out of sight, it would take keys nobody sees arrive. A cloaked window is visible already.
            let _ = unsafe { ShowWindowAsync(id.hwnd(), SW_SHOWNA) };
            toplevel::force_to_front(id);
        }
    };
    std::thread::Builder::new().name("mochi-tiles".into()).spawn(ask).is_ok()
}

/// Has Mochi Tiles do one of its own commands, such as `workspace.show 2`, without waiting for it. What goes wrong is
/// logged.
pub fn run(command: &str) {
    let request = Request::Run(Invocation::parse(command));
    // While Mochi may choose the window in front, it lets Tiles do so.
    toplevel::hand_on_front();
    let run = move || {
        if let Err(problem) = send(&pipe_name(), &request) {
            eprintln!("mochi: Mochi Tiles, {request}: {problem}");
        }
    };
    let _ = std::thread::Builder::new().name("mochi-tiles".into()).spawn(run);
}

/// What Mochi Tiles has on its workspaces; None when it does not run. Waits for it, half a second at most.
pub fn state() -> Result<Option<Tiles>, String> {
    match pipe::send_to(&pipe_name(), "state", PATIENCE) {
        Ok(answer) => poke::read_reply(&answer).map(|answer| Some(Tiles::read(&answer))),
        Err(problem) if problem == pipe::NOT_RUNNING => Ok(None),
        Err(problem) => Err(problem),
    }
}

/// Mochi Tiles' pipe in this Windows session, which answers as Mochi's own does (`mochi_core::poke`).
pub fn pipe_name() -> String {
    pipe::name().replace("MochiShell", "MochiTiles")
}

fn ask(pipe: &str, id: WindowId) -> Result<(), String> {
    let request = Request::Run(Invocation::with_arg("window.focus", id.raw().to_string()));
    send(pipe, &request)
}

fn send(pipe: &str, request: &Request) -> Result<(), String> {
    // The pipe's own words are about Mochi.
    let reply = pipe::send_to(pipe, &request.to_string(), PATIENCE).map_err(|_| "it does not answer")?;
    poke::read_reply(&reply).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipe::PipeServer;
    use crate::window::{Window, WindowKind, WindowSpec};
    use mochi_core::geometry::Rect;
    use std::sync::mpsc;

    #[test]
    fn marks_change_and_go() {
        let spec = WindowSpec { title: "Mochi mark", kind: WindowKind::Hidden, rect: Rect::default() };
        let window = Window::create(&spec, |_, _| {}).unwrap();
        let (id, hwnd) = (window.id(), window.hwnd());
        assert_eq!(marked(hwnd), None);
        for name in ["1", "żółć 🍡", &"w".repeat(LONGEST)] {
            mark(id, name).unwrap();
            assert_eq!(marked(hwnd).as_deref(), Some(name));
        }
        assert!(mark(id, &"w".repeat(LONGEST + 1)).is_err() && mark(id, "").is_err());
        assert_eq!(marked(hwnd).map(|name| name.len()), Some(LONGEST), "a refused name leaves the one before");
        unmark(id);
        unmark(id);
        assert_eq!(marked(hwnd), None);
        window.destroy();
        assert!(mark(id, "1").is_err(), "the window is gone");
    }

    #[test]
    fn asks_tiles_and_hears_why_not() {
        let pipe = format!(r"\\.\pipe\MochiTilesTest-{}", std::process::id());
        assert!(ask(&pipe, WindowId::from_raw(7)).is_err(), "Tiles does not run");
        let (tx, asked) = mpsc::channel();
        let answer = move |line: String| {
            let reply = if line.ends_with(" 7") { "ok" } else { "error: there is no such window" };
            let _ = tx.send(line);
            reply.to_string()
        };
        let _server = PipeServer::start_at(&pipe, answer).unwrap();
        assert_eq!(ask(&pipe, WindowId::from_raw(7)), Ok(()));
        assert_eq!(asked.recv().unwrap(), "run window.focus 7");
        assert_eq!(ask(&pipe, WindowId::from_raw(8)), Err("there is no such window".into()));
    }
}
