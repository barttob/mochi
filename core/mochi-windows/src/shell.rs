//! Opening links, files and settings pages with the Windows shell.

use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, w};

use crate::com::Com;

/// Opens `target` (a URL, `ms-settings:` page, file or folder) the way Explorer would, from any thread.
///
/// The shell hands protocols such as `ms-settings:` to extensions that need a single-threaded apartment; from a
/// thread in the multithreaded one (service threads using WinRT) the call fails without opening anything. So it
/// runs on a short-lived thread of its own.
pub fn open(target: &str) -> crate::Result<()> {
    let target = HSTRING::from(target);
    std::thread::Builder::new()
        .name("mochi-open".into())
        .spawn(move || {
            let _com = Com::init_single_threaded();
            let result = unsafe { ShellExecuteW(None, w!("open"), &target, None, None, SW_SHOWNORMAL) };
            // ShellExecuteW returns a value above 32 on success; below that it is an error code.
            if result.0 as isize > 32 { Ok(()) } else { Err(crate::Error::from_thread()) }
        })
        .map_err(|_| crate::Error::from_thread())?
        .join()
        .unwrap_or_else(|_| Err(crate::Error::from_thread()))
}
