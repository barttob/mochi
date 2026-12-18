//! The current user's registry (HKEY_CURRENT_USER): what the installer, the uninstaller and "start at sign-in" write;
//! and the App Paths programs register, for the launcher.
//!
//! Keys are paths under HKEY_CURRENT_USER, e.g. `Software\Microsoft\Windows\CurrentVersion\Run`; missing keys are
//! created when writing.

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_DWORD, REG_ROUTINE_FLAGS, REG_SZ, REG_VALUE_TYPE, RRF_RT_REG_SZ,
    RRF_SUBKEY_WOW6432KEY, RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::HSTRING;

pub fn set_string(key: &str, name: &str, value: &str) -> crate::Result<()> {
    let data: Vec<u16> = value.encode_utf16().chain([0]).collect();
    set(key, name, REG_SZ, data.as_ptr().cast(), size_of_val(data.as_slice()))
}

pub fn set_dword(key: &str, name: &str, value: u32) -> crate::Result<()> {
    set(key, name, REG_DWORD, (&raw const value).cast(), size_of::<u32>())
}

fn set(key: &str, name: &str, kind: REG_VALUE_TYPE, data: *const core::ffi::c_void, size: usize) -> crate::Result<()> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, &name, kind.0, Some(data), size as u32) }.ok()
}

/// The string value, or None when the key or value is missing or not a string.
pub fn get_string(key: &str, name: &str) -> Option<String> {
    read_string(HKEY_CURRENT_USER, key, name, REG_ROUTINE_FLAGS(0))
}

/// A string value under `root`; `flags` add to the string-only type restriction. Expandable strings come expanded.
fn read_string(root: HKEY, key: &str, name: &str, flags: REG_ROUTINE_FLAGS) -> Option<String> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let flags = flags | RRF_RT_REG_SZ;
    let mut buffer = vec![0u16; 256];
    loop {
        let mut size = size_of_val(buffer.as_slice()) as u32;
        let data = buffer.as_mut_ptr().cast();
        let result = unsafe { RegGetValueW(root, &key, &name, flags, None, Some(data), Some(&mut size)) };
        match result {
            // The size includes the terminating null, which RegGetValueW always writes.
            ERROR_SUCCESS => {
                let len = (size as usize / 2).saturating_sub(1);
                let end = buffer[..len].iter().position(|&unit| unit == 0).unwrap_or(len);
                return Some(String::from_utf16_lossy(&buffer[..end]));
            }
            // The value may have grown between asking its size and reading it, so ask again.
            ERROR_MORE_DATA => buffer.resize((size as usize).div_ceil(2), 0),
            _ => return None,
        }
    }
}

const APP_PATHS: &str = r"Software\Microsoft\Windows\CurrentVersion\App Paths";

/// The full path a program registered for its executable's name under App Paths (what Run uses for `chrome.exe`):
/// the current user's entry, else the machine's (64-bit, then 32-bit). None when nobody registered it.
pub fn app_path(exe: &str) -> Option<String> {
    let lookups = [
        (HKEY_CURRENT_USER, REG_ROUTINE_FLAGS(0)),
        (HKEY_LOCAL_MACHINE, REG_ROUTINE_FLAGS(0)),
        (HKEY_LOCAL_MACHINE, RRF_SUBKEY_WOW6432KEY),
    ];
    lookups.into_iter().find_map(|(root, flags)| app_path_in(root, APP_PATHS, exe, flags))
}

/// The default value of `<base>\<exe>` under `root`, unquoted; None when empty.
fn app_path_in(root: HKEY, base: &str, exe: &str, flags: REG_ROUTINE_FLAGS) -> Option<String> {
    // A name with a separator would reach another key.
    if exe.is_empty() || exe.contains(['\\', '/']) {
        return None;
    }
    let value = read_string(root, &format!(r"{base}\{exe}"), "", flags)?;
    Some(unquoted(&value).to_string()).filter(|path| !path.is_empty())
}

/// A path without the surrounding blanks and double quotes some installers write around it.
fn unquoted(text: &str) -> &str {
    let text = text.trim();
    text.strip_prefix('"').and_then(|inner| inner.strip_suffix('"')).unwrap_or(text).trim()
}

/// Removes one value; a missing key or value is not an error.
pub fn delete_value(key: &str, name: &str) -> crate::Result<()> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    missing_is_fine(unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name) })
}

/// Removes a key with everything under it; a missing key is not an error.
pub fn delete_tree(key: &str) -> crate::Result<()> {
    // An empty path would empty HKEY_CURRENT_USER itself.
    if key.trim_matches('\\').is_empty() {
        return Err(windows::Win32::Foundation::E_INVALIDARG.into());
    }
    let key = HSTRING::from(key);
    missing_is_fine(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &key) })
}

fn missing_is_fine(result: WIN32_ERROR) -> crate::Result<()> {
    if result == ERROR_FILE_NOT_FOUND { Ok(()) } else { result.ok() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test-only key under `Software\MochiShellTest`, removed with the parent when dropped.
    struct TestKey(String);

    impl TestKey {
        fn new() -> Self {
            // Tests run in parallel; the counter keeps two keys made in the same millisecond apart.
            static MADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let made = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let unique = format!("{}-{}-{made}", std::process::id(), crate::process::uptime_ms());
            Self(format!(r"Software\MochiShellTest\{unique}"))
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            let _ = delete_tree(&self.0);
            // Removes the parent too, unless another test run still uses it.
            let parent = HSTRING::from(r"Software\MochiShellTest");
            let _ = unsafe { windows::Win32::System::Registry::RegDeleteKeyW(HKEY_CURRENT_USER, &parent) };
        }
    }

    #[test]
    fn writes_reads_and_removes_values() {
        let key = TestKey::new();
        let nested = format!(r"{}\Nested", key.0);
        assert_eq!(get_string(&nested, "Name"), None);
        set_string(&nested, "Name", "Mochi Shell — ✓").unwrap();
        assert_eq!(get_string(&nested, "Name").as_deref(), Some("Mochi Shell — ✓"));
        let long = "x".repeat(1000);
        set_string(&nested, "Long", &long).unwrap();
        assert_eq!(get_string(&nested, "Long"), Some(long));
        set_string(&nested, "Empty", "").unwrap();
        assert_eq!(get_string(&nested, "Empty").as_deref(), Some(""));
        set_dword(&nested, "Number", 7).unwrap();
        assert_eq!(get_string(&nested, "Number"), None, "a number is not a string");

        delete_value(&nested, "Name").unwrap();
        assert_eq!(get_string(&nested, "Name"), None);
        delete_value(&nested, "Name").unwrap();
        delete_value(&format!(r"{}\Missing", key.0), "Name").unwrap();

        delete_tree(&key.0).unwrap();
        assert_eq!(get_string(&nested, "Long"), None);
        delete_tree(&key.0).unwrap();
        assert!(delete_tree("").is_err());
    }

    #[test]
    fn strips_quotes_from_paths() {
        assert_eq!(unquoted(r#""C:\Program Files\App\app.exe""#), r"C:\Program Files\App\app.exe");
        assert_eq!(unquoted(r#"  "C:\App\app.exe"  "#), r"C:\App\app.exe");
        assert_eq!(unquoted(r"C:\App\app.exe"), r"C:\App\app.exe");
        assert_eq!(unquoted(r#""C:\App\app.exe"#), r#""C:\App\app.exe"#, "an unbalanced quote stays");
        assert_eq!(unquoted(r#""""#), "");
    }

    #[test]
    fn reads_app_paths() {
        let key = TestKey::new();
        let none = REG_ROUTINE_FLAGS(0);
        set_string(&format!(r"{}\mochi-test.exe", key.0), "", r#""C:\Mochi Test\mochi-test.exe""#).unwrap();
        set_string(&format!(r"{}\blank.exe", key.0), "", "  ").unwrap();
        let found = app_path_in(HKEY_CURRENT_USER, &key.0, "Mochi-Test.exe", none);
        assert_eq!(found.as_deref(), Some(r"C:\Mochi Test\mochi-test.exe"));
        assert_eq!(app_path_in(HKEY_CURRENT_USER, &key.0, "blank.exe", none), None);
        assert_eq!(app_path_in(HKEY_CURRENT_USER, &key.0, "missing.exe", none), None);
        assert_eq!(app_path_in(HKEY_CURRENT_USER, &key.0, "", none), None);
        assert_eq!(app_path_in(HKEY_CURRENT_USER, &key.0, r"..\mochi-test.exe", none), None);
        assert_eq!(app_path("mochi-surely-not-registered.exe"), None);
    }
}
