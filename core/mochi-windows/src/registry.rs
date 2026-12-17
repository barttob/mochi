//! The current user's registry (HKEY_CURRENT_USER): what the installer, the uninstaller and "start at sign-in" write.
//!
//! Keys are paths under HKEY_CURRENT_USER, e.g. `Software\Microsoft\Windows\CurrentVersion\Run`; missing keys are
//! created when writing.

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, REG_SZ, REG_VALUE_TYPE, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW,
    RegGetValueW, RegSetKeyValueW,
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
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut buffer = vec![0u16; 256];
    loop {
        let mut size = size_of_val(buffer.as_slice()) as u32;
        let data = buffer.as_mut_ptr().cast();
        let result =
            unsafe { RegGetValueW(HKEY_CURRENT_USER, &key, &name, RRF_RT_REG_SZ, None, Some(data), Some(&mut size)) };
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
            let unique = format!("{}-{}", std::process::id(), crate::process::uptime_ms());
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
}
