//! Start menu shortcuts (.lnk files) for the installer.

use std::path::{Path, PathBuf};

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistFile};
use windows::Win32::UI::Shell::{FOLDERID_Programs, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink};
use windows::core::{HSTRING, Interface};

use crate::com::Com;

/// The current user's Start menu Programs folder (`FOLDERID_Programs`).
pub fn programs_folder() -> crate::Result<PathBuf> {
    let path = unsafe { SHGetKnownFolderPath(&FOLDERID_Programs, KF_FLAG_DEFAULT, None) }?;
    // SAFETY: on success the shell returns a valid null-terminated string, which this process then owns.
    let folder = unsafe { path.to_hstring() };
    unsafe { CoTaskMemFree(Some(path.0.cast_const().cast())) };
    Ok(PathBuf::from(folder.to_os_string()))
}

/// Writes a shortcut at `link` (a `.lnk` path) that starts `target` with `arguments`, using `target`'s icon.
pub fn create(link: &Path, target: &Path, arguments: &str, description: &str) -> crate::Result<()> {
    let _com = Com::init_single_threaded();
    let shell_link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }?;
    let target_text = HSTRING::from(target.as_os_str());
    unsafe { shell_link.SetPath(&target_text) }?;
    unsafe { shell_link.SetArguments(&HSTRING::from(arguments)) }?;
    unsafe { shell_link.SetDescription(&HSTRING::from(description)) }?;
    unsafe { shell_link.SetIconLocation(&target_text, 0) }?;
    if let Some(folder) = target.parent() {
        unsafe { shell_link.SetWorkingDirectory(&HSTRING::from(folder.as_os_str())) }?;
    }
    let file: IPersistFile = shell_link.cast()?;
    unsafe { file.Save(&HSTRING::from(link.as_os_str()), true) }
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Com::STGM_READ;

    use super::*;

    /// The target path stored in the shortcut at `link`.
    fn read_target(link: &Path) -> crate::Result<PathBuf> {
        let _com = Com::init_single_threaded();
        let shell_link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }?;
        let file: IPersistFile = shell_link.cast()?;
        unsafe { file.Load(&HSTRING::from(link.as_os_str()), STGM_READ) }?;
        let mut path = [0u16; 1024];
        unsafe { shell_link.GetPath(&mut path, std::ptr::null_mut(), 0) }?;
        let end = path.iter().position(|&unit| unit == 0).unwrap_or(path.len());
        Ok(PathBuf::from(String::from_utf16_lossy(&path[..end])))
    }

    #[test]
    fn finds_the_programs_folder() {
        let folder = programs_folder().unwrap();
        assert!(folder.is_absolute() && folder.ends_with(r"Start Menu\Programs"), "{}", folder.display());
    }

    #[test]
    fn writes_a_shortcut_that_reads_back() {
        let folder = std::env::temp_dir().join(format!("mochi-shortcut-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let target = std::env::current_exe().unwrap();
        let link = folder.join("Mochi Shell.lnk");
        create(&link, &target, "--role tune", "Mochi Shell's settings").unwrap();
        assert!(link.is_file());
        let read = read_target(&link).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(
            read.as_os_str().eq_ignore_ascii_case(target.as_os_str()),
            "{} != {}",
            read.display(),
            target.display()
        );
    }
}
