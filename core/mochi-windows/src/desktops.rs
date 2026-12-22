//! Virtual desktops: which there are, showing, adding and closing them, and moving windows between them.
//!
//! Windows documents only which desktop a window is on. The list is read from the values Explorer keeps in the
//! registry; showing, adding and closing are the keyboard shortcuts Windows has for them, pressed by Mochi; and
//! moving another program's window needs an interface that is not documented (`move_window`).

use core::ffi::c_void;

use mochi_core::desktops::Desktops;
use windows::Win32::Foundation::{E_FAIL, HWND};
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance, IServiceProvider};
use windows::core::{GUID, IUnknown, Interface};

use crate::com::Com;
use crate::keyboard;
use crate::registry::{self, KeyWatch};
use crate::tasks::{self, VirtualDesktops};
use crate::toplevel::WindowId;

const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops";

/// The virtual desktops right now.
pub fn read() -> Desktops {
    let ids = tasks::registry_binary(KEY, "VirtualDesktopIDs");
    let current = tasks::registry_binary(KEY, "CurrentVirtualDesktop");
    let name = |id: &str| registry::get_string(&format!(r"{KEY}\Desktops\{{{id}}}"), "Name");
    Desktops::read(ids.as_deref(), current.as_deref(), name)
}

/// Calls back on a thread of its own whenever a desktop may have been added, removed, renamed or shown.
pub fn watch(on_change: impl Fn() + Send + 'static) -> crate::Result<KeyWatch> {
    KeyWatch::start(KEY, on_change)
}

/// Shows the desktop `steps` to the right (left below zero), by pressing Win+Ctrl+arrow that often. Nothing happens
/// while a program running as administrator is in front: Windows keeps Mochi's keys from it.
pub fn step(steps: isize) {
    const VK_LEFT: u16 = 0x25;
    const VK_RIGHT: u16 = 0x27;
    if steps != 0 {
        keyboard::win_ctrl(if steps < 0 { VK_LEFT } else { VK_RIGHT }, steps.unsigned_abs());
    }
}

/// Adds a desktop and shows it (Win+Ctrl+D).
pub fn add() {
    keyboard::win_ctrl(u16::from(b'D'), 1);
}

/// Closes the desktop shown (Win+Ctrl+F4); its windows move to the one beside it.
pub fn close() {
    const VK_F4: u16 = 0x73;
    keyboard::win_ctrl(VK_F4, 1);
}

/// `CLSID_ImmersiveShell`: Explorer's own services.
const IMMERSIVE_SHELL: GUID = GUID::from_u128(0xc2f03a33_21f5_47fa_b4bb_156362a2f239);
const DESKTOP_MANAGER_SERVICE: GUID = GUID::from_u128(0xc5e0cdca_7b6e_41b2_9fc4_d93975cc467b);

// `#[interface]` makes every method public to its module's parent; the methods never called only keep their places
// in the table, with opaque types.
#[allow(non_snake_case, dead_code, clippy::too_many_arguments)]
mod internal {
    use core::ffi::c_void;

    use windows::core::{GUID, HRESULT};
    use windows_core::{IUnknown, IUnknown_Vtbl, interface};

    /// Turns a window into the view the desktop manager moves.
    #[interface("1841c6d7-4f9d-42c0-af41-8747538f10e5")]
    pub(super) unsafe trait IApplicationViewCollection: IUnknown {
        fn GetViews(&self, views: *mut *mut c_void) -> HRESULT;
        fn GetViewsByZOrder(&self, views: *mut *mut c_void) -> HRESULT;
        fn GetViewsByAppUserModelId(&self, id: *const u16, views: *mut *mut c_void) -> HRESULT;
        pub(super) fn GetViewForHwnd(&self, window: *mut c_void, view: *mut *mut c_void) -> HRESULT;
    }

    /// Windows 11 22H2 to 25H2 and the builds after them. Windows gives it a new id when its methods change, so an
    /// unknown one is refused rather than called wrongly.
    #[interface("53f5ca0b-158f-4124-900c-057158060b27")]
    pub(super) unsafe trait IVirtualDesktopManagerInternal: IUnknown {
        fn GetCount(&self, count: *mut i32) -> HRESULT;
        pub(super) fn MoveViewToDesktop(&self, view: *mut c_void, desktop: *mut c_void) -> HRESULT;
        fn CanViewMoveDesktops(&self, view: *mut c_void, can: *mut i32) -> HRESULT;
        fn GetCurrentDesktop(&self, desktop: *mut *mut c_void) -> HRESULT;
        fn GetDesktops(&self, desktops: *mut *mut c_void) -> HRESULT;
        fn GetAdjacentDesktop(&self, from: *mut c_void, way: i32, desktop: *mut *mut c_void) -> HRESULT;
        fn SwitchDesktop(&self, desktop: *mut c_void) -> HRESULT;
        fn SwitchDesktopAndMoveForegroundView(&self, desktop: *mut c_void) -> HRESULT;
        fn CreateDesktop(&self, desktop: *mut *mut c_void) -> HRESULT;
        fn MoveDesktop(&self, desktop: *mut c_void, index: i32) -> HRESULT;
        fn RemoveDesktop(&self, desktop: *mut c_void, fallback: *mut c_void) -> HRESULT;
        pub(super) fn FindDesktop(&self, id: *const GUID, desktop: *mut *mut c_void) -> HRESULT;
    }
}

/// Moves a window of any program to the desktop with this id, through Explorer's undocumented desktop manager, and
/// checks that it went. Run it in a process of its own: should Windows change the interface without giving it a new
/// id, a call could crash.
pub fn move_window(window: WindowId, desktop: &str) -> crate::Result<()> {
    let failed = |what: &str| crate::Error::new(E_FAIL, what);
    let id = GUID::try_from(desktop).map_err(|_| failed("not a desktop's id"))?;
    {
        let _com = Com::init_single_threaded();
        let shell: IServiceProvider = unsafe { CoCreateInstance(&IMMERSIVE_SHELL, None, CLSCTX_LOCAL_SERVER) }?;
        let views: internal::IApplicationViewCollection =
            unsafe { shell.QueryService(&internal::IApplicationViewCollection::IID) }?;
        let manager: internal::IVirtualDesktopManagerInternal =
            unsafe { shell.QueryService(&DESKTOP_MANAGER_SERVICE) }?;
        let HWND(hwnd) = window.hwnd();
        let view = owned(|out| unsafe { views.GetViewForHwnd(hwnd, out) })?;
        let desktop = owned(|out| unsafe { manager.FindDesktop(&id, out) })?;
        unsafe { manager.MoveViewToDesktop(view.as_raw(), desktop.as_raw()) }.ok()?;
    }
    let moved = VirtualDesktops::new().desktop_of(window).is_some_and(|now| now.eq_ignore_ascii_case(desktop));
    if moved { Ok(()) } else { Err(failed("Windows left the window where it was")) }
}

/// The object a call hands out through its last parameter.
fn owned(call: impl FnOnce(*mut *mut c_void) -> windows::core::HRESULT) -> crate::Result<IUnknown> {
    let mut raw: *mut c_void = core::ptr::null_mut();
    call(&mut raw).ok()?;
    if raw.is_null() {
        return Err(crate::Error::new(E_FAIL, "nothing found"));
    }
    // SAFETY: the call succeeded, so `raw` is a COM object this function now owns one reference of.
    Ok(unsafe { IUnknown::from_raw(raw) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_is_always_a_desktop_shown() {
        let desktops = read();
        assert!(desktops.current < desktops.list.len());
        assert!(desktops.list.iter().all(|desktop| !desktop.name.is_empty()));
    }

    #[test]
    fn refuses_what_is_not_a_desktop() {
        assert!(move_window(WindowId::from_raw(0), "nonsense").is_err());
    }
}
