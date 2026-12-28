//! Notification area icons: what `Shell_NotifyIcon` sends to the taskbar, and passing clicks back to their apps.
//!
//! `Shell_NotifyIcon` sends the taskbar a `WM_COPYDATA` (`dwData` 1) holding a `SHELLTRAYDATA`: a signature, the
//! `NIM_*` message and a `NOTIFYICONDATAW` whose window and icon handles are 32-bit in every process, so 32- and
//! 64-bit apps send the same bytes. Balloons (`NIF_INFO`) are not read here.
//!
//! Clicks are posted to the icon's window as the Windows tray posts them. Windows' message filter (UIPI) keeps
//! posted messages from reaching apps running as administrator unless they allow their callback message, so their
//! icons may not answer clicks.

use std::sync::Mutex;

use mochi_core::events::{IconRef, TrayClick};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::Threading::{PROCESS_NAME_WIN32, QueryFullProcessImageNameW};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, GetPhysicalCursorPos, GetWindowThreadProcessId, IsWindow, PostMessageW,
};
use windows::core::{HSTRING, PWSTR, w};

use crate::icons;

/// `SHELLTRAYDATA::dwSignature`.
const SIGNATURE: u32 = 0x3475_3423;
/// Where the `NOTIFYICONDATAW` starts in a `SHELLTRAYDATA`.
const DATA: usize = 8;
const OWNER: usize = DATA + 4;
const ID: usize = DATA + 8;
const FLAGS: usize = DATA + 12;
const CALLBACK: usize = DATA + 16;
const ICON: usize = DATA + 20;
const TIP: usize = DATA + 24;
const TIP_CHARS: usize = 128;
const STATE: usize = DATA + 280;
const STATE_MASK: usize = DATA + 284;
const VERSION: usize = DATA + 800;
const GUID: usize = DATA + 936;

const NIF_MESSAGE: u32 = 0x01;
const NIF_ICON: u32 = 0x02;
const NIF_TIP: u32 = 0x04;
const NIF_STATE: u32 = 0x08;
const NIF_GUID: u32 = 0x20;
const NIF_SHOWTIP: u32 = 0x80;
const NIS_HIDDEN: u32 = 0x01;
const NIS_SHAREDICON: u32 = 0x02;

const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONDOWN: u32 = 0x0204;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_MBUTTONDOWN: u32 = 0x0207;
const WM_MBUTTONUP: u32 = 0x0208;
const WM_CONTEXTMENU: u32 = 0x007B;
const NIN_SELECT: u32 = 0x0400;
const NIN_KEYSELECT: u32 = 0x0401;
const NIN_POPUPOPEN: u32 = 0x0406;
const NIN_POPUPCLOSE: u32 = 0x0407;

/// `NOTIFYICON_VERSION`: `NIN_SELECT`, `NIN_KEYSELECT` and `WM_CONTEXTMENU` instead of plain mouse messages.
const VERSION_3: u32 = 3;
/// `NOTIFYICON_VERSION_4`: the anchor point and icon id travel with each message, and hover pop-ups are the app's.
const VERSION_4: u32 = 4;

/// The `NIM_*` message an app sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconAction {
    Add,
    Modify,
    Delete,
    SetFocus,
    SetVersion,
}

/// One `Shell_NotifyIcon` message, read from what an app sent. Fields are None when the app did not set them.
#[derive(Debug)]
pub struct IconMessage {
    pub action: IconAction,
    /// The window that receives the icon's callbacks.
    pub owner: isize,
    /// The app's id for the icon, unique per owner window.
    pub id: u32,
    /// `NIF_GUID`: the icon's GUID as `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`; it then names the icon instead of
    /// the owner and id.
    pub guid: Option<String>,
    /// `NIF_MESSAGE`: the message clicks are posted with.
    pub callback: Option<u32>,
    /// `NIF_TIP`: the tooltip.
    pub tip: Option<String>,
    /// `NIF_STATE` with `NIS_HIDDEN` in its mask.
    pub hidden: Option<bool>,
    /// `NIF_STATE` with `NIS_SHAREDICON` in its mask.
    pub shared: Option<bool>,
    /// `NIM_SETVERSION`: the callback convention the app wants (0, 3 or 4).
    pub version: Option<u32>,
    /// `NIF_SHOWTIP`: a version 4 app wants the standard tooltip rather than its own pop-up.
    pub show_tip: bool,
    /// The app's own icon handle with `NIF_ICON` (0 when it removed the icon), to tell a re-sent icon from a new one.
    pub icon_source: Option<isize>,
    /// `NIF_ICON`: a copy Mochi owns (None when the icon was removed). Destroyed with the message unless taken.
    icon: Option<Option<IconRef>>,
}

impl IconMessage {
    /// A message that sets nothing, for building one by hand.
    pub fn new(action: IconAction, owner: isize, id: u32) -> Self {
        Self {
            action,
            owner,
            id,
            guid: None,
            callback: None,
            tip: None,
            hidden: None,
            shared: None,
            version: None,
            show_tip: false,
            icon_source: None,
            icon: None,
        }
    }

    /// The icon given with `NIF_ICON`, which the caller now owns (destroy it with `icons::destroy`): None without
    /// `NIF_ICON`, Some(None) when the app removed its icon.
    pub fn take_icon(&mut self) -> Option<Option<IconRef>> {
        self.icon.take()
    }

    /// The same message with a copy of the icon of its own, for one receiver.
    pub(crate) fn owned_copy(&self) -> Self {
        Self {
            guid: self.guid.clone(),
            tip: self.tip.clone(),
            icon: self.icon.map(|icon| icon.and_then(|icon| icons::copy(icon.handle))),
            ..*self
        }
    }
}

impl Drop for IconMessage {
    fn drop(&mut self) {
        if let Some(Some(icon)) = self.icon.take() {
            icons::destroy(icon);
        }
    }
}

/// Reads a `SHELLTRAYDATA` (`WM_COPYDATA` with `dwData` 1). Its icon is still the app's (`IconRef::borrowed`), so
/// use `owned_copy` before keeping it. None when the bytes are not a notify icon message.
pub(crate) fn parse(data: &[u8]) -> Option<IconMessage> {
    let at = |offset: usize| data.get(offset..offset + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if at(0)? != SIGNATURE {
        return None;
    }
    let action = match at(4)? {
        0 => IconAction::Add,
        1 => IconAction::Modify,
        2 => IconAction::Delete,
        3 => IconAction::SetFocus,
        4 => IconAction::SetVersion,
        _ => return None,
    };
    // 32-bit handles widen by sign extension.
    let owner = at(OWNER)? as i32 as isize;
    let id = at(ID)?;
    let flags = at(FLAGS)?;
    let has = |flag: u32| flags & flag != 0;
    let callback = if has(NIF_MESSAGE) { at(CALLBACK) } else { None };
    let icon_source = if has(NIF_ICON) { at(ICON).map(|h| h as i32 as isize) } else { None };
    let tip = if has(NIF_TIP) { data.get(TIP..TIP + TIP_CHARS * 2).map(utf16z) } else { None };
    let (hidden, shared) = match (has(NIF_STATE), at(STATE), at(STATE_MASK)) {
        (true, Some(state), Some(mask)) => {
            let bit = |flag: u32| (mask & flag != 0).then_some(state & flag != 0);
            (bit(NIS_HIDDEN), bit(NIS_SHAREDICON))
        }
        _ => (None, None),
    };
    let version = if action == IconAction::SetVersion { at(VERSION) } else { None };
    let guid = if has(NIF_GUID) { data.get(GUID..GUID + 16).map(guid_text) } else { None };
    Some(IconMessage {
        action,
        owner,
        id,
        guid,
        callback,
        tip,
        hidden,
        shared,
        version,
        show_tip: has(NIF_SHOWTIP),
        icon_source,
        icon: icon_source.map(|h| (h != 0).then_some(IconRef::borrowed(h))),
    })
}

/// How much of the record behind a button of Explorer's classic tray is read.
pub(crate) const RECORD: usize = 1108;

/// The message that adds the icon a button of Explorer's classic tray stands for. None when it names no window.
///
/// The record holds what the app gave: its window, id and callback, the version, the icon, the tip and the GUID.
pub(crate) fn from_record(data: &[u8; RECORD]) -> Option<IconMessage> {
    const TIP: usize = 568;
    const GUID: usize = 1092;
    let at = |offset: usize| u32::from_le_bytes([data[offset], data[offset + 1], data[offset + 2], data[offset + 3]]);
    let owner = at(0) as i32 as isize;
    if owner == 0 {
        return None;
    }
    let icon = at(24) as i32 as isize;
    let guid = &data[GUID..GUID + 16];
    Some(IconMessage {
        guid: guid.iter().any(|&b| b != 0).then(|| guid_text(guid)),
        callback: Some(at(12)),
        version: Some(at(20)),
        tip: Some(utf16z(&data[TIP..TIP + TIP_CHARS * 2])),
        // Not in the record. Without it a version 4 icon would have no tooltip until its app changes it.
        show_tip: true,
        icon_source: Some(icon),
        icon: Some((icon != 0).then_some(IconRef::borrowed(icon))),
        ..IconMessage::new(IconAction::Add, owner, at(8))
    })
}

/// UTF-16 little-endian bytes up to the first NUL.
fn utf16z(bytes: &[u8]) -> String {
    let units = bytes.as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)).take_while(|&c| c != 0);
    char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
}

/// A GUID's 16 bytes as Windows writes it: `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`.
fn guid_text(b: &[u8]) -> String {
    let data1 = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let data2 = u16::from_le_bytes([b[4], b[5]]);
    let data3 = u16::from_le_bytes([b[6], b[7]]);
    format!(
        "{{{data1:08X}-{data2:04X}-{data3:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

/// Where an icon's callbacks go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Callback {
    pub owner: isize,
    pub id: u32,
    /// The app's callback message; 0 when it set none, so clicks reach nothing.
    pub message: u32,
    /// The version from `NIM_SETVERSION`; 0 when the app set none.
    pub version: u32,
}

/// The app shows its own pop-up on hover: version 4 without `NIF_SHOWTIP`.
pub fn own_popup(version: u32, show_tip: bool) -> bool {
    version >= VERSION_4 && !show_tip
}

/// The messages the Windows tray posts for a click, in order.
pub fn click_messages(click: TrayClick, version: u32) -> &'static [u32] {
    let modern = version >= VERSION_3;
    match click {
        TrayClick::Left if modern => &[WM_LBUTTONDOWN, WM_LBUTTONUP, NIN_SELECT],
        TrayClick::Left => &[WM_LBUTTONDOWN, WM_LBUTTONUP],
        TrayClick::Right if modern => &[WM_RBUTTONDOWN, WM_RBUTTONUP, WM_CONTEXTMENU],
        TrayClick::Right => &[WM_RBUTTONDOWN, WM_RBUTTONUP],
        TrayClick::Middle => &[WM_MBUTTONDOWN, WM_MBUTTONUP],
        // The second half of a double click: the button's second press arrives as a double click.
        TrayClick::Double => &[WM_LBUTTONDBLCLK, WM_LBUTTONUP],
        TrayClick::Key if modern => &[NIN_KEYSELECT],
        // Before version 3, the tray sent a right click for Enter and Space.
        TrayClick::Key => &[WM_RBUTTONDOWN, WM_RBUTTONUP],
    }
}

/// The messages for the pointer coming over an icon (`on`) or leaving it.
pub fn hover_messages(own_popup: bool, on: bool) -> &'static [u32] {
    match (own_popup, on) {
        (true, true) => &[WM_MOUSEMOVE, NIN_POPUPOPEN],
        (true, false) => &[NIN_POPUPCLOSE],
        (false, true) => &[WM_MOUSEMOVE],
        (false, false) => &[],
    }
}

/// `wParam` and `lParam` of one callback: version 4 gets the anchor point (screen pixels) and the message with the
/// icon's id; older versions get the id and the message.
pub fn encode(target: &Callback, message: u32, anchor: (i32, i32)) -> (usize, isize) {
    if target.version >= VERSION_4 {
        let wparam = (anchor.0 as u16 as u32) | ((anchor.1 as u16 as u32) << 16);
        let lparam = (message as u16 as u32) | ((target.id as u16 as u32) << 16);
        (wparam as usize, lparam as isize)
    } else {
        (target.id as usize, message as isize)
    }
}

/// The icon's window still exists; when it does not, the icon is gone.
pub fn alive(owner: isize) -> bool {
    unsafe { IsWindow(Some(hwnd(owner))) }.as_bool()
}

/// Passes a click on to the icon's app as the Windows tray does, anchored at the pointer. False when the app is
/// gone (its window no longer exists).
pub fn click(target: &Callback, click: TrayClick) -> bool {
    post(target, click_messages(click, target.version))
}

/// Tells the icon's app the pointer came over its icon (`on`) or left it. False when the app is gone.
pub fn hover(target: &Callback, own_popup: bool, on: bool) -> bool {
    post(target, hover_messages(own_popup, on))
}

fn post(target: &Callback, messages: &[u32]) -> bool {
    if !alive(target.owner) {
        return false;
    }
    if target.message == 0 || messages.is_empty() {
        return true;
    }
    let owner = hwnd(target.owner);
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(owner, Some(&mut pid)) };
    // Lets the app's menu or window take the focus Mochi has from the user's click.
    let _ = unsafe { AllowSetForegroundWindow(pid) };
    let mut point = POINT::default();
    let _ = unsafe { GetPhysicalCursorPos(&mut point) };
    // Before the messages: the app may ask where its icon is as soon as it gets one.
    *POINTED.lock().unwrap_or_else(|e| e.into_inner()) = Some((*target, (point.x, point.y)));
    for &message in messages {
        let (wparam, lparam) = encode(target, message, (point.x, point.y));
        // Fails for apps running as administrator that do not allow the message (UIPI); nothing else to do.
        let _ = unsafe { PostMessageW(Some(owner), target.message, WPARAM(wparam), LPARAM(lparam)) };
    }
    true
}

fn hwnd(raw: isize) -> HWND {
    HWND(raw as *mut _)
}

/// The icon last clicked or pointed at in Mochi, and where the pointer was (screen pixels).
static POINTED: Mutex<Option<(Callback, (i32, i32))>> = Mutex::new(None);
/// How far an icon reaches from the pointer on it, in pixels.
const REACH: i32 = 12;

/// Answers `Shell_NotifyIconGetRect` (`WM_COPYDATA` with `dwData` 3) for an icon Explorer does not show: around the
/// pointer when the icon was last clicked or pointed at in Mochi. Some apps open no menu without an answer. None
/// for any other icon.
pub(crate) fn locate(data: &[u8]) -> Option<isize> {
    let at = |offset: usize| data.get(offset..offset + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (part, owner, id) = (at(4)?, at(16)? as i32 as isize, at(20)?);
    let (icon, pointer) = (*POINTED.lock().unwrap_or_else(|e| e.into_inner()))?;
    // Apps may name an icon by its GUID alone.
    if owner != 0 && (owner, id) != (icon.owner, icon.id) {
        return None;
    }
    // 1 asks for the top left corner, 2 for the size.
    let (x, y) = match part {
        1 => (pointer.0 - REACH, pointer.1 - REACH),
        2 => (2 * REACH, 2 * REACH),
        _ => return None,
    };
    let packed = (x as u16 as u32) | ((y as u16 as u32) << 16);
    // 0 would mean "not found".
    Some(packed.max(1) as isize)
}

/// The app behind an icon's window: its executable's full path and a name for people (the file description, else
/// the executable's name without extension). None when the process cannot be looked at.
pub fn owner_app(owner: isize) -> Option<(String, String)> {
    let mut pid = 0;
    if unsafe { GetWindowThreadProcessId(hwnd(owner), Some(&mut pid)) } == 0 || pid == 0 {
        return None;
    }
    let process = crate::process::Process::open(pid).ok()?;
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    unsafe { QueryFullProcessImageNameW(process.handle(), PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len) }
        .ok()?;
    let path = String::from_utf16_lossy(&path[..len as usize]);
    let name = description(&path).unwrap_or_else(|| {
        std::path::Path::new(&path).file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
    });
    Some((path, name))
}

/// The `FileDescription` in an executable's version resource, in its first language.
fn description(path: &str) -> Option<String> {
    let file = HSTRING::from(path);
    let size = unsafe { GetFileVersionInfoSizeW(&file, None) };
    if size == 0 {
        return None;
    }
    // u32s keep the block aligned as VerQueryValueW's pointers into it expect.
    let mut block = vec![0u32; (size as usize).div_ceil(4)];
    unsafe { GetFileVersionInfoW(&file, None, size, block.as_mut_ptr().cast()) }.ok()?;
    let mut value = std::ptr::null_mut();
    let mut len = 0u32;
    let found =
        unsafe { VerQueryValueW(block.as_ptr().cast(), w!("\\VarFileInfo\\Translation"), &mut value, &mut len) };
    if !found.as_bool() || len < 4 || value.is_null() {
        return None;
    }
    // SAFETY: the translation table holds at least one (language, code page) pair of u16s inside `block`.
    let (language, page) =
        unsafe { (value.cast::<u16>().read_unaligned(), value.cast::<u16>().add(1).read_unaligned()) };
    let name = HSTRING::from(format!("\\StringFileInfo\\{language:04x}{page:04x}\\FileDescription"));
    let found = unsafe { VerQueryValueW(block.as_ptr().cast(), &name, &mut value, &mut len) };
    if !found.as_bool() || len == 0 || value.is_null() {
        return None;
    }
    // SAFETY: VerQueryValueW gives `len` characters of text inside `block`, which lives until the end of this call.
    let text = unsafe { std::slice::from_raw_parts(value.cast::<u16>(), len as usize) };
    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    let text = String::from_utf16_lossy(&text[..end]).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::taskband::{Taskband, TaskbandNews};
    use std::sync::mpsc;
    use std::time::Duration;
    use windows::Win32::UI::Shell::{
        self as shell, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NOTIFYICONDATAW, NOTIFYICONDATAW_0,
        Shell_NotifyIconW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, IDI_APPLICATION, LoadIconW, WINDOW_EX_STYLE, WS_OVERLAPPED,
    };

    /// A `SHELLTRAYDATA` as shell32 builds it.
    struct Bytes(Vec<u8>);

    impl Bytes {
        fn new(message: u32) -> Self {
            let mut bytes = Self(vec![0; DATA + 956]);
            bytes.put(0, SIGNATURE);
            bytes.put(4, message);
            bytes.put(DATA, 956);
            bytes
        }

        fn put(&mut self, offset: usize, value: u32) -> &mut Self {
            self.0[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            self
        }

        fn text(&mut self, offset: usize, text: &str) -> &mut Self {
            for (i, unit) in text.encode_utf16().enumerate() {
                self.0[offset + 2 * i..offset + 2 * i + 2].copy_from_slice(&unit.to_le_bytes());
            }
            self
        }
    }

    #[test]
    fn reads_an_add_with_every_field() {
        let mut bytes = Bytes::new(0);
        bytes
            .put(OWNER, 0x0012_3456)
            .put(ID, 7)
            .put(FLAGS, NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_STATE | NIF_GUID | NIF_SHOWTIP)
            .put(CALLBACK, 0x8001)
            .put(ICON, 0xFFFF_8000)
            .text(TIP, "Discord\nOnline")
            .put(STATE, NIS_HIDDEN)
            .put(STATE_MASK, NIS_HIDDEN)
            .put(VERSION, 4);
        let guid = [0x78, 0x56, 0x34, 0x12, 0xBC, 0x9A, 0xF0, 0xDE, 1, 2, 3, 4, 5, 6, 7, 0xAB];
        bytes.0[GUID..GUID + 16].copy_from_slice(&guid);

        let mut message = parse(&bytes.0).expect("a notify icon message");
        assert_eq!(message.action, IconAction::Add);
        assert_eq!(message.owner, 0x0012_3456);
        assert_eq!(message.id, 7);
        assert_eq!(message.callback, Some(0x8001));
        assert_eq!(message.tip.as_deref(), Some("Discord\nOnline"));
        assert_eq!((message.hidden, message.shared), (Some(true), None));
        assert_eq!(message.guid.as_deref(), Some("{12345678-9ABC-DEF0-0102-0304050607AB}"));
        assert!(message.show_tip);
        // The version is only read for NIM_SETVERSION; 32-bit handles are sign-extended.
        assert_eq!(message.version, None);
        assert_eq!(message.icon_source, Some(-0x8000));
        assert_eq!(message.take_icon(), Some(Some(IconRef::borrowed(-0x8000))));
    }

    #[test]
    fn reads_only_what_the_flags_say() {
        let mut bytes = Bytes::new(1);
        bytes.put(OWNER, 42).put(ID, 3).put(FLAGS, NIF_ICON).put(ICON, 0).text(TIP, "ignored").put(CALLBACK, 9);
        let mut message = parse(&bytes.0).unwrap();
        assert_eq!(message.action, IconAction::Modify);
        assert_eq!((message.callback, message.tip.as_deref(), message.guid.as_deref()), (None, None, None));
        assert_eq!(message.take_icon(), Some(None), "NIF_ICON with no icon removes it");

        let mut bytes = Bytes::new(4);
        bytes.put(VERSION, 4);
        assert_eq!(parse(&bytes.0).unwrap().version, Some(4));
        assert_eq!(parse(&Bytes::new(2).0).unwrap().action, IconAction::Delete);
    }

    #[test]
    fn refuses_other_data() {
        assert!(parse(&[]).is_none());
        assert!(parse(&Bytes::new(9).0).is_none());
        let mut wrong = Bytes::new(0);
        wrong.put(0, 0x1234);
        assert!(parse(&wrong.0).is_none());
        // Cut short after the flags: still an icon message, without the fields that are missing.
        let mut short = Bytes::new(0);
        short.put(FLAGS, NIF_TIP | NIF_GUID);
        let message = parse(&short.0[..FLAGS + 4]).unwrap();
        assert_eq!((message.tip.as_deref(), message.guid.as_deref()), (None, None));
    }

    #[test]
    fn version_4_callbacks_carry_the_anchor_and_id() {
        let target = Callback { owner: 1, id: 5, message: 0x8001, version: 4 };
        assert_eq!(
            encode(&target, WM_CONTEXTMENU, (1200, 1050)),
            (1200 | (1050 << 16), (WM_CONTEXTMENU | (5 << 16)) as isize)
        );
        // Points left of or above the main screen are negative.
        assert_eq!(encode(&target, NIN_SELECT, (-10, 20)).0, 0xFFF6 | (20 << 16));
        assert_eq!(click_messages(TrayClick::Left, 4), [WM_LBUTTONDOWN, WM_LBUTTONUP, NIN_SELECT]);
        assert_eq!(click_messages(TrayClick::Right, 4), [WM_RBUTTONDOWN, WM_RBUTTONUP, WM_CONTEXTMENU]);
        assert_eq!(click_messages(TrayClick::Key, 4), [NIN_KEYSELECT]);
        assert_eq!(click_messages(TrayClick::Double, 4), [WM_LBUTTONDBLCLK, WM_LBUTTONUP]);
        assert_eq!(hover_messages(own_popup(4, false), true), [WM_MOUSEMOVE, NIN_POPUPOPEN]);
        assert_eq!(hover_messages(own_popup(4, false), false), [NIN_POPUPCLOSE]);
        assert_eq!(hover_messages(own_popup(4, true), true), [WM_MOUSEMOVE]);
    }

    #[test]
    fn older_callbacks_carry_the_id_and_message() {
        let target = Callback { owner: 1, id: 5, message: 0x8001, version: 0 };
        assert_eq!(encode(&target, WM_RBUTTONUP, (1200, 1050)), (5, WM_RBUTTONUP as isize));
        assert_eq!(click_messages(TrayClick::Left, 0), [WM_LBUTTONDOWN, WM_LBUTTONUP]);
        assert_eq!(click_messages(TrayClick::Right, 0), [WM_RBUTTONDOWN, WM_RBUTTONUP]);
        assert_eq!(click_messages(TrayClick::Key, 0), [WM_RBUTTONDOWN, WM_RBUTTONUP]);
        assert_eq!(click_messages(TrayClick::Left, 3), [WM_LBUTTONDOWN, WM_LBUTTONUP, NIN_SELECT]);
        assert!(!own_popup(3, false));
        assert_eq!(hover_messages(false, false), [] as [u32; 0]);
    }

    #[test]
    fn a_closed_owner_is_gone() {
        assert!(!alive(0));
        assert!(!click(&Callback { owner: 0, id: 1, message: 0x8001, version: 4 }, TrayClick::Left));
    }

    #[test]
    fn names_this_process() {
        let window = unsafe {
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WS_OVERLAPPED, 0, 0, 0, 0, None, None, None, None)
        }
        .unwrap();
        let (path, name) = owner_app(window.0 as isize).expect("this process");
        assert!(path.to_lowercase().ends_with(".exe"), "{path}");
        assert!(!name.is_empty());
        unsafe { DestroyWindow(window).unwrap() };
    }

    #[test]
    fn icons_added_here_reach_the_taskband() {
        crate::taskband::alone::run(added_icons);
    }

    fn added_icons() {
        let (tx, rx) = mpsc::channel();
        let band = Taskband::acquire(move |news| {
            if let TaskbandNews::Icon(message) = news {
                let _ = tx.send(message);
            }
        })
        .expect("the taskband");
        let window = unsafe {
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WS_OVERLAPPED, 0, 0, 0, 0, None, None, None, None)
        }
        .unwrap();
        let owner = window.0 as isize;
        let next = || loop {
            let message = rx.recv_timeout(Duration::from_secs(5)).expect("the icon's message");
            if message.owner == owner {
                return message;
            }
        };

        let shared = unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap();
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: 7,
            uFlags: shell::NIF_MESSAGE | shell::NIF_ICON | shell::NIF_TIP | shell::NIF_GUID,
            uCallbackMessage: 0x8001,
            hIcon: shared,
            guidItem: windows::core::GUID::from_u128(0x12345678_9abc_def0_0102_0304050607ab),
            ..Default::default()
        };
        for (i, unit) in "Mochi test".encode_utf16().enumerate() {
            data.szTip[i] = unit;
        }
        // Added before Mochi came: refusing the change makes the app add its icon with its callback.
        assert!(!unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool());
        assert_eq!(next().action, IconAction::Modify);
        assert!(unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.as_bool());
        let mut added = next();
        assert_eq!((added.action, added.id, added.callback), (IconAction::Add, 7, Some(0x8001)));
        assert_eq!(added.tip.as_deref(), Some("Mochi test"));
        assert_eq!(added.guid.as_deref(), Some("{12345678-9ABC-DEF0-0102-0304050607AB}"));
        let icon = added.take_icon().flatten().expect("a copy of the icon");
        assert!(icon.serial != 0 && icon.handle != shared.0 as isize, "a copy Mochi owns");
        icons::destroy(icon);

        data.Anonymous = NOTIFYICONDATAW_0 { uVersion: 4 };
        assert!(unsafe { Shell_NotifyIconW(NIM_SETVERSION, &data) }.as_bool());
        assert_eq!(next().version, Some(4));

        // Explorer does not have this icon; after a click in Mochi, Mochi says where it is.
        let name = shell::NOTIFYICONIDENTIFIER {
            cbSize: size_of::<shell::NOTIFYICONIDENTIFIER>() as u32,
            hWnd: window,
            uID: 7,
            ..Default::default()
        };
        assert!(click(&Callback { owner, id: 7, message: 0x8001, version: 4 }, TrayClick::Right));
        let rect = unsafe { shell::Shell_NotifyIconGetRect(&name) }.expect("the icon's place");
        assert_eq!((rect.right - rect.left, rect.bottom - rect.top), (2 * REACH, 2 * REACH));

        assert!(unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool());
        assert_eq!(next().action, IconAction::Modify);
        assert!(unsafe { Shell_NotifyIconW(NIM_DELETE, &data) }.as_bool());
        assert_eq!(next().action, IconAction::Delete);
        assert!(!unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool());

        unsafe { DestroyWindow(window).unwrap() };
        drop(band);
    }
}
