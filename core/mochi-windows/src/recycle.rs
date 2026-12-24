//! Moving a file to the Recycle Bin.

use windows::Win32::Foundation::E_ABORT;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::UI::Shell::{
    FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_WANTNUKEWARNING, FOFX_RECYCLEONDELETE, FileOperation, IFileOperation,
    IShellItem, SHCreateItemFromParsingName,
};
use windows::core::HSTRING;

use crate::com::Com;

/// Moves the file at `path` to the Recycle Bin. On a drive without one, Windows asks before it deletes the file for
/// good, so call this away from the interface thread.
pub fn recycle(path: &str) -> crate::Result<()> {
    let _com = Com::init_single_threaded();
    let operation: IFileOperation = unsafe { CoCreateInstance(&FileOperation, None, CLSCTX_ALL) }?;
    let flags = FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOFX_RECYCLEONDELETE;
    unsafe { operation.SetOperationFlags(flags) }?;
    let item: IShellItem = unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }?;
    unsafe { operation.DeleteItem(&item, None) }?;
    unsafe { operation.PerformOperations() }?;
    if unsafe { operation.GetAnyOperationsAborted() }?.as_bool() {
        return Err(crate::Error::new(E_ABORT, "the file was kept"));
    }
    Ok(())
}
