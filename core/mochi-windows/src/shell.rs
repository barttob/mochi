//! Opening links, files and settings pages with the Windows shell, showing files in Explorer and running programs as
//! administrator.

use std::path::Path;

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SHOpenFolderAndSelectItems, SHParseDisplayName, ShellExecuteExW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL};
use windows::core::{HSTRING, PCWSTR, w};

use crate::com::Com;

/// Opens `target` (a URL, `ms-settings:` page, file or folder) the way Explorer would, from any thread.
///
/// The shell hands protocols such as `ms-settings:` to extensions that need a single-threaded apartment; from a
/// thread in the multithreaded one (service threads using WinRT) the call fails without opening anything. So it
/// runs on a short-lived thread of its own.
pub fn open(target: &str) -> crate::Result<()> {
    let target = HSTRING::from(target);
    on_shell_thread(move || {
        let result = unsafe { ShellExecuteW(None, w!("open"), &target, None, None, SW_SHOWNORMAL) };
        // ShellExecuteW returns a value above 32 on success; below that it is an error code.
        if result.0 as isize > 32 { Ok(()) } else { Err(crate::Error::from_thread()) }
    })
}

/// Opens File Explorer on the folder holding `path`, with the file or folder selected.
pub fn reveal(path: &str) -> crate::Result<()> {
    let path = HSTRING::from(path);
    on_shell_thread(move || {
        let mut pidl = std::ptr::null_mut();
        unsafe { SHParseDisplayName(&path, None, &mut pidl, 0, None) }?;
        // An item's own ID list opens its parent folder with the item selected.
        let shown = unsafe { SHOpenFolderAndSelectItems(pidl, None, 0) };
        unsafe { CoTaskMemFree(Some(pidl.cast_const().cast())) };
        shown
    })
}

/// Starts `target` (a shortcut, an executable or `shell:AppsFolder\<id>`) as administrator, after the Windows
/// consent prompt; the user cancelling it is an error with `ERROR_CANCELLED`. Blocks until the user answers, so call
/// it away from the interface thread.
pub fn run_as_admin(target: &str) -> crate::Result<()> {
    let file = HSTRING::from(target);
    // Programs start in their own folder, as their shortcuts usually say.
    let folder = Path::new(target)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
        .then(|| Path::new(target).parent().map(|folder| HSTRING::from(folder.as_os_str())))
        .flatten();
    on_shell_thread(move || {
        // Hands on Mochi's right to bring a window to the front, when it has it, to whatever process starts.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC,
            lpVerb: w!("runas"),
            lpFile: PCWSTR(file.as_ptr()),
            lpDirectory: folder.as_ref().map_or(PCWSTR::null(), |folder| PCWSTR(folder.as_ptr())),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        unsafe { ShellExecuteExW(&mut info) }
    })
}

/// Runs `call` on a short-lived thread in a single-threaded apartment, which shell extensions expect, and waits.
fn on_shell_thread(call: impl FnOnce() -> crate::Result<()> + Send + 'static) -> crate::Result<()> {
    std::thread::Builder::new()
        .name("mochi-open".into())
        .spawn(move || {
            let _com = Com::init_single_threaded();
            call()
        })
        .map_err(|_| crate::Error::from_thread())?
        .join()
        .unwrap_or_else(|_| Err(crate::Error::from_thread()))
}
