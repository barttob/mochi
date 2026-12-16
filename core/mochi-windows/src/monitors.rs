//! Screens: their bounds, work areas and scales.

use mochi_core::geometry::Rect;
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use windows::core::BOOL;

use crate::window::from_rect;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Monitor {
    /// Device name such as `\\.\DISPLAY1`; stable while the screen stays connected.
    pub name: String,
    pub rect: Rect,
    /// `rect` minus taskbars and other app bars.
    pub work: Rect,
    /// 96 is 100%.
    pub dpi: u32,
    pub primary: bool,
}

impl Monitor {
    pub fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }
}

/// Every screen, the main one first.
pub fn all() -> Vec<Monitor> {
    let mut found: Vec<Monitor> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(collect), LPARAM((&raw mut found) as isize)) };
    found.sort_by_key(|m| !m.primary);
    found
}

unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, found: LPARAM) -> BOOL {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if !unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>()) }.as_bool() {
        return BOOL(1);
    }
    let (mut dpi_x, mut dpi_y) = (96, 96);
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    let len = info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len());
    let m = Monitor {
        name: String::from_utf16_lossy(&info.szDevice[..len]),
        rect: from_rect(info.monitorInfo.rcMonitor),
        work: from_rect(info.monitorInfo.rcWork),
        dpi: dpi_x,
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
    };
    // SAFETY: `all` passes a pointer to its Vec, which outlives EnumDisplayMonitors.
    unsafe { (*(found.0 as *mut Vec<Monitor>)).push(m) };
    BOOL(1)
}

#[cfg(test)]
mod tests {
    #[test]
    fn lists_the_main_screen_first() {
        let monitors = super::all();
        // CI machines may run without a screen; when there are screens, exactly one is the main one, listed first.
        if let Some(first) = monitors.first() {
            assert!(first.primary);
            assert_eq!(monitors.iter().filter(|m| m.primary).count(), 1);
            assert!(first.dpi >= 96 && first.rect.width > 0);
        }
    }
}
