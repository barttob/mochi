//! Keyboard layouts: which there are, which the window in front uses, and switching it to another.
//!
//! Each thread with windows has a layout of its own, and Windows reports a change only to the window being typed in, so
//! the one in front has to be asked (`current`). Switching asks that window too, as Windows' own switcher does.

use mochi_core::layouts::{Layout, codes};
use windows::Win32::Foundation::{E_ACCESSDENIED, E_INVALIDARG, ERROR_SUCCESS, HWND, LPARAM, WPARAM};
use windows::Win32::Globalization::{
    GetLocaleInfoEx, LCIDToLocaleName, LOCALE_SISO639LANGNAME2, LOCALE_SISO3166CTRYNAME, LOCALE_SLOCALIZEDDISPLAYNAME,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegEnumKeyExW, RegLoadMUIStringW, RegOpenKeyExW,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::Ime::ImmGetDefaultIMEWnd;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList, HKL};
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetGUIThreadInfo, GetWindowThreadProcessId, PostMessageW, WM_INPUTLANGCHANGEREQUEST,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

use crate::{registry, toplevel};

const KEY: &str = r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts";

/// The low half of a layout's handle, which is all there is to it: 64-bit Windows only extends its sign.
fn id_of(layout: HKL) -> u32 {
    layout.0 as usize as u32
}

/// The layouts the user has, by id, in Windows' order.
pub fn list() -> Vec<u32> {
    let count = unsafe { GetKeyboardLayoutList(None) }.max(0) as usize;
    let mut layouts = vec![HKL::default(); count];
    let count = unsafe { GetKeyboardLayoutList(Some(&mut layouts)) }.max(0) as usize;
    layouts.truncate(count);
    layouts.into_iter().map(id_of).collect()
}

/// The window being typed in, of any process.
fn focused() -> Option<HWND> {
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    // Thread 0 is the one in front.
    unsafe { GetGUIThreadInfo(0, &mut info) }.ok()?;
    [info.hwndFocus, info.hwndActive].into_iter().find(|window| !window.is_invalid())
}

fn thread_and_process(window: HWND) -> (u32, u32) {
    let mut process = 0;
    let thread = unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    (thread, process)
}

/// The layout of the window being typed in, by id; None while there is none.
pub fn current() -> Option<u32> {
    let window = focused()?;
    // A console's window names the program in it as its owner, whose layout never changes; the window for input
    // methods belongs to the thread that really reads the keys.
    let input = unsafe { ImmGetDefaultIMEWnd(window) };
    let threads = [input, window].into_iter().filter(|w| !w.is_invalid()).map(|w| thread_and_process(w).0);
    let layout = unsafe { GetKeyboardLayout(threads.into_iter().find(|&thread| thread != 0)?) };
    (!layout.is_invalid()).then(|| id_of(layout))
}

/// The language being typed in, such as `pl-PL`.
pub(crate) fn current_language() -> Option<HSTRING> {
    locale(current()? as u16)
}

/// Switches the window being typed in to the layout `id`. While that is one of Mochi's, the app behind it switches
/// too, as the keys go back to it next.
pub fn switch(id: u32) -> crate::Result<()> {
    if !list().contains(&id) {
        return Err(crate::Error::new(E_INVALIDARG, "no such keyboard layout"));
    }
    let own = unsafe { GetCurrentProcessId() };
    let front = focused();
    let behind = match front {
        Some(window) if thread_and_process(window).1 != own => None,
        _ => toplevel::app_windows().into_iter().find(|w| w.pid != own).map(|w| w.id.hwnd()),
    };
    // Windows keeps this handle in the form it gave it: the sign extended.
    let layout = LPARAM(id as i32 as isize);
    let ask = |window: HWND| unsafe { PostMessageW(Some(window), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), layout) };
    let asked: Vec<_> = front.into_iter().chain(behind).map(ask).collect();
    if asked.iter().any(|asked| asked.is_ok()) {
        return Ok(());
    }
    Err(crate::Error::new(E_ACCESSDENIED, "Windows lets only programs run as administrator switch the window in front"))
}

/// The names of these layouts.
pub fn describe(ids: &[u32]) -> Vec<Layout> {
    let locales: Vec<Option<HSTRING>> = ids.iter().map(|id| locale(*id as u16)).collect();
    let read = |locale: &Option<HSTRING>, what| locale.as_ref().and_then(|locale| info(locale, what));
    let of: Vec<(String, String)> = locales
        .iter()
        .map(|locale| {
            let language = read(locale, LOCALE_SISO639LANGNAME2).unwrap_or_else(|| "?".into());
            (language.to_uppercase(), read(locale, LOCALE_SISO3166CTRYNAME).unwrap_or_default())
        })
        .collect();
    let named = |((&id, locale), code): ((&u32, &Option<HSTRING>), String)| {
        let keyboard = keyboard_name(id).unwrap_or_default();
        let language = read(locale, LOCALE_SLOCALIZEDDISPLAYNAME).unwrap_or_else(|| keyboard.clone());
        Layout { id, code, language, keyboard }
    };
    ids.iter().zip(&locales).zip(codes(&of)).map(named).collect()
}

/// `pl-PL` for a language id.
fn locale(language: u16) -> Option<HSTRING> {
    let mut buffer = [0u16; 85];
    let len = unsafe { LCIDToLocaleName(language.into(), Some(&mut buffer), 0) };
    // The length counts the terminating null.
    (len > 1).then(|| HSTRING::from_wide(&buffer[..len as usize - 1]))
}

fn info(locale: &HSTRING, what: u32) -> Option<String> {
    let mut buffer = [0u16; 128];
    let len = unsafe { GetLocaleInfoEx(locale, what, Some(&mut buffer)) };
    (len > 1).then(|| String::from_utf16_lossy(&buffer[..len as usize - 1]))
}

/// What Windows' settings call the keyboard of a layout.
fn keyboard_name(id: u32) -> Option<String> {
    let high = id >> 16;
    let name = match high >> 12 {
        // Not the layout's own number but a `Layout Id`, for those that share a language.
        0xF => {
            let wanted = format!("{:04x}", high & 0xFFF);
            let is_it = |key: &String| {
                registry::machine_string(&format!(r"{KEY}\{key}"), "Layout Id")
                    .is_some_and(|id| id.eq_ignore_ascii_case(&wanted))
            };
            subkeys(KEY).into_iter().find(is_it)?
        }
        // An older input method.
        0xE => format!("{id:08x}"),
        _ => format!("{high:08x}"),
    };
    let key = format!(r"{KEY}\{name}");
    display_name(&key).or_else(|| registry::machine_string(&key, "Layout Text"))
}

/// Opens a key of the machine to read; closes it afterwards.
fn with_key<T>(path: &str, read: impl FnOnce(HKEY) -> T) -> Option<T> {
    let mut key = HKEY::default();
    let opened = unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(path), None, KEY_READ, &mut key) };
    if opened != ERROR_SUCCESS {
        return None;
    }
    let out = read(key);
    let _ = unsafe { RegCloseKey(key) };
    Some(out)
}

fn subkeys(path: &str) -> Vec<String> {
    let read = |key| {
        let next = |index| {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            let buffer = Some(PWSTR(name.as_mut_ptr()));
            let read = unsafe { RegEnumKeyExW(key, index, buffer, &mut len, None, None, None, None) };
            (read == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&name[..len as usize]))
        };
        (0..).map_while(next).collect()
    };
    with_key(path, read).unwrap_or_default()
}

/// The name in the user's language, which the registry keeps as a reference to a DLL's text.
fn display_name(path: &str) -> Option<String> {
    let mut buffer = [0u16; 256];
    let read = with_key(path, |key| {
        let size = size_of_val(&buffer) as u32;
        let name = w!("Layout Display Name");
        unsafe { RegLoadMUIStringW(key, name, Some(PWSTR(buffer.as_mut_ptr())), size, None, 0, PCWSTR::null()) }
    })?;
    let len = buffer.iter().position(|&unit| unit == 0)?;
    (read == ERROR_SUCCESS && len > 0).then(|| String::from_utf16_lossy(&buffer[..len]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_layouts_of_this_pc() {
        let ids = list();
        assert!(!ids.is_empty());
        for layout in describe(&ids) {
            assert!(layout.code.chars().count() >= 3 && !layout.language.is_empty(), "{layout:?}");
        }
        assert_eq!(switch(0).unwrap_err().code(), E_INVALIDARG);
    }

    #[test]
    fn names_layouts_by_their_kind_of_handle() {
        let layouts = describe(&[0x0415_0415, 0xF002_0409]);
        assert_eq!((layouts[0].code.as_str(), layouts[1].code.as_str()), ("POL", "ENG"));
        assert!(layouts.iter().all(|layout| !layout.keyboard.is_empty()), "{layouts:?}");
        assert_ne!(layouts[1].keyboard, describe(&[0x0409_0409])[0].keyboard, "Dvorak is not the plain US one");
    }
}
