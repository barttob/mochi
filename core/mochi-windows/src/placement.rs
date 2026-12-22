//! Where other programs' windows are and putting them elsewhere, and noticing when the user drags one.

use std::cell::RefCell;

use mochi_core::geometry::Rect;
use mochi_core::snap::Shown;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSORINFO, EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZESTART, GetCursorInfo, GetWindowPlacement, GetWindowRect,
    IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, LoadCursorW, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE,
    SW_SHOWMAXIMIZED, SW_SHOWMINIMIZED, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos,
    ShowWindowAsync, WINDOWPLACEMENT, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};

use crate::monitors;
use crate::toplevel::WindowId;
use crate::window::from_rect;

/// The window as seen, without the invisible borders Windows puts around it for resizing; None when it is gone.
pub fn frame(id: WindowId) -> Option<Rect> {
    let mut seen = RECT::default();
    let size = size_of::<RECT>() as u32;
    let read = unsafe { DwmGetWindowAttribute(id.hwnd(), DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut seen).cast(), size) };
    if read.is_ok() { Some(from_rect(seen)) } else { outer(id) }
}

fn outer(id: WindowId) -> Option<Rect> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(id.hwnd(), &mut rect) }.ok()?;
    Some(from_rect(rect))
}

/// Puts the window's seen edges at `frame`, pixels, without waiting for its program. Windows refuses for programs
/// running as administrator. A window that changes screens may take on another size as its scale changes, so ask
/// again a moment later.
pub fn place(id: WindowId, frame: Rect) -> crate::Result<()> {
    let (seen, whole) = (self::frame(id).unwrap_or(frame), outer(id).unwrap_or(frame));
    let (left, top) = (seen.x - whole.x, seen.y - whole.y);
    let (right, bottom) = (whole.right() - seen.right(), whole.bottom() - seen.bottom());
    let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    let (w, h) = (frame.width + left + right, frame.height + top + bottom);
    unsafe { SetWindowPos(id.hwnd(), None, frame.x - left, frame.y - top, w, h, flags) }
}

/// Whether the window is maximised or minimised, and where it is when it is neither; None when it is gone.
pub fn placement(id: WindowId) -> Option<(Shown, Rect)> {
    let mut place = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    unsafe { GetWindowPlacement(id.hwnd(), &mut place) }.ok()?;
    let shown = match place.showCmd {
        c if c == SW_SHOWMAXIMIZED.0 as u32 => Shown::Maximised,
        c if c == SW_SHOWMINIMIZED.0 as u32 => Shown::Minimised,
        _ => return Some((Shown::Normal, frame(id)?)),
    };
    // Counted from the main screen's work area, not from its corner.
    let normal = from_rect(place.rcNormalPosition);
    let (dx, dy) = monitors::all().first().map_or((0, 0), |m| (m.work.x - m.rect.x, m.work.y - m.rect.y));
    Some((shown, Rect::new(normal.x + dx, normal.y + dy, normal.width, normal.height)))
}

/// Maximises, minimises or restores the window without waiting for its program.
pub fn show(id: WindowId, shown: Shown) {
    let command = match shown {
        Shown::Normal => SW_RESTORE,
        Shown::Maximised => SW_MAXIMIZE,
        Shown::Minimised => SW_MINIMIZE,
    };
    let _ = unsafe { ShowWindowAsync(id.hwnd(), command) };
}

/// Whether the pointer has one of the arrows for changing a window's size: the drag under way moves an edge, not the
/// window.
pub fn resizing() -> bool {
    let mut info = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
    if unsafe { GetCursorInfo(&mut info) }.is_err() {
        return false;
    }
    [IDC_SIZEWE, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZENESW]
        .into_iter()
        .any(|arrow| unsafe { LoadCursorW(None, arrow) }.is_ok_and(|arrow| arrow == info.hCursor))
}

/// The pointer's place, pixels.
pub fn pointer() -> Option<(i32, i32)> {
    let mut info = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
    unsafe { GetCursorInfo(&mut info) }.ok()?;
    Some((info.ptScreenPos.x, info.ptScreenPos.y))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveNews {
    /// The user took hold of a window, to move it or to change its size.
    Start(WindowId),
    End(WindowId),
}

type Callback = Box<dyn FnMut(MoveNews)>;

thread_local! {
    static ON_MOVE: RefCell<Option<Callback>> = const { RefCell::new(None) };
}

/// Calls back on this thread when the user starts and stops moving another program's window. Needs this thread's
/// message loop; one per thread.
pub struct MoveWatch(HWINEVENTHOOK);

impl MoveWatch {
    pub fn start(callback: impl FnMut(MoveNews) + 'static) -> Self {
        ON_MOVE.set(Some(Box::new(callback)));
        let (first, last) = (EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND);
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        Self(unsafe { SetWinEventHook(first, last, None, Some(on_move), 0, 0, flags) })
    }
}

impl Drop for MoveWatch {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWinEvent(self.0) };
        ON_MOVE.set(None);
    }
}

unsafe extern "system" fn on_move(_: HWINEVENTHOOK, event: u32, hwnd: HWND, _: i32, _: i32, _: u32, _: u32) {
    let Some(mut callback) = ON_MOVE.take() else { return };
    let id = WindowId::from_hwnd(hwnd);
    callback(if event == EVENT_SYSTEM_MOVESIZESTART { MoveNews::Start(id) } else { MoveNews::End(id) });
    ON_MOVE.with_borrow_mut(|slot| {
        slot.get_or_insert(callback);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::{Window, WindowKind, WindowSpec};

    #[test]
    fn places_the_seen_edges_and_reads_them_back() {
        let spec = WindowSpec { title: "Mochi place", kind: WindowKind::Normal, rect: Rect::new(50, 60, 500, 400) };
        let window = Window::create(&spec, |_, _| {}).unwrap();
        window.show();
        let wanted = Rect::new(120, 90, 640, 420);
        place(window.id(), wanted).unwrap();
        // This thread owns the window, so the change is made at once.
        assert_eq!(frame(window.id()), Some(wanted));
        assert_eq!(placement(window.id()), Some((Shown::Normal, wanted)));
        window.destroy();
        assert_eq!(placement(window.id()), None);
        assert!(place(window.id(), wanted).is_err());
    }
}
