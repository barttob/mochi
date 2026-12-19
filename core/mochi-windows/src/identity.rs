//! Package identity: whether this process has it, and registering, finding and removing an identity package (a
//! package with external location) for this user.

use std::path::{Path, PathBuf};

use windows::ApplicationModel::Package;
use windows::Foundation::Uri;
use windows::Management::Deployment::{AddPackageOptions, DeploymentResult, PackageManager};
use windows::Win32::Foundation::APPMODEL_ERROR_NO_PACKAGE;
use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
use windows::core::{HRESULT, HSTRING};

use crate::com::Com;

/// A package registered for this user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registered {
    /// Name, version, architecture and publisher ID in one, e.g. `MochiShell.Identity_1.0.0.0_neutral__8wekyb3d8bbwe`.
    pub full_name: String,
    pub publisher: String,
    pub version: [u16; 4],
    /// The folder whose programs get the package's identity, when Windows says.
    pub external: Option<PathBuf>,
}

/// Whether this process runs with package identity, which Windows gives `mochi.exe` when its identity package is
/// registered for the folder it runs from. Identity is fixed when the process starts.
pub fn has_identity() -> bool {
    let mut length = 0u32;
    // SAFETY: a null buffer with a zero length only asks for the length.
    let result = unsafe { GetCurrentPackageFullName(&mut length, None) };
    result != APPMODEL_ERROR_NO_PACKAGE
}

/// Registers the signed package file `package` for this user, lending its identity to the programs in `external`.
/// Blocks until Windows is done.
pub fn register(package: &Path, external: &Path) -> Result<(), String> {
    let _com = Com::init();
    let start = || -> crate::Result<_> {
        let options = AddPackageOptions::new()?;
        options.SetExternalLocationUri(&Uri::CreateUri(&HSTRING::from(file_uri(external)))?)?;
        PackageManager::new()?.AddPackageByUriAsync(&Uri::CreateUri(&HSTRING::from(file_uri(package)))?, &options)
    };
    let operation = start().map_err(|e| described("Windows cannot start registering the package", e.code(), ""))?;
    finish(operation.join(), || operation.GetResults(), "Windows did not register the package")
}

/// Every package called `name` registered for this user, whatever its publisher.
pub fn find(name: &str) -> Result<Vec<Registered>, String> {
    let _com = Com::init();
    let search = || -> crate::Result<Vec<Registered>> {
        let mut found = Vec::new();
        for package in PackageManager::new()?.FindPackagesByUserSecurityId(&HSTRING::new())? {
            let id = package.Id()?;
            if id.Name()? == name {
                let version = id.Version()?;
                found.push(Registered {
                    full_name: id.FullName()?.to_string(),
                    publisher: id.Publisher()?.to_string(),
                    version: [version.Major, version.Minor, version.Build, version.Revision],
                    external: external_path(&package),
                });
            }
        }
        Ok(found)
    };
    search().map_err(|e| described("Windows cannot list the registered packages", e.code(), &e.message()))
}

/// Removes the package `full_name` for this user. Blocks until Windows is done.
pub fn remove(full_name: &str) -> Result<(), String> {
    let _com = Com::init();
    let operation = PackageManager::new()
        .and_then(|manager| manager.RemovePackageAsync(&HSTRING::from(full_name)))
        .map_err(|e| described("Windows cannot start removing the package", e.code(), ""))?;
    finish(operation.join(), || operation.GetResults(), "Windows did not remove the package")
}

/// The folder a package with external location lends its identity to; None for other packages, or when this
/// Windows cannot say (`EffectiveExternalPath` came with Windows 11).
fn external_path(package: &Package) -> Option<PathBuf> {
    let path = package.EffectiveExternalPath().ok()?.to_string();
    (!path.is_empty()).then(|| PathBuf::from(path))
}

/// Waits for a deployment and turns a failure into text with its code and Windows' own explanation.
fn finish(
    joined: crate::Result<DeploymentResult>,
    results: impl FnOnce() -> crate::Result<DeploymentResult>,
    what: &str,
) -> Result<(), String> {
    // A failed deployment still has a result, with the reason in its ErrorText.
    let result = joined.as_ref().ok().cloned().or_else(|| results().ok());
    let text = result.as_ref().and_then(|r| r.ErrorText().ok()).map(|t| t.to_string()).unwrap_or_default();
    let code = result.as_ref().and_then(|r| r.ExtendedErrorCode().ok()).filter(|code| code.is_err());
    match (joined, code) {
        (Ok(_), None) => Ok(()),
        (Ok(_), Some(code)) => Err(described(what, code, &text)),
        (Err(e), code) => {
            let text = if text.is_empty() { e.message() } else { text };
            Err(described(what, code.unwrap_or(e.code()), &text))
        }
    }
}

/// `what (0x…): text`, the text on one line.
fn described(what: &str, code: HRESULT, text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let code = code.0 as u32;
    if text.is_empty() { format!("{what} (0x{code:08X})") } else { format!("{what} (0x{code:08X}): {text}") }
}

/// A `file:` URI for a full path, with every byte outside the plain ASCII path characters percent-encoded.
fn file_uri(path: &Path) -> String {
    let text = path.to_string_lossy();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    let mut uri = String::from("file:///");
    for byte in text.bytes() {
        match byte {
            b'\\' => uri.push('/'),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' | b':' => uri.push(byte as char),
            _ => uri.push_str(&format!("%{byte:02X}")),
        }
    }
    uri
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_uris() {
        assert_eq!(file_uri(Path::new(r"C:\Users\a\mochi.msix")), "file:///C:/Users/a/mochi.msix");
        assert_eq!(file_uri(Path::new(r"\\?\D:\My Apps\Mochi#1\ż%")), "file:///D:/My%20Apps/Mochi%231/%C5%BC%25");
    }

    #[test]
    fn describes_failures() {
        assert_eq!(
            described("Windows did not register the package", HRESULT(0x800B0109_u32 as i32), "  error\r\n  root  "),
            "Windows did not register the package (0x800B0109): error root"
        );
        assert_eq!(described("x", HRESULT(1), ""), "x (0x00000001)");
    }
}
