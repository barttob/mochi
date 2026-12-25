//! The taskbar's windows: which windows get a button, which app each belongs to, a watcher that hears when they
//! come, go, change or ask for attention, and the apps' names, icons, launching and Windows' own taskbar pins.
//!
//! A window gets a button when it is visible, not cloaked (on another virtual desktop, or a suspended Store app) or
//! else hidden with a workspace of Mochi Tiles (`tiles`), has a title, is unowned or has `WS_EX_APPWINDOW`, is neither
//! a tool window nor a no-activate window (unless it has `WS_EX_APPWINDOW`), is not one of the shell's own (desktop,
//! taskbars, Start, Search) and, unless asked, not Mochi's. Its app is its AppUserModelID (the window's own, a Store
//! app's inside its frame, or its packaged process's), else its executable.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::Once;

use mochi_core::events::IconRef;
use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS, HANDLE, HWND, LPARAM, LRESULT, PROPERTYKEY, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToBSTR};
use windows::Win32::System::Com::{
    CLSCTX_ALL, CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistFile, STGM_READ,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RegGetValueW};
use windows::Win32::System::Threading::{GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{
    IExtractIconW, IShellFolder, IShellItem, IShellLinkW, IVirtualDesktopManager, SEE_MASK_FLAG_NO_UI,
    SEE_MASK_NOASYNC, SHBindToParent, SHCreateItemFromParsingName, SHELLEXECUTEINFOW, SHParseDisplayName,
    SIGDN_NORMALDISPLAY, ShellExecuteExW, ShellLink, VirtualDesktopManager,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, CreateWindowExW, DefWindowProcW, DeregisterShellHookWindow, DestroyWindow, EVENT_OBJECT_CLOAKED,
    EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, EnumWindows, FindWindowExW, GA_ROOT,
    GW_OWNER, GetAncestor, GetWindow, HWND_MESSAGE, IsIconic, IsWindowVisible, OBJID_WINDOW, RegisterClassW,
    RegisterShellHookWindow, RegisterWindowMessageW, SW_SHOWNORMAL, WINDOW_EX_STYLE, WINDOW_STYLE,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WNDCLASSW, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST,
};
use windows::core::{BOOL, GUID, HSTRING, Interface, Owned, PCWSTR, PWSTR, w};

use crate::com::Com;
use crate::icons;
use crate::tiles;
use crate::toplevel::{self, SHELL_CLASSES, SHELL_PROGRAMS, WindowId};

/// `PKEY_AppUserModel_ID`, the AppUserModelID of a window or shortcut.
const PKEY_APP_USER_MODEL_ID: PROPERTYKEY =
    PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 5 };

// What the shell hook's wParam says happened (winuser.h).
const HSHELL_WINDOWCREATED: usize = 1;
const HSHELL_WINDOWDESTROYED: usize = 2;
const HSHELL_WINDOWACTIVATED: usize = 4;
const HSHELL_REDRAW: usize = 6;
const HSHELL_ENDTASK: usize = 10;
const HSHELL_WINDOWREPLACED: usize = 13;
const HSHELL_WINDOWREPLACING: usize = 14;
const HSHELL_HIGHBIT: usize = 0x8000;
const HSHELL_RUDEAPPACTIVATED: usize = HSHELL_WINDOWACTIVATED | HSHELL_HIGHBIT;
const HSHELL_FLASH: usize = HSHELL_REDRAW | HSHELL_HIGHBIT;

const CLASS: PCWSTR = w!("MochiTasksWatch");

/// What the watcher heard about a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchNews {
    /// It was created, shown, hidden, destroyed, cloaked, uncloaked, minimised or restored, or Windows was asked to
    /// end it: whether it has a button, or how that looks, may have changed.
    Changed(WindowId),
    /// Its title or icon changed (`HSHELL_REDRAW`); also sent when it stops flashing.
    Redrawn(WindowId),
    /// It came to the front; None when no window did (the desktop, or a window being closed).
    Activated(Option<WindowId>),
    /// It asks for attention (`FlashWindowEx`); sent again with every flash.
    Flash(WindowId),
    /// `new` took `old`'s place: a hung window's ghost, or the window an app swapped in.
    Replaced { old: WindowId, new: WindowId },
}

type NewsCallback = Box<dyn FnMut(WatchNews)>;

thread_local! {
    static ON_NEWS: RefCell<Option<NewsCallback>> = const { RefCell::new(None) };
    /// The registered "SHELLHOOK" message.
    static SHELLHOOK: Cell<u32> = const { Cell::new(0) };
    /// The window an `HSHELL_WINDOWREPLACING` named, waiting for the `HSHELL_WINDOWREPLACED` that follows.
    static REPLACING: Cell<isize> = const { Cell::new(0) };
}

/// Calls back on this thread whenever a window's button may have changed (shell hook messages plus WinEvent hooks
/// for cloaking and minimising). Needs this thread's message loop; one per thread. Keeps COM (single-threaded) on
/// this thread while it lives, for the identity and name lookups below.
pub struct TaskWatcher {
    hwnd: HWND,
    hooks: Vec<HWINEVENTHOOK>,
    _com: Com,
}

impl TaskWatcher {
    /// `own` also reports Mochi's own windows (for tests); the taskbar leaves them out.
    pub fn start(own: bool, callback: impl FnMut(WatchNews) + 'static) -> crate::Result<Self> {
        let com = Com::init_single_threaded();
        register_class();
        let instance = unsafe { GetModuleHandleW(None) }?;
        // A message-only window: never shown, never enumerated, still registered for shell hook messages.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                CLASS,
                w!("Mochi tasks"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(instance.into()),
                None,
            )
        }?;
        SHELLHOOK.set(unsafe { RegisterWindowMessageW(w!("SHELLHOOK")) });
        if !unsafe { RegisterShellHookWindow(hwnd) }.as_bool() {
            let error = crate::Error::from_thread();
            let _ = unsafe { DestroyWindow(hwnd) };
            return Err(error);
        }
        ON_NEWS.set(Some(Box::new(callback)));
        let flags = if own { WINEVENT_OUTOFCONTEXT } else { WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS };
        let hooks =
            [(EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND), (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED)]
                .into_iter()
                .map(|(first, last)| unsafe { SetWinEventHook(first, last, None, Some(on_win_event), 0, 0, flags) })
                .filter(|hook| !hook.is_invalid())
                .collect();
        Ok(Self { hwnd, hooks, _com: com })
    }
}

impl Drop for TaskWatcher {
    fn drop(&mut self) {
        let _ = unsafe { DeregisterShellHookWindow(self.hwnd) };
        for hook in self.hooks.drain(..) {
            let _ = unsafe { UnhookWinEvent(hook) };
        }
        let _ = unsafe { DestroyWindow(self.hwnd) };
        ON_NEWS.set(None);
        SHELLHOOK.set(0);
        REPLACING.set(0);
    }
}

fn register_class() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let instance = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
        let class = WNDCLASSW {
            lpfnWndProc: Some(watch_proc),
            hInstance: instance.into(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        unsafe { RegisterClassW(&class) };
    });
}

fn report(news: WatchNews) {
    let Some(mut callback) = ON_NEWS.take() else { return };
    callback(news);
    ON_NEWS.with_borrow_mut(|slot| {
        slot.get_or_insert(callback);
    });
}

unsafe extern "system" fn watch_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let hook = SHELLHOOK.get();
    if hook == 0 || msg != hook {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let window = WindowId::from_raw(lparam.0);
    let news = match wparam.0 {
        HSHELL_WINDOWCREATED | HSHELL_WINDOWDESTROYED | HSHELL_ENDTASK => Some(WatchNews::Changed(window)),
        HSHELL_WINDOWACTIVATED | HSHELL_RUDEAPPACTIVATED => {
            Some(WatchNews::Activated((lparam.0 != 0).then_some(window)))
        }
        HSHELL_REDRAW => Some(WatchNews::Redrawn(window)),
        HSHELL_FLASH => Some(WatchNews::Flash(window)),
        HSHELL_WINDOWREPLACING => {
            REPLACING.set(lparam.0);
            Some(WatchNews::Changed(window))
        }
        HSHELL_WINDOWREPLACED => match REPLACING.replace(0) {
            0 => Some(WatchNews::Changed(window)),
            new => Some(WatchNews::Replaced { old: window, new: WindowId::from_raw(new) }),
        },
        _ => None,
    };
    if let Some(news) = news {
        report(news);
    }
    LRESULT(0)
}

unsafe extern "system" fn on_win_event(_: HWINEVENTHOOK, _: u32, hwnd: HWND, object: i32, child: i32, _: u32, _: u32) {
    // Only top-level windows themselves can have buttons.
    if object != OBJID_WINDOW.0 || child != CHILDID_SELF as i32 || hwnd.is_invalid() {
        return;
    }
    if unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd {
        return;
    }
    report(WatchNews::Changed(WindowId::from_hwnd(hwnd)));
}

/// A window that has a taskbar button, as `task_windows` lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskCandidate {
    pub id: WindowId,
    pub title: String,
    pub minimised: bool,
    /// The workspace Mochi Tiles hides it with; None while it is in sight.
    pub workspace: Option<String>,
}

/// Every window with a taskbar button, front to back. `own` includes Mochi's own windows. Reads nothing that can
/// wait on a hung window.
pub fn task_windows(own: bool) -> Vec<TaskCandidate> {
    let mut all: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM((&raw mut all) as isize)) };
    let own_pid = (!own).then(|| unsafe { GetCurrentProcessId() });
    all.into_iter()
        .filter(|&hwnd| takes_button(hwnd) && !is_skipped(hwnd, own_pid))
        .filter_map(|hwnd| {
            let workspace = match sight(hwnd) {
                Sight::Shown => None,
                Sight::Workspace(name) => Some(name),
                Sight::Cloaked | Sight::Hidden => return None,
            };
            let title = toplevel::title(hwnd);
            let minimised = unsafe { IsIconic(hwnd) }.as_bool();
            (!title.is_empty()).then(|| TaskCandidate { id: WindowId::from_hwnd(hwnd), title, minimised, workspace })
        })
        .collect()
}

unsafe extern "system" fn collect(hwnd: HWND, found: LPARAM) -> BOOL {
    // SAFETY: `task_windows` passes a pointer to its Vec, which outlives EnumWindows.
    unsafe { (*(found.0 as *mut Vec<HWND>)).push(hwnd) };
    BOOL(1)
}

/// A window Flip offers: one with a taskbar button, or one that would have it on another virtual desktop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwitchCandidate {
    pub id: WindowId,
    pub title: String,
    pub minimised: bool,
    pub topmost: bool,
    /// On another virtual desktop.
    pub elsewhere: bool,
    /// The workspace Mochi Tiles hides it with; None while it is in sight.
    pub workspace: Option<String>,
}

/// Tells which virtual desktop windows are on (`IVirtualDesktopManager`). Keeps COM on this thread while it lives.
pub struct VirtualDesktops {
    /// None when Windows does not offer it; then no window counts as on another desktop.
    manager: Option<IVirtualDesktopManager>,
    /// Declared last: dropped after the manager.
    _com: Com,
}

impl VirtualDesktops {
    pub fn new() -> Self {
        let com = Com::init_single_threaded();
        let manager = unsafe { CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL) }.ok();
        Self { manager, _com: com }
    }

    /// The id of the virtual desktop a window is on, as `Desktop::id` writes it; None for windows on none.
    pub fn desktop_of(&self, id: WindowId) -> Option<String> {
        let desktop = unsafe { self.manager.as_ref()?.GetWindowDesktopId(id.hwnd()) }.ok()?;
        (desktop != GUID::zeroed()).then(|| format!("{desktop:?}"))
    }

    /// Whether a window belongs to a virtual desktop other than the one shown. Suspended Store apps and frames
    /// whose app has not shown belong to none.
    fn elsewhere(&self, hwnd: HWND) -> bool {
        let Some(manager) = &self.manager else { return false };
        match unsafe { manager.GetWindowDesktopId(hwnd) } {
            Ok(desktop) if desktop != GUID::zeroed() => {
                !unsafe { manager.IsWindowOnCurrentVirtualDesktop(hwnd) }.is_ok_and(|current| current.as_bool())
            }
            _ => false,
        }
    }
}

impl Default for VirtualDesktops {
    fn default() -> Self {
        Self::new()
    }
}

/// Every window Flip offers, front to back as Windows stacks them: those with a taskbar button, and with
/// `desktops` those on other virtual desktops too. Never Mochi's own. Reads nothing that can wait on a hung window.
pub fn switch_windows(desktops: Option<&VirtualDesktops>) -> Vec<SwitchCandidate> {
    let mut all: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM((&raw mut all) as isize)) };
    let own_pid = unsafe { GetCurrentProcessId() };
    all.into_iter()
        .filter(|&hwnd| takes_button(hwnd) && !is_skipped(hwnd, Some(own_pid)))
        .filter_map(|hwnd| {
            let (elsewhere, workspace) = match sight(hwnd) {
                Sight::Shown => (false, None),
                Sight::Workspace(name) => (false, Some(name)),
                Sight::Cloaked if desktops.is_some_and(|desktops| desktops.elsewhere(hwnd)) => (true, None),
                Sight::Cloaked | Sight::Hidden => return None,
            };
            let title = toplevel::title(hwnd);
            (!title.is_empty()).then(|| SwitchCandidate {
                id: WindowId::from_hwnd(hwnd),
                title,
                minimised: unsafe { IsIconic(hwnd) }.as_bool(),
                topmost: toplevel::ex_style(hwnd) & WS_EX_TOPMOST.0 != 0,
                elsewhere,
                workspace,
            })
        })
        .collect()
}

/// Whether and why a window is out of sight.
enum Sight {
    Shown,
    /// Mochi Tiles hides it with this workspace.
    Workspace(String),
    /// On another virtual desktop, a suspended Store app, or a frame whose app has not shown yet.
    Cloaked,
    /// Its program hides it.
    Hidden,
}

fn sight(hwnd: HWND) -> Sight {
    let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
    if visible && !is_cloaked(hwnd) {
        return Sight::Shown;
    }
    // Tiles may hide windows either way.
    match tiles::marked(hwnd) {
        Some(name) => Sight::Workspace(name),
        None if visible => Sight::Cloaked,
        None => Sight::Hidden,
    }
}

/// The workspace Mochi Tiles hides a window with; None for windows in sight and those it does not hide.
pub fn workspace(id: WindowId) -> Option<String> {
    match sight(id.hwnd()) {
        Sight::Workspace(name) => Some(name),
        _ => None,
    }
}

/// Unowned or `WS_EX_APPWINDOW`, and no tool or no-activate window unless `WS_EX_APPWINDOW`.
fn takes_button(hwnd: HWND) -> bool {
    let ex_style = toplevel::ex_style(hwnd);
    ex_style & WS_EX_APPWINDOW.0 != 0
        || (ex_style & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) == 0 && unsafe { GetWindow(hwnd, GW_OWNER) }.is_err())
}

/// A window of the process `skip_pid`, or one of the shell's own (desktop, taskbars).
fn is_skipped(hwnd: HWND, skip_pid: Option<u32>) -> bool {
    skip_pid.is_some_and(|pid| toplevel::pid(hwnd) == pid) || SHELL_CLASSES.contains(&toplevel::class(hwnd).as_str())
}

/// Cloaked windows are on another virtual desktop, suspended Store apps, or frames whose app has not shown yet.
fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    let size = size_of::<u32>() as u32;
    let read = unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size) };
    read.is_ok() && cloaked != 0
}

/// Whether the window is in sight, has a taskbar button and belongs to another program.
pub fn is_app(id: WindowId) -> bool {
    let hwnd = id.hwnd();
    takes_button(hwnd)
        && matches!(sight(hwnd), Sight::Shown)
        && !is_skipped(hwnd, Some(unsafe { GetCurrentProcessId() }))
}

/// Whether a window is one of Mochi's own (this process's).
pub fn is_mochi(id: WindowId) -> bool {
    toplevel::pid(id.hwnd()) == unsafe { GetCurrentProcessId() }
}

/// The window's icon, the large one first; the window's app owns it. Waits at most about 150 ms on a hung window.
pub fn window_icon(id: WindowId) -> Option<IconRef> {
    toplevel::icon_in_order(id.hwnd(), true)
}

/// Which app a window belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppIdentity {
    /// `TaskApp::key`: the AppUserModelID, else the executable's full path in lower case.
    pub key: String,
    pub aumid: Option<String>,
    /// The executable's full path as Windows spells it; empty when unknown.
    pub exe: String,
    /// False while it may still change: a Store app's frame that does not hold its app yet.
    pub settled: bool,
}

impl AppIdentity {
    pub fn new(aumid: Option<String>, exe: String, settled: bool) -> Self {
        let aumid = aumid.filter(|aumid| !aumid.trim().is_empty());
        let key = aumid.clone().unwrap_or_else(|| exe.to_lowercase());
        Self { key, aumid, exe, settled }
    }
}

/// The app a window belongs to; None for the shell's own windows (Start, Search, notification centre).
pub fn identity(id: WindowId) -> Option<AppIdentity> {
    let hwnd = id.hwnd();
    let pid = toplevel::pid(hwnd);
    let mut exe = toplevel::exe_path(pid).unwrap_or_default();
    let stem = file_stem(&exe);
    if SHELL_PROGRAMS.iter().any(|program| program.eq_ignore_ascii_case(&stem)) {
        return None;
    }
    let _com = Com::init_single_threaded();
    let mut aumid = window_aumid(hwnd);
    let mut settled = true;
    if stem.eq_ignore_ascii_case("ApplicationFrameHost") {
        // A Store app's own process owns the CoreWindow inside its frame; minimised or starting, the frame may be
        // empty, and only the frame's AppUserModelID (if any) tells whose it is.
        match unsafe { FindWindowExW(Some(hwnd), None, w!("Windows.UI.Core.CoreWindow"), None) } {
            Ok(core) => {
                let inner = toplevel::pid(core);
                if let Some(path) = toplevel::exe_path(inner) {
                    exe = path;
                }
                aumid = aumid.or_else(|| process_aumid(inner));
            }
            Err(_) => settled = aumid.is_some(),
        }
    }
    let aumid = aumid.or_else(|| process_aumid(pid)).or_else(|| is_explorer(&exe).then(|| EXPLORER_AUMID.to_string()));
    let mut identity = AppIdentity::new(aumid, exe, settled);
    if identity.key.is_empty() {
        // Neither says anything (a protected process): the process stands alone.
        identity.key = format!("process {pid}");
    }
    Some(identity)
}

/// File Explorer's AppUserModelID. Explorer sets it for its whole process, which other processes cannot read, and
/// its folder windows carry none of their own.
const EXPLORER_AUMID: &str = "Microsoft.Windows.Explorer";

fn is_explorer(exe: &str) -> bool {
    let windows = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    exe.eq_ignore_ascii_case(&windows.join("explorer.exe").to_string_lossy())
}

fn file_stem(path: &str) -> String {
    Path::new(path).file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The AppUserModelID a window carries itself (`SHGetPropertyStoreForWindow`), as Explorer groups by.
fn window_aumid(hwnd: HWND) -> Option<String> {
    let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(hwnd) }.ok()?;
    property_string(&store, &PKEY_APP_USER_MODEL_ID)
}

fn property_string(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    let mut value = unsafe { store.GetValue(key) }.ok()?;
    let text = unsafe { PropVariantToBSTR(&value) }.map(|text| text.to_string());
    let _ = unsafe { PropVariantClear(&mut value) };
    text.ok().filter(|text| !text.is_empty())
}

/// A packaged process's AppUserModelID; None for ordinary programs.
fn process_aumid(pid: u32) -> Option<String> {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    // SAFETY: OpenProcess succeeded, so the handle is open and owned here.
    let process: Owned<HANDLE> = unsafe { Owned::new(process) };
    // APPLICATION_USER_MODEL_ID_MAX_LENGTH is 130 characters with the null.
    let mut buffer = [0u16; 256];
    let mut len = buffer.len() as u32;
    let result = unsafe { GetApplicationUserModelId(*process, &mut len, Some(PWSTR(buffer.as_mut_ptr()))) };
    if result != ERROR_SUCCESS {
        return None;
    }
    let len = (len as usize).min(buffer.len());
    let end = buffer[..len].iter().position(|&unit| unit == 0).unwrap_or(len);
    Some(String::from_utf16_lossy(&buffer[..end])).filter(|aumid| !aumid.is_empty())
}

/// The Start menu's item for an AppUserModelID, which exists when some shortcut or package names the app.
fn apps_folder_item(aumid: &str) -> Option<IShellItem> {
    let _com = Com::init_single_threaded();
    let path = HSTRING::from(format!("shell:AppsFolder\\{aumid}"));
    unsafe { SHCreateItemFromParsingName(&path, None) }.ok()
}

/// What people call an app: its Start menu name, else its executable's description, else its file name.
pub fn app_name(identity: &AppIdentity) -> String {
    let start_name = identity.aumid.as_deref().and_then(apps_folder_item).and_then(|item| {
        let name = unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok()?;
        // SAFETY: on success the shell returns a valid null-terminated string, which this process then owns.
        let text = unsafe { name.to_string() }.ok();
        unsafe { CoTaskMemFree(Some(name.0.cast_const().cast())) };
        text.filter(|text| !text.is_empty())
    });
    start_name
        .or_else(|| exe_description(&identity.exe))
        .or_else(|| Some(file_stem(&identity.exe)).filter(|stem| !stem.is_empty()))
        .unwrap_or_else(|| identity.key.clone())
}

/// The `FileDescription` in an executable's version information, e.g. `Visual Studio Code`.
fn exe_description(exe: &str) -> Option<String> {
    if exe.is_empty() {
        return None;
    }
    let path = HSTRING::from(exe);
    let size = unsafe { GetFileVersionInfoSizeW(&path, None) };
    if size == 0 {
        return None;
    }
    let mut data = vec![0u8; size as usize];
    unsafe { GetFileVersionInfoW(&path, None, size, data.as_mut_ptr().cast()) }.ok()?;
    let block = data.as_ptr().cast();

    // The languages and code pages the strings come in; US English Unicode when the file does not say.
    let mut languages = vec![(0x0409u16, 0x04B0u16)];
    let mut pointer = std::ptr::null_mut();
    let mut len = 0u32;
    if unsafe { VerQueryValueW(block, w!("\\VarFileInfo\\Translation"), &mut pointer, &mut len) }.as_bool() && len >= 4
    {
        // SAFETY: VerQueryValueW points into `data` at `len` bytes of (language, code page) pairs of u16s.
        let pairs = unsafe { std::slice::from_raw_parts(pointer as *const u16, len as usize / 2) };
        languages =
            pairs.as_chunks::<2>().0.iter().map(|&[language, page]| (language, page)).chain(languages).collect();
    }
    languages.into_iter().find_map(|(language, page)| {
        let query = HSTRING::from(format!("\\StringFileInfo\\{language:04x}{page:04x}\\FileDescription"));
        let mut pointer = std::ptr::null_mut();
        let mut len = 0u32;
        if !unsafe { VerQueryValueW(block, &query, &mut pointer, &mut len) }.as_bool() || len == 0 {
            return None;
        }
        // SAFETY: VerQueryValueW points into `data` at a string of `len` characters, its null included.
        let text = unsafe { std::slice::from_raw_parts(pointer as *const u16, len as usize) };
        let end = text.iter().position(|&unit| unit == 0).unwrap_or(text.len());
        Some(String::from_utf16_lossy(&text[..end]).trim().to_string()).filter(|text| !text.is_empty())
    })
}

/// What starts an app again: `shell:AppsFolder\<AUMID>` when the Start menu knows its AppUserModelID, else its
/// executable.
pub fn launch_target(identity: &AppIdentity) -> String {
    match &identity.aumid {
        Some(aumid) if apps_folder_item(aumid).is_some() => format!("shell:AppsFolder\\{aumid}"),
        _ => identity.exe.clone(),
    }
}

/// Starts `target` (a shortcut, `shell:AppsFolder\<AUMID>` or an executable) as Explorer would, letting the app
/// come to the front.
pub fn launch(target: &str) -> crate::Result<()> {
    let _com = Com::init_single_threaded();
    toplevel::hand_on_front();
    let file = HSTRING::from(target);
    // Programs start in their own folder, as their shortcuts usually say.
    let folder = Path::new(target)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
        .then(|| Path::new(target).parent().map(|folder| HSTRING::from(folder.as_os_str())))
        .flatten();
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpFile: PCWSTR(file.as_ptr()),
        lpDirectory: folder.as_ref().map_or(PCWSTR::null(), |folder| PCWSTR(folder.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }
}

/// Asks every window to close, as their close buttons would.
pub fn close_all(windows: &[WindowId]) {
    for &window in windows {
        toplevel::close(window);
    }
}

/// The icon Explorer shows for `target` (a shortcut, `shell:AppsFolder\<AUMID>` or a file), 32 px at 100%, without
/// the shortcut arrow. A copy Mochi owns: destroy it with `icons::destroy`.
pub fn app_icon(target: &str) -> Option<IconRef> {
    app_icon_sized(target, 32)
}

/// Like `app_icon`, `size` pixels square.
pub fn app_icon_sized(target: &str, size: i32) -> Option<IconRef> {
    let _com = Com::init_single_threaded();
    let mut pidl = std::ptr::null_mut();
    unsafe { SHParseDisplayName(&HSTRING::from(target), None, &mut pidl, 0, None) }.ok()?;
    // The item's own icon extractor, through its folder: Explorer's icons carry the shortcut arrow.
    let mut child = std::ptr::null_mut();
    let folder = unsafe { SHBindToParent::<IShellFolder>(pidl, Some(&mut child)) };
    let extractor = folder.and_then(|folder| unsafe {
        folder.GetUIObjectOf::<IExtractIconW>(HWND::default(), &[child.cast_const()], None)
    });
    // `child` points into `pidl`, so the extractor is made before `pidl` is freed.
    unsafe { CoTaskMemFree(Some(pidl.cast_const().cast())) };
    icons::extract(&extractor.ok()?, size)
}

/// A shortcut pinned to Windows' own taskbar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinnedLink {
    /// The `.lnk` file, which is what starts the app.
    pub link: PathBuf,
    /// The shortcut's name, as the taskbar shows it.
    pub name: String,
    /// The AppUserModelID the shortcut gives its app, if any.
    pub aumid: Option<String>,
    /// The program the shortcut starts; empty when it points elsewhere (a Store app, a folder).
    pub target: String,
}

impl PinnedLink {
    /// `TaskApp::key` of the app it starts: its AppUserModelID, else its program's path in lower case, else the
    /// shortcut's own path in lower case.
    pub fn key(&self) -> String {
        match &self.aumid {
            Some(aumid) => aumid.clone(),
            None if !self.target.is_empty() => self.target.to_lowercase(),
            None => self.link.to_string_lossy().to_lowercase(),
        }
    }
}

const TASKBAND_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband";

/// The shortcuts pinned to Windows' own taskbar, in its order.
pub fn windows_pins() -> Vec<PinnedLink> {
    let Some(appdata) = std::env::var_os("APPDATA") else { return Vec::new() };
    let folder = PathBuf::from(appdata).join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
    let favorites = registry_binary(TASKBAND_KEY, "Favorites");
    read_pins(&folder, favorites.as_deref())
}

/// The shortcuts in `folder`, in the order `favorites` (Explorer's `Taskband\Favorites` value) names them.
pub fn read_pins(folder: &Path, favorites: Option<&[u8]>) -> Vec<PinnedLink> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| Path::new(name).extension().is_some_and(|extension| extension.eq_ignore_ascii_case("lnk")))
        .collect();
    order_by_favorites(&mut names, favorites);
    names.into_iter().filter_map(|name| read_link(&folder.join(name))).collect()
}

/// Puts shortcut file names in the order they first appear (in UTF-16) in Explorer's `Favorites` value, which
/// holds the pinned items' ID lists in taskbar order; names it lacks go last, alphabetically.
pub fn order_by_favorites(names: &mut [String], favorites: Option<&[u8]>) {
    let place = |name: &str| -> Option<usize> {
        let favorites = favorites?;
        let needle: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        if needle.is_empty() {
            return None;
        }
        favorites.windows(needle.len()).position(|window| window == needle)
    };
    names.sort_by_cached_key(|name| (place(name).unwrap_or(usize::MAX), name.to_lowercase()));
}

/// A shortcut's program and AppUserModelID; None when it cannot be read.
pub fn read_link(link: &Path) -> Option<PinnedLink> {
    let _com = Com::init_single_threaded();
    let shell_link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let file: IPersistFile = shell_link.cast().ok()?;
    unsafe { file.Load(&HSTRING::from(link.as_os_str()), STGM_READ) }.ok()?;
    let mut path = [0u16; 1024];
    let target = match unsafe { shell_link.GetPath(&mut path, std::ptr::null_mut(), 0) } {
        Ok(()) => {
            let end = path.iter().position(|&unit| unit == 0).unwrap_or(path.len());
            String::from_utf16_lossy(&path[..end])
        }
        Err(_) => String::new(),
    };
    let aumid =
        shell_link.cast::<IPropertyStore>().ok().and_then(|store| property_string(&store, &PKEY_APP_USER_MODEL_ID));
    let name = file_stem(&link.to_string_lossy());
    Some(PinnedLink { link: link.to_path_buf(), name, aumid, target })
}

/// A binary value under HKEY_CURRENT_USER.
pub(crate) fn registry_binary(key: &str, name: &str) -> Option<Vec<u8>> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut buffer = vec![0u8; 4096];
    loop {
        let mut size = buffer.len() as u32;
        let data = buffer.as_mut_ptr().cast();
        let result = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, &key, &name, RRF_RT_REG_BINARY, None, Some(data), Some(&mut size))
        };
        match result {
            ERROR_SUCCESS => {
                buffer.truncate(size as usize);
                return Some(buffer);
            }
            ERROR_MORE_DATA => buffer.resize(size as usize, 0),
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::{Window, WindowKind, WindowSpec};
    use mochi_core::geometry::Rect;
    use std::time::{Duration, Instant};
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, FLASHW_STOP, FLASHW_TRAY, FLASHWINFO, FlashWindowEx, MSG, PM_REMOVE, PeekMessageW,
        TranslateMessage,
    };

    /// Runs this thread's message loop until `done` or `timeout`.
    fn pump_until(timeout: Duration, mut done: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + timeout;
        while Instant::now() < end {
            let mut msg = MSG::default();
            while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                let _ = unsafe { TranslateMessage(&msg) };
                unsafe { DispatchMessageW(&msg) };
            }
            if done() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    fn listed(id: WindowId) -> Option<TaskCandidate> {
        task_windows(true).into_iter().find(|candidate| candidate.id == id)
    }

    #[test]
    fn tasks_watcher_lists_a_window_and_drops_it() {
        let news = std::rc::Rc::new(RefCell::new(Vec::new()));
        let heard = news.clone();
        let _watcher = TaskWatcher::start(true, move |n| heard.borrow_mut().push(n)).expect("a watcher");
        let title = format!("Mochi tasks test {}", std::process::id());
        let spec = WindowSpec { title: &title, kind: WindowKind::Normal, rect: Rect::new(100, 100, 300, 200) };
        let window = Window::create(&spec, |_, _| {}).expect("a window");
        let id = window.id();
        assert_eq!(listed(id), None, "hidden windows have no button");
        assert_eq!(task_windows(false).iter().find(|c| c.id == id), None);

        window.show();
        let created = pump_until(Duration::from_secs(5), || news.borrow().contains(&WatchNews::Changed(id)));
        assert!(created, "the shell hook reports the new window: {:?}", news.borrow());
        let candidate = listed(id).expect("a button for the window");
        assert_eq!(candidate.title, title);
        assert!(!task_windows(false).iter().any(|c| c.id == id), "Mochi's own windows are left out");

        let identity = identity(id).expect("an ordinary window");
        let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        assert_eq!(identity.key, exe.to_lowercase());
        assert!(identity.exe.eq_ignore_ascii_case(&exe), "{} != {exe}", identity.exe);
        assert_eq!(identity.aumid, None);
        assert!(!app_name(&identity).is_empty());

        // A flash is news of its own; stopping it redraws the button.
        news.borrow_mut().clear();
        let flash = |flags| FLASHWINFO {
            cbSize: size_of::<FLASHWINFO>() as u32,
            hwnd: id.hwnd(),
            dwFlags: flags,
            uCount: 1,
            dwTimeout: 0,
        };
        let _ = unsafe { FlashWindowEx(&flash(FLASHW_TRAY)) };
        assert!(pump_until(Duration::from_secs(5), || news.borrow().contains(&WatchNews::Flash(id))));
        let _ = unsafe { FlashWindowEx(&flash(FLASHW_STOP)) };
        pump_until(Duration::from_millis(300), || false);
        eprintln!("after FLASHW_STOP: {:?}", news.borrow());

        news.borrow_mut().clear();
        window.destroy();
        let gone = pump_until(Duration::from_secs(5), || news.borrow().contains(&WatchNews::Changed(id)));
        assert!(gone, "the shell hook reports the window's end: {:?}", news.borrow());
        assert_eq!(listed(id), None);
    }

    #[test]
    fn windows_hidden_with_a_workspace_stay_listed() {
        use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
        let title = format!("Mochi workspace test {}", std::process::id());
        let spec = WindowSpec { title: &title, kind: WindowKind::Normal, rect: Rect::new(100, 100, 300, 200) };
        let window = Window::create(&spec, |_, _| {}).expect("a window");
        let id = window.id();
        let on = || listed(id).map(|candidate| candidate.workspace);
        let cloak = |on: bool| {
            let on = BOOL::from(on);
            let size = size_of::<BOOL>() as u32;
            unsafe { DwmSetWindowAttribute(id.hwnd(), DWMWA_CLOAK, (&raw const on).cast(), size) }.unwrap();
        };
        window.show();
        tiles::mark(id, "mail").unwrap();
        assert_eq!(on(), Some(None), "a mark on a window in sight means nothing");
        assert!(!tiles::show(id));
        window.hide();
        assert_eq!(on(), Some(Some("mail".into())));
        window.show();
        cloak(true);
        assert_eq!(on(), Some(Some("mail".into())), "cloaked instead of hidden");
        tiles::unmark(id);
        assert_eq!(on(), None, "cloaked by something else");
        cloak(false);
        assert_eq!(on(), Some(None));
        window.destroy();
    }

    #[test]
    fn pins_follow_the_favorites_order() {
        // An odd byte first, so the names start at odd offsets as they may in real ID lists.
        let mut favorites = vec![1u8, 2, 3];
        favorites.extend("\0b.lnk x Zen.lnk a.lnk".encode_utf16().flat_map(u16::to_le_bytes));
        let mut names: Vec<String> = ["c.lnk", "a.lnk", "Zen.lnk", "b.lnk", "B2.lnk"].map(String::from).to_vec();
        order_by_favorites(&mut names, Some(&favorites));
        assert_eq!(names, ["b.lnk", "Zen.lnk", "a.lnk", "B2.lnk", "c.lnk"]);
        order_by_favorites(&mut names, None);
        assert_eq!(names, ["a.lnk", "b.lnk", "B2.lnk", "c.lnk", "Zen.lnk"]);
    }

    #[test]
    fn reads_pinned_shortcuts() {
        let folder = std::env::temp_dir().join(format!("mochi-tasks-pins-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let target = std::env::current_exe().unwrap();
        crate::shortcut::create(&folder.join("Test App.lnk"), &target, "", "test").unwrap();
        std::fs::write(folder.join("notes.txt"), "not a shortcut").unwrap();
        let pins = read_pins(&folder, None);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(pins.len(), 1, "{pins:?}");
        let pin = &pins[0];
        assert_eq!(pin.name, "Test App");
        assert_eq!(pin.aumid, None);
        assert!(pin.target.eq_ignore_ascii_case(&target.to_string_lossy()), "{}", pin.target);
        assert_eq!(pin.key(), target.to_string_lossy().to_lowercase());
        assert!(pin.link.ends_with("Test App.lnk"));
    }

    #[test]
    fn identities_prefer_the_app_user_model_id() {
        let exe = r"C:\Program Files\Thing\Thing.exe".to_string();
        let plain = AppIdentity::new(None, exe.clone(), true);
        assert_eq!(plain.key, r"c:\program files\thing\thing.exe");
        let packaged = AppIdentity::new(Some("Thing.App_abc!App".into()), exe.clone(), true);
        assert_eq!(packaged.key, "Thing.App_abc!App");
        assert_eq!(AppIdentity::new(Some(" ".into()), exe, true).aumid, None);
    }
}
