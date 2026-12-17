//! Icons Mochi keeps for itself: copies of icons other programs own, which stay valid after their owner changes or
//! destroys the original, and are destroyed by whoever holds them.

use mochi_core::events::IconRef;
use windows::Win32::UI::Shell::{GIL_FORSHELL, GIL_NOTFILENAME, IExtractIconW, SHDefExtractIconW};
use windows::Win32::UI::WindowsAndMessaging::{CopyIcon, DestroyIcon, HICON};
use windows::core::PCWSTR;

/// A copy of icon `handle` (any process's), with a fresh serial; None when the handle names no icon.
pub fn copy(handle: isize) -> Option<IconRef> {
    if handle == 0 {
        return None;
    }
    let copy = unsafe { CopyIcon(HICON(handle as *mut _)) }.ok()?;
    Some(IconRef::fresh(copy.0 as isize))
}

/// The icon `extract` (a shell item's or a shortcut's own extractor) gives, `size` pixels square. Unlike the icons
/// Explorer shows, it carries no shortcut arrow.
pub(crate) fn extract(extract: &IExtractIconW, size: i32) -> Option<IconRef> {
    let mut file = [0u16; 1024];
    let (mut index, mut flags) = (0i32, 0u32);
    unsafe { extract.GetIconLocation(GIL_FORSHELL, &mut file, &mut index, &mut flags) }.ok()?;
    let sizes = (size as u32) | ((size as u32) << 16);
    let mut icon = HICON::default();
    // S_FALSE asks the caller to extract the icon itself, which an empty handle shows.
    let _ = unsafe { extract.Extract(PCWSTR(file.as_ptr()), index as u32, Some(&mut icon), None, sizes) };
    if icon.0.is_null() && flags & GIL_NOTFILENAME == 0 {
        let _ = unsafe { SHDefExtractIconW(PCWSTR(file.as_ptr()), index, 0, Some(&mut icon), None, sizes) };
    }
    (!icon.0.is_null()).then(|| IconRef::fresh(icon.0 as isize))
}

/// Destroys an icon Mochi made or copied. Never pass an icon another program owns (`IconRef::borrowed`).
pub fn destroy(icon: IconRef) {
    if icon.serial != 0 {
        let _ = unsafe { DestroyIcon(HICON(icon.handle as *mut _)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{IDI_APPLICATION, LoadIconW};

    #[test]
    fn copies_are_new_handles_with_new_serials() {
        let shared = unsafe { LoadIconW(None, IDI_APPLICATION).unwrap() };
        let a = copy(shared.0 as isize).expect("a copy");
        let b = copy(shared.0 as isize).expect("another copy");
        assert_ne!(a.handle, shared.0 as isize);
        assert_ne!(a, b);
        assert!(a.serial != 0 && b.serial != 0);
        destroy(a);
        destroy(b);
        assert_eq!(copy(0), None);
    }
}
