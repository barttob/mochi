//! Which screens a fullscreen app covers. Explorer tells app bars (`ABN_FULLSCREENAPP`), but not reliably: with
//! Mochi's own `Shell_TrayWnd` in front of its taskbar the message may never come, so Mochi looks for itself.

use std::cell::RefCell;

use mochi_core::geometry::Rect;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_SHOW,
    EVENT_SYSTEM_FOREGROUND, GA_ROOTOWNER, GWL_STYLE, GetAncestor, GetForegroundWindow, GetWindowLongW, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed, OBJID_WINDOW, WINEVENT_OUTOFCONTEXT, WS_CAPTION,
};

use crate::monitors;
use crate::toplevel::{WindowId, class, is_shell, pid};
use crate::window::from_rect;

/// Follows the fullscreen apps on every screen and calls back on this thread when the covered screens change. A screen
/// stays covered while another app is used on another screen. Needs this thread's message loop; one per thread.
pub struct FullscreenWatch(HWINEVENTHOOK);

#[derive(Default)]
struct State {
    /// The fullscreen windows nothing else has come in front of, and the screens each covers.
    covering: Vec<(HWND, Vec<Rect>)>,
    /// The window in front and the covering ones.
    followed: Vec<Followed>,
    changed: Option<Box<dyn Fn()>>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// The hooks on a window's thread that say when it moves, shows, hides or goes.
struct Followed {
    hwnd: HWND,
    hooks: [HWINEVENTHOOK; 2],
}

impl Followed {
    fn new(hwnd: HWND) -> Self {
        let mut pid = 0;
        let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        let hook =
            |from, to| unsafe { SetWinEventHook(from, to, None, Some(on_event), pid, thread, WINEVENT_OUTOFCONTEXT) };
        // Destroy, show and hide follow one another.
        const { assert!(EVENT_OBJECT_SHOW == EVENT_OBJECT_DESTROY + 1 && EVENT_OBJECT_HIDE == EVENT_OBJECT_SHOW + 1) };
        let hooks = [
            hook(EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
            hook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
        ];
        Self { hwnd, hooks }
    }
}

impl Drop for Followed {
    fn drop(&mut self) {
        for hook in self.hooks {
            let _ = unsafe { UnhookWinEvent(hook) };
        }
    }
}

impl FullscreenWatch {
    pub fn start(changed: impl Fn() + 'static) -> Self {
        STATE.with_borrow_mut(|state| state.changed = Some(Box::new(changed)));
        let (event, flags) = (EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT);
        let watch = Self(unsafe { SetWinEventHook(event, event, None, Some(on_event), 0, 0, flags) });
        watch.check();
        watch
    }

    /// Looks again, as when the screens themselves changed.
    pub fn check(&self) {
        look();
    }

    /// The screens a fullscreen app covers now.
    pub fn covered(&self) -> Vec<Rect> {
        STATE.with_borrow(|state| state.covering.iter().flat_map(|(_, screens)| screens).copied().collect())
    }
}

impl Drop for FullscreenWatch {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWinEvent(self.0) };
        STATE.take();
    }
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, hwnd: HWND, object: i32, child: i32, _: u32, _: u32) {
    // The hooks on a thread also hear its carets, controls and other windows.
    let matters = event == EVENT_SYSTEM_FOREGROUND
        || object == OBJID_WINDOW.0
            && child == CHILDID_SELF as i32
            && STATE.with_borrow(|state| state.followed.iter().any(|f| f.hwnd == hwnd));
    if matters {
        look();
    }
}

fn look() {
    STATE.with_borrow_mut(|state| {
        let before = std::mem::take(&mut state.covering);
        let mut covering: Vec<(HWND, Vec<Rect>)> =
            before.iter().map(|(hwnd, _)| (*hwnd, screens_under(*hwnd))).filter(|(_, s)| !s.is_empty()).collect();

        // Mochi's own windows, such as Pop, come over a fullscreen app without ending it.
        let front = unsafe { GetForegroundWindow() };
        let front = (!front.is_invalid() && pid(front) != unsafe { GetCurrentProcessId() }).then_some(front);
        if let Some(front) = front.filter(|front| unsafe { IsWindowVisible(*front) }.as_bool()) {
            let screens = screens_under(front);
            if !screens.is_empty() {
                covering.retain(|(_, others)| !others.iter().any(|s| screens.contains(s)));
                covering.push((front, screens));
            } else {
                // A dialog of the fullscreen app does not end it either.
                let owner = unsafe { GetAncestor(front, GA_ROOTOWNER) };
                if !covering.iter().any(|(hwnd, _)| *hwnd == owner)
                    && let Some(screen) = monitors::of_window(WindowId::from_hwnd(front))
                {
                    covering.retain(|(_, screens)| !screens.contains(&screen.rect));
                }
            }
        }

        let wanted = |hwnd: HWND| front == Some(hwnd) || covering.iter().any(|(h, _)| *h == hwnd);
        state.followed.retain(|f| wanted(f.hwnd));
        for hwnd in front.into_iter().chain(covering.iter().map(|(hwnd, _)| *hwnd)) {
            if !state.followed.iter().any(|f| f.hwnd == hwnd) {
                state.followed.push(Followed::new(hwnd));
            }
        }
        state.covering = covering;
        if state.covering != before
            && let Some(changed) = &state.changed
        {
            changed();
        }
    });
}

/// The screens `hwnd` covers as a fullscreen app; none for the desktop, Start and other parts of Windows.
fn screens_under(hwnd: HWND) -> Vec<Rect> {
    let mut rect = RECT::default();
    if !unsafe { IsWindowVisible(hwnd) }.as_bool()
        || unsafe { IsIconic(hwnd) }.as_bool()
        || unsafe { GetWindowRect(hwnd, &mut rect) }.is_err()
    {
        return Vec::new();
    }
    let rect = from_rect(rect);
    let caption = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32 & WS_CAPTION.0 == WS_CAPTION.0;
    let maximised = caption && unsafe { IsZoomed(hwnd) }.as_bool();
    // The size first: nearly every window ends here.
    let Some(screen) = monitors::of_window(WindowId::from_hwnd(hwnd)) else { return Vec::new() };
    if !covers(rect, screen.rect, maximised) || is_shell(hwnd, &class(hwnd)) {
        return Vec::new();
    }
    monitors::all().into_iter().map(|m| m.rect).filter(|screen| rect.contains(screen)).collect()
}

/// Whether a window is over all of `screen` as a fullscreen app. A maximised window with a title bar reaches past the
/// screen's edges with its frame where no Bar keeps space, but is not one.
fn covers(window: Rect, screen: Rect, maximised: bool) -> bool {
    window.contains(&screen) && !(maximised && window != screen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_maximised_window_is_not_a_fullscreen_one() {
        let screen = Rect::new(0, 0, 3440, 1440);
        assert!(covers(screen, screen, false));
        assert!(covers(screen, screen, true), "some apps stay maximised in fullscreen");
        assert!(covers(Rect::new(-1440, -634, 4880, 2560), screen, false), "a game across two screens");
        assert!(!covers(screen.grown(8), screen, true), "maximised, with its frame past the edges");
        assert!(!covers(Rect::new(-8, 28, 3456, 1420), screen, true), "maximised under a Bar");
        assert!(!covers(Rect::new(0, 0, 3440, 1439), screen, false));
    }
}
