//! Top-level application windows: listing them as Alt+Tab would, following which one is in front, and the window
//! actions of the Window Bit.

use std::cell::RefCell;
use std::path::Path;

use mochi_core::events::{IconRef, WindowSummary};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_MOUSE, SendInput};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, CHILDID_SELF, EVENT_OBJECT_DESTROY, EVENT_OBJECT_LOCATIONCHANGE,
    EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_SHOW, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZESTART, EnumWindows,
    FindWindowExW, FindWindowW, GA_ROOTOWNER, GCLP_HICON, GCLP_HICONSM, GW_OWNER, GWL_EXSTYLE, GetAncestor,
    GetClassLongPtrW, GetClassNameW, GetForegroundWindow, GetWindow, GetWindowLongW, GetWindowTextLengthW,
    GetWindowTextW, GetWindowThreadProcessId, HWND_NOTOPMOST, HWND_TOPMOST, ICON_BIG, ICON_SMALL, ICON_SMALL2,
    IsIconic, IsWindow, IsWindowVisible, IsZoomed, OBJID_WINDOW, PostMessageW, SMTO_ABORTIFHUNG, SMTO_BLOCK,
    SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOWMINNOACTIVE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SendMessageTimeoutW, SetForegroundWindow, SetWindowPos, ShowWindowAsync, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WM_CLOSE, WM_GETICON, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};
use windows::core::{BOOL, HSTRING, Owned, PWSTR, w};

/// Names a top-level window of any process. Plain data: safe to keep after the window closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowId(isize);

impl WindowId {
    pub(crate) fn from_hwnd(hwnd: HWND) -> Self {
        Self(hwnd.0 as isize)
    }

    pub(crate) fn hwnd(self) -> HWND {
        HWND(self.0 as _)
    }

    /// The window with this handle, as `WindowSummary::id` and the `window.*` commands write it.
    pub fn from_raw(raw: isize) -> Self {
        Self(raw)
    }

    pub fn raw(self) -> isize {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppWindow {
    pub id: WindowId,
    pub title: String,
    pub class: String,
    pub pid: u32,
}

impl AppWindow {
    pub fn of(id: WindowId) -> Self {
        let hwnd = id.hwnd();
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        let mut buffer = [0u16; 256];
        let len = unsafe { GetWindowTextW(hwnd, &mut buffer) }.max(0) as usize;
        let title = String::from_utf16_lossy(&buffer[..len]);
        let len = unsafe { GetClassNameW(hwnd, &mut buffer) }.max(0) as usize;
        let class = String::from_utf16_lossy(&buffer[..len]);
        Self { id, title, class, pid }
    }
}

/// Windows that Alt+Tab would list, front to back.
pub fn app_windows() -> Vec<AppWindow> {
    let mut found: Vec<WindowId> = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM((&raw mut found) as isize)) };
    found.into_iter().map(AppWindow::of).filter(|w| !w.title.is_empty()).collect()
}

unsafe extern "system" fn collect(hwnd: HWND, found: LPARAM) -> BOOL {
    if is_app_window(hwnd) {
        // SAFETY: `app_windows` passes a pointer to its Vec, which outlives EnumWindows.
        unsafe { (*(found.0 as *mut Vec<WindowId>)).push(WindowId::from_hwnd(hwnd)) };
    }
    BOOL(1)
}

fn is_app_window(hwnd: HWND) -> bool {
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() || unsafe { GetWindow(hwnd, GW_OWNER) }.is_ok() {
        return false;
    }
    let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    if ex_style & WS_EX_TOOLWINDOW.0 != 0 && ex_style & WS_EX_APPWINDOW.0 == 0 {
        return false;
    }
    // Cloaked windows are on another virtual desktop or are suspended Store apps.
    let mut cloaked = 0u32;
    let size = size_of::<u32>() as u32;
    let read = unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size) };
    read.is_err() || cloaked == 0
}

pub fn foreground() -> Option<WindowId> {
    let hwnd = unsafe { GetForegroundWindow() };
    (!hwnd.is_invalid()).then(|| WindowId::from_hwnd(hwnd))
}

/// The window at the top of `id`'s chain of owners: the app window a dialog belongs to; `id` itself when unowned.
pub fn root_owner(id: WindowId) -> WindowId {
    let root = unsafe { GetAncestor(id.hwnd(), GA_ROOTOWNER) };
    if root.is_invalid() { id } else { WindowId::from_hwnd(root) }
}

/// Brings a window to the front. Windows may refuse; returns whether it agreed.
pub fn activate(id: WindowId) -> bool {
    unsafe { SetForegroundWindow(id.hwnd()) }.as_bool()
}

/// Returns the keyboard to the window that had it before one of Mochi's took it. One minimised since stays so, and
/// Windows picks the next window once Mochi's hides.
pub fn give_back(id: WindowId) {
    if !unsafe { IsIconic(id.hwnd()) }.as_bool() {
        activate(id);
    }
}

/// The first top-level window, of any process, whose title is exactly `title`.
pub fn find_by_title(title: &str) -> Option<WindowId> {
    let found = unsafe { FindWindowW(None, &HSTRING::from(title)) }.ok()?;
    Some(WindowId::from_hwnd(found))
}

/// Restores a window if it is minimised and brings it to the front. Windows may refuse the second part; returns
/// whether it agreed.
pub fn bring_to_front(id: WindowId) -> bool {
    if unsafe { IsIconic(id.hwnd()) }.as_bool() {
        let _ = unsafe { ShowWindowAsync(id.hwnd(), SW_RESTORE) };
    }
    activate(id)
}

/// Like `bring_to_front`, but when Windows refuses because Mochi did not get the last input (a key the keyboard
/// hook took, a command from another thread), it sends an empty mouse input first, which makes Mochi the last
/// process to receive input, and asks again. Returns whether the window came to the front.
pub fn force_to_front(id: WindowId) -> bool {
    if bring_to_front(id) {
        return true;
    }
    take_last_input();
    activate(id)
}

/// Makes Mochi the last process to receive input, which lets it choose the window in front.
fn take_last_input() {
    let input = INPUT { r#type: INPUT_MOUSE, ..Default::default() };
    unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
}

/// Lets the program about to start come to the front, also when Mochi did not get the last input itself (see
/// `force_to_front`): Windows would open its window behind the others then.
pub(crate) fn hand_on_front() {
    if unsafe { AllowSetForegroundWindow(ASFW_ANY) }.is_err() {
        take_last_input();
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    }
}

type ForegroundCallback = Box<dyn FnMut(WindowId)>;

thread_local! {
    static ON_FOREGROUND: RefCell<Option<ForegroundCallback>> = const { RefCell::new(None) };
}

/// Calls back on this thread whenever another window comes to the front. Needs this thread's message loop;
/// one per thread.
pub struct ForegroundWatch(HWINEVENTHOOK);

impl ForegroundWatch {
    pub fn start(callback: impl FnMut(WindowId) + 'static) -> Self {
        ON_FOREGROUND.set(Some(Box::new(callback)));
        let flags = WINEVENT_OUTOFCONTEXT;
        let hook = unsafe {
            SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_foreground), 0, 0, flags)
        };
        Self(hook)
    }
}

impl Drop for ForegroundWatch {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWinEvent(self.0) };
        ON_FOREGROUND.set(None);
    }
}

unsafe extern "system" fn on_foreground(_: HWINEVENTHOOK, _: u32, hwnd: HWND, _: i32, _: i32, _: u32, _: u32) {
    let Some(mut callback) = ON_FOREGROUND.take() else { return };
    callback(WindowId::from_hwnd(hwnd));
    ON_FOREGROUND.with_borrow_mut(|slot| {
        slot.get_or_insert(callback);
    });
}

/// How long to wait for a window to hand over its icon before treating it as hung.
const ICON_TIMEOUT_MS: u32 = 50;

/// What the Window Bit shows about a window. Never waits more than about 150 ms, even for a hung window.
pub fn summary(id: WindowId) -> WindowSummary {
    let hwnd = id.hwnd();
    WindowSummary {
        id: id.0,
        title: title(hwnd),
        app: app_name(hwnd),
        icon: icon(hwnd),
        maximised: unsafe { IsZoomed(hwnd) }.as_bool(),
        topmost: ex_style(hwnd) & WS_EX_TOPMOST.0 != 0,
    }
}

pub fn minimise(id: WindowId) {
    // SW_MINIMIZE brings the next window to the front, which would take the keyboard from Flip or Spread.
    let how = if foreground() == Some(id) { SW_MINIMIZE } else { SW_SHOWMINNOACTIVE };
    // ShowWindowAsync does not wait for the window's thread, so a hung window cannot stall the caller.
    let _ = unsafe { ShowWindowAsync(id.hwnd(), how) };
}

/// Maximises the window, or restores it when it is maximised.
pub fn toggle_maximise(id: WindowId) {
    let zoomed = unsafe { IsZoomed(id.hwnd()) }.as_bool();
    let _ = unsafe { ShowWindowAsync(id.hwnd(), if zoomed { SW_RESTORE } else { SW_MAXIMIZE }) };
}

/// Keeps the window above others, or stops doing so. Windows refuses for windows of elevated programs.
pub fn set_topmost(id: WindowId, topmost: bool) -> crate::Result<()> {
    let after = if topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
    unsafe { SetWindowPos(id.hwnd(), Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) }
}

/// Asks the window to close, as its close button would; the app may ask to save first.
pub fn close(id: WindowId) {
    let _ = unsafe { PostMessageW(Some(id.hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
}

pub(crate) fn ex_style(hwnd: HWND) -> u32 {
    unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 }
}

pub(crate) fn title(hwnd: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(hwnd) }.max(0) as usize;
    let mut buffer = vec![0u16; len + 1];
    let len = unsafe { GetWindowTextW(hwnd, &mut buffer) }.max(0) as usize;
    String::from_utf16_lossy(&buffer[..len])
}

pub(crate) fn class(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    let len = unsafe { GetClassNameW(hwnd, &mut buffer) }.max(0) as usize;
    String::from_utf16_lossy(&buffer[..len])
}

/// The process a window belongs to; 0 when it is gone.
pub fn pid_of(id: WindowId) -> u32 {
    pid(id.hwnd())
}

pub(crate) fn pid(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

/// The executable name without extension, e.g. `Code`; empty when Windows does not say.
fn exe_stem(pid: u32) -> String {
    let Some(path) = exe_path(pid) else { return String::new() };
    Path::new(&path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The full path of a process's executable, e.g. `C:\Program Files\Microsoft VS Code\Code.exe`.
pub(crate) fn exe_path(pid: u32) -> Option<String> {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    // SAFETY: OpenProcess succeeded, so the handle is open and owned here.
    let process: Owned<HANDLE> = unsafe { Owned::new(process) };
    let mut buffer = [0u16; 1024];
    let mut len = buffer.len() as u32;
    unsafe { QueryFullProcessImageNameW(*process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len) }.ok()?;
    Some(String::from_utf16_lossy(&buffer[..len as usize]))
}

/// The app's executable name. Store apps live inside an ApplicationFrameHost window; their own process owns the
/// CoreWindow within it.
fn app_name(hwnd: HWND) -> String {
    let stem = exe_stem(pid(hwnd));
    if stem.eq_ignore_ascii_case("ApplicationFrameHost")
        && let Ok(core) = unsafe { FindWindowExW(Some(hwnd), None, w!("Windows.UI.Core.CoreWindow"), None) }
    {
        let inner = exe_stem(pid(core));
        if !inner.is_empty() {
            return inner;
        }
    }
    stem
}

fn icon(hwnd: HWND) -> Option<IconRef> {
    icon_in_order(hwnd, false)
}

/// The window's icon, the large one (32 px at 100%) first when `large`, for taskbar buttons that show it bigger.
pub(crate) fn icon_in_order(hwnd: HWND, large: bool) -> Option<IconRef> {
    let (sizes, classes) = if large {
        ([ICON_BIG, ICON_SMALL2, ICON_SMALL], [GCLP_HICON, GCLP_HICONSM])
    } else {
        ([ICON_SMALL2, ICON_SMALL, ICON_BIG], [GCLP_HICONSM, GCLP_HICON])
    };
    for size in sizes {
        let mut icon = 0usize;
        let answered = unsafe {
            SendMessageTimeoutW(
                hwnd,
                WM_GETICON,
                WPARAM(size as usize),
                LPARAM(0),
                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                ICON_TIMEOUT_MS,
                Some(&mut icon),
            )
        };
        if answered.0 == 0 {
            // Hung or timed out: asking again for another size would only wait again.
            break;
        }
        if icon != 0 {
            return Some(IconRef::borrowed(icon as isize));
        }
    }
    classes
        .into_iter()
        .map(|index| unsafe { GetClassLongPtrW(hwnd, index) })
        .find(|&icon| icon != 0)
        .map(|icon| IconRef::borrowed(icon as isize))
}

/// Window classes of the desktop, taskbars and shell pop-ups, which never count as the app in front.
pub(crate) const SHELL_CLASSES: &[&str] = &[
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "NotifyIconOverflowWindow",
    "TopLevelWindowForOverflowXamlIsland",
    "XamlExplorerHostIslandWindow",
    "ForegroundStaging",
    "MultitaskingViewFrame",
    "TaskSwitcherWnd",
];

/// Shell programs whose windows (Start, Search, notification centre, lock screen) never count as the app in front.
pub(crate) const SHELL_PROGRAMS: &[&str] =
    &["StartMenuExperienceHost", "SearchHost", "SearchApp", "ShellExperienceHost", "LockApp", "ShellHost"];

/// The app window a foreground window belongs to: its root owner, when that is an app window of another process.
fn app_window_of(hwnd: HWND) -> Option<HWND> {
    if hwnd.is_invalid() {
        return None;
    }
    let root = unsafe { GetAncestor(hwnd, GA_ROOTOWNER) };
    let root = if root.is_invalid() { hwnd } else { root };
    if !unsafe { IsWindow(Some(root)) }.as_bool() || !unsafe { IsWindowVisible(root) }.as_bool() {
        return None;
    }
    let style = ex_style(root);
    if style & WS_EX_TOOLWINDOW.0 != 0 && style & WS_EX_APPWINDOW.0 == 0 {
        return None;
    }
    (pid(root) != unsafe { GetCurrentProcessId() } && !is_shell(root, &class(root))).then_some(root)
}

/// Whether a window with class `class` is part of Windows itself: the desktop, a taskbar, Start, Search and the like.
pub(crate) fn is_shell(hwnd: HWND, class: &str) -> bool {
    SHELL_CLASSES.contains(&class) || {
        let exe = exe_stem(pid(hwnd));
        SHELL_PROGRAMS.iter().any(|p| p.eq_ignore_ascii_case(&exe))
    }
}

type TrackerCallback = Box<dyn FnMut(Option<WindowId>)>;

/// The app window being followed, with the hooks on its thread for its title, size and end.
struct Tracked {
    hwnd: HWND,
    zoomed: bool,
    hooks: Vec<HWINEVENTHOOK>,
}

impl Tracked {
    fn follow(hwnd: HWND) -> Self {
        let mut pid = 0;
        let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        let hooks =
            [EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_DESTROY, EVENT_SYSTEM_MINIMIZESTART]
                .into_iter()
                .map(|event| unsafe {
                    SetWinEventHook(event, event, None, Some(on_tracker_event), pid, thread, WINEVENT_OUTOFCONTEXT)
                })
                .filter(|hook| !hook.is_invalid())
                .collect();
        Self { hwnd, zoomed: unsafe { IsZoomed(hwnd) }.as_bool(), hooks }
    }
}

impl Drop for Tracked {
    fn drop(&mut self) {
        for hook in self.hooks.drain(..) {
            let _ = unsafe { UnhookWinEvent(hook) };
        }
    }
}

thread_local! {
    static TRACKER_CALLBACK: RefCell<Option<TrackerCallback>> = const { RefCell::new(None) };
    static TRACKED: RefCell<Option<Tracked>> = const { RefCell::new(None) };
    /// Hears when the window in front, which came there before it was visible, shows.
    static AWAITED: RefCell<Option<ShowHook>> = const { RefCell::new(None) };
}

struct ShowHook(HWINEVENTHOOK);

impl ShowHook {
    fn on(hwnd: HWND) -> Self {
        let mut pid = 0;
        let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        let (event, flags) = (EVENT_OBJECT_SHOW, WINEVENT_OUTOFCONTEXT);
        Self(unsafe { SetWinEventHook(event, event, None, Some(on_tracker_event), pid, thread, flags) })
    }
}

impl Drop for ShowHook {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWinEvent(self.0) };
    }
}

/// `hwnd` is in front now. Dialogs and other apps' first windows often come there before they are visible; those count
/// once they show.
fn came_to_front(hwnd: HWND) {
    AWAITED.set(None);
    if !hwnd.is_invalid() && !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        // Before the check below, so a window that shows in between is not missed.
        AWAITED.set(Some(ShowHook::on(hwnd)));
    }
    let Some(app) = app_window_of(hwnd) else { return };
    AWAITED.set(None);
    if TRACKED.with_borrow(|t| t.as_ref().map(|t| t.hwnd)) != Some(app) {
        // Replacing the old window's state removes its hooks.
        TRACKED.set(Some(Tracked::follow(app)));
    }
    report(Some(WindowId::from_hwnd(app)));
}

/// Follows the app window in front, for the Window Bit. Calls back on this thread with the window at start, when
/// another app window comes to the front, and when its title or maximised state changes; with None when it closes
/// or is minimised. Mochi's own windows, the desktop, taskbars, Start and other shell windows are passed over, so
/// the last app window stays. Needs this thread's message loop; one per thread.
pub struct ForegroundTracker(HWINEVENTHOOK);

impl ForegroundTracker {
    pub fn start(callback: impl FnMut(Option<WindowId>) + 'static) -> Self {
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        let hook = unsafe {
            SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_tracker_event), 0, 0, flags)
        };
        // With something other than an app in front (the desktop, the Bar), the frontmost app window counts.
        let front = app_window_of(unsafe { GetForegroundWindow() })
            .or_else(|| app_windows().into_iter().find_map(|w| app_window_of(w.id.hwnd())));
        TRACKED.set(front.map(Tracked::follow));
        TRACKER_CALLBACK.set(Some(Box::new(callback)));
        report(front.map(WindowId::from_hwnd));
        Self(hook)
    }
}

impl Drop for ForegroundTracker {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWinEvent(self.0) };
        AWAITED.set(None);
        TRACKED.set(None);
        TRACKER_CALLBACK.set(None);
    }
}

fn report(window: Option<WindowId>) {
    let Some(mut callback) = TRACKER_CALLBACK.take() else { return };
    callback(window);
    TRACKER_CALLBACK.with_borrow_mut(|slot| {
        slot.get_or_insert(callback);
    });
}

unsafe extern "system" fn on_tracker_event(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if event == EVENT_SYSTEM_FOREGROUND {
        came_to_front(hwnd);
        return;
    }
    // The other events come from the tracked or awaited window's thread; only the window itself matters.
    if object != OBJID_WINDOW.0 || child != CHILDID_SELF as i32 {
        return;
    }
    if event == EVENT_OBJECT_SHOW {
        if hwnd == unsafe { GetForegroundWindow() } {
            came_to_front(hwnd);
        }
        return;
    }
    let tracked = TRACKED.with_borrow(|t| t.as_ref().map(|t| (t.hwnd, t.zoomed)));
    let Some((tracked, zoomed)) = tracked.filter(|(tracked, _)| *tracked == hwnd) else { return };
    match event {
        EVENT_OBJECT_NAMECHANGE => report(Some(WindowId::from_hwnd(hwnd))),
        EVENT_OBJECT_LOCATIONCHANGE => {
            let now = unsafe { IsZoomed(tracked) }.as_bool();
            if now != zoomed {
                TRACKED.with_borrow_mut(|t| t.iter_mut().for_each(|t| t.zoomed = now));
                report(Some(WindowId::from_hwnd(hwnd)));
            }
        }
        EVENT_OBJECT_DESTROY | EVENT_SYSTEM_MINIMIZESTART => {
            TRACKED.set(None);
            report(None);
        }
        _ => {}
    }
}
