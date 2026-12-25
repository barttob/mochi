//! Opening links, files and settings pages with the Windows shell, showing files in Explorer and running programs as
//! administrator.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::ERROR_CANCELLED;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOLDERID_Documents, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FileOpenDialog, IFileOpenDialog, SEE_MASK_NOASYNC,
    SHELLEXECUTEINFOW, SHOpenFolderAndSelectItems, SHParseDisplayName, SIGDN_FILESYSPATH, ShellExecuteExW,
    ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};

use crate::com::Com;
use crate::toplevel::hand_on_front;

/// Opens `target` (a URL, `ms-settings:` page, file or folder) the way Explorer would, from any thread.
///
/// The shell hands protocols such as `ms-settings:` to extensions that need a single-threaded apartment; from a
/// thread in the multithreaded one (service threads using WinRT) the call fails without opening anything. So it
/// runs on a short-lived thread of its own.
pub fn open(target: &str) -> crate::Result<()> {
    let target = HSTRING::from(target);
    on_shell_thread(move || {
        hand_on_front();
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
        hand_on_front();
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
        hand_on_front();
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

/// The user's Documents folder, wherever Windows keeps it.
pub fn documents() -> Option<PathBuf> {
    crate::apps::known_folder(&FOLDERID_Documents)
}

/// Asks for a file with Windows' own window, offering those that match `pattern` (`*.toml`), described as `kind`.
/// None when the user cancels. Blocks until then, so call it away from the interface thread.
pub fn pick_file(title: &str, kind: &str, pattern: &str) -> crate::Result<Option<PathBuf>> {
    let (title, kind, pattern) = (HSTRING::from(title), HSTRING::from(kind), HSTRING::from(pattern));
    on_shell_thread(move || {
        let dialog: IFileOpenDialog = unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }?;
        let filter = [COMDLG_FILTERSPEC { pszName: PCWSTR(kind.as_ptr()), pszSpec: PCWSTR(pattern.as_ptr()) }];
        unsafe { dialog.SetTitle(&title) }?;
        unsafe { dialog.SetFileTypes(&filter) }?;
        let options = unsafe { dialog.GetOptions() }?;
        unsafe { dialog.SetOptions(options | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST) }?;
        hand_on_front();
        match unsafe { dialog.Show(None) } {
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            shown => shown?,
        }
        let path = unsafe { dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH) }?;
        let text = unsafe { path.to_string() };
        unsafe { CoTaskMemFree(Some(path.0.cast_const().cast())) };
        Ok(text.ok().map(PathBuf::from))
    })
}

/// Runs `call` on a short-lived thread in a single-threaded apartment, which shell extensions expect, and waits.
fn on_shell_thread<T: Send + 'static>(call: impl FnOnce() -> crate::Result<T> + Send + 'static) -> crate::Result<T> {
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
