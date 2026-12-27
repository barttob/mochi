//! Registering Bars as app bars: reserving screen space for them.

use mochi_core::config::Edge;
use mochi_core::geometry::Rect;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_ACTIVATE, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS,
    ABM_WINDOWPOSCHANGED, APPBARDATA, SHAppBarMessage,
};

use crate::window::{APPBAR_MESSAGE, Window, from_rect, to_rect};

/// The `WindowEvent::AppBar` notification that the screen's free space changed (`ABN_POSCHANGED`).
pub const POSITION_CHANGED: u32 = 1;

/// A window registered as an app bar. Every Bar registers, reserving space or not, to hear when the space changes.
pub struct AppBar {
    hwnd: HWND,
}

impl AppBar {
    pub fn register(window: &Window) -> crate::Result<Self> {
        let mut data = data(window.hwnd());
        data.uCallbackMessage = APPBAR_MESSAGE;
        if unsafe { SHAppBarMessage(ABM_NEW, &mut data) } == 0 {
            return Err(crate::Error::new(windows::core::HRESULT(0x8000_4005u32 as i32), "already an app bar"));
        }
        Ok(Self { hwnd: window.hwnd() })
    }

    /// Reserves a strip `thickness` pixels deep along `edge` of `monitor`, after the taskbar and other app bars have
    /// had theirs. Returns the strip Windows granted, where the Bar should sit.
    pub fn reserve(&self, edge: Edge, monitor: Rect, thickness: i32) -> Rect {
        let mut data = data(self.hwnd);
        data.uEdge = match edge {
            Edge::Top => ABE_TOP,
            Edge::Bottom => ABE_BOTTOM,
            Edge::Left => ABE_LEFT,
            Edge::Right => ABE_RIGHT,
        };
        data.rc = to_rect(monitor);
        let fit = |rc: &mut RECT| match edge {
            Edge::Top => rc.bottom = rc.top + thickness,
            Edge::Bottom => rc.top = rc.bottom - thickness,
            Edge::Left => rc.right = rc.left + thickness,
            Edge::Right => rc.left = rc.right - thickness,
        };
        fit(&mut data.rc);
        unsafe { SHAppBarMessage(ABM_QUERYPOS, &mut data) };
        fit(&mut data.rc);
        unsafe { SHAppBarMessage(ABM_SETPOS, &mut data) };
        from_rect(data.rc)
    }

    /// Hands any reserved space back while staying registered for notifications.
    pub fn release_space(&self, edge: Edge, monitor: Rect) {
        let _ = self.reserve(edge, monitor, 0);
    }

    /// Tell Windows the Bar was activated or moved, as app bars must.
    pub fn activated(&self) {
        let mut data = data(self.hwnd);
        unsafe { SHAppBarMessage(ABM_ACTIVATE, &mut data) };
    }

    pub fn moved(&self) {
        let mut data = data(self.hwnd);
        unsafe { SHAppBarMessage(ABM_WINDOWPOSCHANGED, &mut data) };
    }
}

impl Drop for AppBar {
    fn drop(&mut self) {
        let mut data = data(self.hwnd);
        unsafe { SHAppBarMessage(ABM_REMOVE, &mut data) };
    }
}

fn data(hwnd: HWND) -> APPBARDATA {
    APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: hwnd, lParam: LPARAM(0), ..Default::default() }
}
