//! Posing as the taskbar: a hidden window of class `Shell_TrayWnd` kept above Explorer's, so the notification icons
//! (`Shell_NotifyIcon`) and taskbar button updates (`ITaskbarList3`) apps send reach Mochi. Everything it receives
//! is also passed on to Explorer's taskbar, so Windows' own tray and taskbar stay complete.
//!
//! One window serves the whole process: the first `Taskband::acquire` creates it on a thread of its own, the last
//! holder dropping its `Taskband` destroys it and tells apps to add their icons again, to Explorer.
//!
//! Apps find the taskbar with `FindWindow("Shell_TrayWnd")`, which returns the first such window in Z order, so the
//! window is topmost and raised again whenever Explorer's gets above it (after `TaskbarCreated`, a change of the
//! window in front, and once a second while Explorer's taskbar exists). Messages sent while Explorer's was briefly
//! first reach only Explorer. A change to an icon Mochi never saw added is refused, as Windows does, so its app adds
//! it again with what clicks need (callback message, version). Icons missed for good, because their app adds them only
//! once, are read from Explorer's tray where it can be read (`classic_tray`); elsewhere apps are asked again while
//! the desktop starts, as those still starting miss the first time.
//!
//! `ITaskbarList3` reads the `TaskbandHWND` property of that window to find where to send button updates; Mochi's
//! points at a child window of its own. Mochi's window carries the `MochiTaskband` property so every Mochi process
//! can tell it from Explorer's (`explorer_tray`).

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mochi_core::events::{IconRef, ProgressState};
use windows::Win32::Foundation::{HANDLE, HMODULE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Shell::{
    ABM_GETTASKBARPOS, ABM_QUERYPOS, ABM_SETPOS, SHAllocShared, SHFreeShared, SHLockShared, SHUnlockShared,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    EVENT_OBJECT_REORDER, EVENT_SYSTEM_FOREGROUND, FindWindowExW, FindWindowW, GetDesktopWindow, GetMessageW, GetPropW,
    GetWindowThreadProcessId, HWND_BROADCAST, HWND_TOPMOST, IsWindow, KillTimer, MSG, MSGFLT_ALLOW, PostMessageW,
    PostThreadMessageW, RegisterClassExW, RegisterWindowMessageW, RemovePropW, SMTO_ABORTIFHUNG, SMTO_BLOCK,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SendMessageTimeoutW, SendNotifyMessageW, SetPropW, SetTimer, SetWindowPos,
    TranslateMessage, WINEVENT_OUTOFCONTEXT, WM_APP, WM_CLOSE, WM_COMMAND, WM_COPYDATA, WM_QUIT, WM_TIMER, WM_USER,
    WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use crate::tray::IconAction;
use crate::{classic_tray, icons, tray, window};

/// What apps sent to the taskbar.
#[derive(Debug)]
pub enum TaskbandNews {
    /// A notification area icon was added, changed, removed or given a version.
    Icon(crate::tray::IconMessage),
    /// `ITaskbarList3::SetProgressState`; None for `TBPF_NOPROGRESS`.
    ProgressState { window: isize, state: Option<ProgressState> },
    /// `ITaskbarList3::SetProgressValue`, 0 to 1.
    ProgressValue { window: isize, value: f32 },
    /// `ITaskbarList3::SetOverlayIcon`: a copy Mochi owns (destroy it with `icons::destroy` when replaced), or None
    /// when the overlay was removed.
    Overlay { window: isize, icon: Option<IconRef> },
    /// The overlay's description, for screen readers and tooltips.
    OverlayText { window: isize, text: String },
    /// Explorer started again (it broadcast `TaskbarCreated`): Mochi's window is back on top and apps were asked to
    /// add their icons again. Icons received before may be gone.
    ExplorerRestarted,
}

const TRAY_CLASS: PCWSTR = w!("Shell_TrayWnd");
const NOTIFY_CLASS: PCWSTR = w!("TrayNotifyWnd");
const TASKBAND_CLASS: PCWSTR = w!("MochiTaskband");
/// The property `ITaskbarList3` reads on the taskbar to find the window for button updates.
const TASKBAND_PROPERTY: PCWSTR = w!("TaskbandHWND");
/// The property that marks Mochi's taskbar window, in any process.
const MOCHI_PROPERTY: PCWSTR = w!("MochiTaskband");

/// `WM_COPYDATA` from `SHAppBarMessage`.
const APP_BAR_DATA: usize = 0;
/// `WM_COPYDATA` from `Shell_NotifyIcon`.
const NOTIFY_ICON_DATA: usize = 1;
/// `WM_COPYDATA` from `Shell_NotifyIconGetRect`, sent for the icon's size, then its corner. Explorer answers 0 or -1
/// when it does not show the icon.
const ICON_RECT_DATA: usize = 3;

/// `ITaskbarList3` messages to the taskband, as offsets from `WM_USER`.
const SET_PROGRESS_VALUE: u32 = 64;
const SET_PROGRESS_STATE: u32 = 65;
const SET_OVERLAY_ICON: u32 = 79;
const SET_OVERLAY_TEXT: u32 = 85;
/// Every `ITaskbarList` message, for the message filter when Mochi runs as administrator.
const TASKBAND_MESSAGES: [u32; 18] = [50, 60, 64, 65, 67, 68, 71, 72, 75, 76, 77, 78, 79, 80, 81, 85, 86, 87];
/// Registered messages (from `RegisterWindowMessage`) start here; they are broadcasts Explorer hears itself.
const REGISTERED: u32 = 0xC000;

const KEEP_TIMER: usize = 1;
const KEEP_MS: u32 = 1000;
/// Reads Explorer's tray once it has taken what came while its window was first.
const CATCH_UP_TIMER: usize = 2;
const CATCH_UP_MS: u32 = 500;
/// Looks for missing icons while the desktop starts: after each of these times.
const SETTLE_TIMER: usize = 3;
const SETTLE_MS: [u32; 2] = [20_000, 40_000];
/// Two programs that both want to be first must not raise themselves in turn without a pause.
const RAISE_PAUSE: Duration = Duration::from_millis(100);
/// Posted to the taskband thread when a holder joins it later, having seen none of the icons.
const JOINED: u32 = WM_APP;
/// How long Explorer may take to answer what is passed on to it.
const FORWARD_MS: u32 = 1000;

type Holder = Arc<dyn Fn(TaskbandNews) + Send + Sync>;

struct Hub {
    next: u64,
    enabled: bool,
    band: Option<Band>,
}

static HUB: Mutex<Hub> = Mutex::new(Hub { next: 0, enabled: true, band: None });
/// Locked after `HUB` when both are needed; the taskband thread takes only this one.
static HOLDERS: Mutex<Vec<(u64, Holder)>> = Mutex::new(Vec::new());
/// The icons added since the window was made or the last holder joined. Changes to others are refused.
static KNOWN: Mutex<Vec<IconName>> = Mutex::new(Vec::new());
/// Tests never ask the desktop's apps to add their icons again.
static BROADCAST: AtomicBool = AtomicBool::new(!cfg!(test));
/// Tests that create the real taskbar window take turns.
#[cfg(test)]
static TEST_LOCK: Mutex<()> = Mutex::new(());

/// What names an icon: its GUID, else its window and id.
#[derive(PartialEq, Eq)]
enum IconName {
    Guid(String),
    Window(isize, u32),
}

/// Whether the taskbar accepts an icon message. False for a change to an icon it never saw added.
fn accept(known: &mut Vec<IconName>, message: &tray::IconMessage) -> bool {
    let name = match &message.guid {
        Some(guid) => IconName::Guid(guid.clone()),
        None => IconName::Window(message.owner, message.id),
    };
    let at = known.iter().position(|icon| *icon == name);
    match message.action {
        IconAction::Add => {
            if at.is_none() {
                known.push(name);
            }
            true
        }
        IconAction::Modify | IconAction::SetVersion => at.is_some(),
        IconAction::Delete => {
            if let Some(at) = at {
                known.swap_remove(at);
            }
            true
        }
        IconAction::SetFocus => true,
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// A hold on the taskbar window. Dropping the last one stops posing as the taskbar.
pub struct Taskband {
    id: u64,
}

impl Taskband {
    /// Starts receiving what apps send to the taskbar, creating the window if no one holds it yet. `news` runs on
    /// the taskband thread for every message, for every holder, and must return at once.
    pub fn acquire(news: impl Fn(TaskbandNews) + Send + Sync + 'static) -> crate::Result<Self> {
        let mut hub = lock(&HUB);
        let id = hub.next;
        hub.next += 1;
        lock(&HOLDERS).push((id, Arc::new(news)));
        // The new holder has seen none of the icons, so their next change must bring them whole.
        lock(&KNOWN).clear();
        if let Some(band) = &hub.band {
            let _ = unsafe { PostThreadMessageW(band.thread_id, JOINED, WPARAM(0), LPARAM(0)) };
        } else if hub.enabled {
            match Band::start() {
                Ok(band) => hub.band = Some(band),
                Err(error) => {
                    lock(&HOLDERS).retain(|(holder, _)| *holder != id);
                    return Err(error);
                }
            }
        }
        Ok(Self { id })
    }
}

impl Drop for Taskband {
    fn drop(&mut self) {
        let mut hub = lock(&HUB);
        let empty = {
            let mut holders = lock(&HOLDERS);
            holders.retain(|(holder, _)| *holder != self.id);
            holders.is_empty()
        };
        if empty && let Some(band) = hub.band.take() {
            band.stop();
        }
    }
}

/// Turns posing as the taskbar off (no window even while held, and apps go back to Explorer) or on again, for the
/// whole process.
pub fn set_enabled(on: bool) {
    let mut hub = lock(&HUB);
    hub.enabled = on;
    if !on {
        if let Some(band) = hub.band.take() {
            band.stop();
        }
    } else if hub.band.is_none() && !lock(&HOLDERS).is_empty() {
        match Band::start() {
            Ok(band) => hub.band = Some(band),
            Err(error) => eprintln!("mochi: cannot pose as the taskbar: {error}"),
        }
    }
}

/// Explorer's taskbar window: the first `Shell_TrayWnd` that is not Mochi's (in any Mochi process).
pub(crate) fn explorer_tray() -> Option<HWND> {
    let mut after = None;
    loop {
        let found = unsafe { FindWindowExW(None, after, TRAY_CLASS, PCWSTR::null()) }.ok()?;
        if unsafe { GetPropW(found, MOCHI_PROPERTY) }.is_invalid() {
            return Some(found);
        }
        after = Some(found);
    }
}

fn failed(message: &str) -> crate::Error {
    crate::Error::new(windows::core::HRESULT(0x8000_4005u32 as i32), message)
}

/// The taskband thread.
struct Band {
    thread: JoinHandle<()>,
    thread_id: u32,
}

impl Band {
    fn start() -> crate::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("mochi-taskband".into())
            .spawn(move || run(&tx))
            .map_err(|_| failed("no thread for the taskband"))?;
        match rx.recv() {
            Ok(Ok(thread_id)) => Ok(Self { thread, thread_id }),
            Ok(Err(error)) => {
                let _ = thread.join();
                Err(error)
            }
            Err(_) => {
                let _ = thread.join();
                Err(failed("the taskband thread ended"))
            }
        }
    }

    fn stop(self) {
        window::quit_thread(self.thread_id);
        let _ = self.thread.join();
    }
}

thread_local! {
    /// Mochi's `Shell_TrayWnd`, its taskband child, and Explorer's taskbar as last found.
    static TRAY: Cell<HWND> = Cell::new(HWND::default());
    static TASKBAND: Cell<HWND> = Cell::new(HWND::default());
    static EXPLORER: Cell<HWND> = Cell::new(HWND::default());
    /// The id of `TaskbarCreated`.
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    /// Set while this thread broadcasts `TaskbarCreated`, so its own window does not take it for Explorer's.
    static BROADCASTING: Cell<bool> = const { Cell::new(false) };
    static KEEPING: Cell<bool> = const { Cell::new(false) };
    /// When Mochi's window was last raised.
    static RAISED: Cell<Option<Instant>> = const { Cell::new(None) };
    /// How many of `SETTLE_MS` have passed.
    static SETTLED: Cell<usize> = const { Cell::new(0) };
}

fn run(started: &mpsc::Sender<crate::Result<u32>>) {
    #[cfg(test)]
    alone::enter();
    lock(&KNOWN).clear();
    TASKBAR_CREATED.set(unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
    let tray = match create() {
        Ok(tray) => tray,
        Err(error) => {
            let _ = started.send(Err(error));
            return;
        }
    };
    let hooks = [EVENT_SYSTEM_FOREGROUND, EVENT_OBJECT_REORDER]
        .map(|event| unsafe { SetWinEventHook(event, event, None, Some(on_order), 0, 0, WINEVENT_OUTOFCONTEXT) });
    keep_on_top();
    let _ = started.send(Ok(window::current_thread_id()));
    broadcast();
    settle();

    let mut msg = MSG::default();
    loop {
        if unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
            if msg.hwnd.is_invalid() && msg.message == JOINED {
                broadcast();
                settle();
                continue;
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        } else if msg.message == WM_QUIT && !msg.hwnd.is_invalid() {
            // A `WM_QUIT` posted to the taskbar is someone asking Explorer to exit: it is Explorer's.
            if let Some(explorer) = explorer() {
                let _ = unsafe { PostMessageW(Some(explorer), WM_QUIT, msg.wParam, msg.lParam) };
            }
        } else {
            break;
        }
    }

    for hook in hooks.into_iter().filter(|hook| !hook.is_invalid()) {
        let _ = unsafe { UnhookWinEvent(hook) };
    }
    // Its timers go with the window.
    KEEPING.set(false);
    let _ = unsafe { RemovePropW(tray, TASKBAND_PROPERTY) };
    let _ = unsafe { RemovePropW(tray, MOCHI_PROPERTY) };
    TRAY.set(HWND::default());
    TASKBAND.set(HWND::default());
    let _ = unsafe { DestroyWindow(tray) };
    broadcast();
}

fn register_classes(instance: HMODULE) {
    for class in [TRAY_CLASS, NOTIFY_CLASS, TASKBAND_CLASS] {
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(band_proc),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        };
        // Fails harmlessly when an earlier taskband thread registered it.
        unsafe { RegisterClassExW(&class) };
    }
}

fn create() -> crate::Result<HWND> {
    let instance = unsafe { GetModuleHandleW(None) }?;
    register_classes(instance);
    let tray = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            TRAY_CLASS,
            w!(""),
            WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }?;
    let child = |class| unsafe {
        CreateWindowExW(
            Default::default(),
            class,
            w!(""),
            WS_CHILD,
            0,
            0,
            0,
            0,
            Some(tray),
            None,
            Some(instance.into()),
            None,
        )
    };
    // Some apps look for the notification area inside the taskbar.
    let _ = child(NOTIFY_CLASS);
    let taskband = match child(TASKBAND_CLASS) {
        Ok(taskband) => taskband,
        Err(error) => {
            let _ = unsafe { DestroyWindow(tray) };
            return Err(error);
        }
    };
    unsafe {
        SetPropW(tray, MOCHI_PROPERTY, Some(HANDLE(1 as _)))?;
        SetPropW(tray, TASKBAND_PROPERTY, Some(HANDLE(taskband.0)))?;
    }
    // Apps of every level must reach the taskbar when Mochi runs as administrator.
    let allow = |window, message| {
        let _ = unsafe { ChangeWindowMessageFilterEx(window, message, MSGFLT_ALLOW, None) };
    };
    allow(tray, WM_COPYDATA);
    allow(tray, TASKBAR_CREATED.get());
    for message in TASKBAND_MESSAGES {
        allow(taskband, WM_USER + message);
    }
    TRAY.set(tray);
    TASKBAND.set(taskband);
    Ok(tray)
}

/// Asks every app to add its icons again, to whichever taskbar is first now.
fn broadcast() {
    if !BROADCAST.load(Ordering::Relaxed) {
        return;
    }
    BROADCASTING.set(true);
    let _ = unsafe { SendNotifyMessageW(HWND_BROADCAST, TASKBAR_CREATED.get(), WPARAM(0), LPARAM(0)) };
    BROADCASTING.set(false);
}

/// Explorer's taskbar, found again when the one known has gone.
fn explorer() -> Option<HWND> {
    let known = EXPLORER.get();
    if !known.is_invalid() && unsafe { IsWindow(Some(known)) }.as_bool() {
        return Some(known);
    }
    let found = explorer_tray();
    EXPLORER.set(found.unwrap_or_default());
    found
}

/// Raises Mochi's window when another `Shell_TrayWnd` is first; keeps checking once a second while Explorer's
/// taskbar exists. True when Mochi's window was not first; what apps sent meanwhile is then looked for.
fn keep_on_top() -> bool {
    let tray = TRAY.get();
    if tray.is_invalid() {
        return false;
    }
    let first = unsafe { FindWindowW(TRAY_CLASS, PCWSTR::null()) }.ok();
    let lost = first != Some(tray);
    if lost {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        let _ = unsafe { SetWindowPos(tray, Some(HWND_TOPMOST), 0, 0, 0, 0, flags) };
        RAISED.set(Some(Instant::now()));
        unsafe { SetTimer(Some(tray), CATCH_UP_TIMER, CATCH_UP_MS, None) };
    }
    let needed = explorer().is_some();
    if needed != KEEPING.get() {
        KEEPING.set(needed);
        if needed {
            unsafe { SetTimer(Some(tray), KEEP_TIMER, KEEP_MS, None) };
        } else {
            let _ = unsafe { KillTimer(Some(tray), KEEP_TIMER) };
        }
    }
    lost
}

/// Explorer raises its taskbar when it comes to the front, and at other times; the order of top windows is the
/// desktop's.
unsafe extern "system" fn on_order(_: HWINEVENTHOOK, event: u32, hwnd: HWND, _: i32, _: i32, _: u32, _: u32) {
    if event == EVENT_OBJECT_REORDER
        && (hwnd != unsafe { GetDesktopWindow() } || RAISED.get().is_some_and(|at| at.elapsed() < RAISE_PAUSE))
    {
        return;
    }
    keep_on_top();
}

/// Looks for missing icons now, and again while the desktop starts.
fn settle() {
    SETTLED.set(0);
    unsafe { SetTimer(Some(TRAY.get()), SETTLE_TIMER, SETTLE_MS[0], None) };
    catch_up();
}

fn settle_again() {
    // Where Explorer's tray cannot be read, only the apps know.
    if !catch_up() {
        broadcast();
    }
    let passed = SETTLED.get() + 1;
    SETTLED.set(passed);
    match SETTLE_MS.get(passed) {
        Some(&ms) => unsafe {
            SetTimer(Some(TRAY.get()), SETTLE_TIMER, ms, None);
        },
        None => {
            let _ = unsafe { KillTimer(Some(TRAY.get()), SETTLE_TIMER) };
        }
    }
}

/// Hands on the icons Explorer's tray has and Mochi was not sent. False when that tray cannot be read.
fn catch_up() -> bool {
    let Some(icons) = explorer().and_then(classic_tray::icons) else { return false };
    for icon in icons {
        let known = {
            let mut known = lock(&KNOWN);
            let before = known.len();
            accept(&mut known, &icon);
            known.len() == before
        };
        if !known {
            fan_out(|| TaskbandNews::Icon(icon.owned_copy()));
        }
    }
    true
}

/// Hands each holder its own news.
fn fan_out(news: impl Fn() -> TaskbandNews) {
    for (_, holder) in lock(&HOLDERS).iter() {
        holder(news());
    }
}

/// Passes a message on to `to` (Explorer's), returning its answer; None when there is nowhere to send it or
/// Explorer did not answer in time.
fn forward(to: Option<HWND>, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    let to = to?;
    let mut result = 0usize;
    let flags = SMTO_ABORTIFHUNG | SMTO_BLOCK;
    let sent = unsafe { SendMessageTimeoutW(to, message, wparam, lparam, flags, FORWARD_MS, Some(&mut result)) };
    (sent.0 != 0).then_some(LRESULT(result as isize))
}

unsafe extern "system" fn band_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let tray = TRAY.get();
    if hwnd == tray && !tray.is_invalid() {
        if message == WM_COPYDATA {
            return copy_data(wparam, lparam);
        }
        if message == TASKBAR_CREATED.get() {
            if !BROADCASTING.get() {
                explorer_restarted();
            }
            return LRESULT(0);
        }
        if message == WM_TIMER && wparam.0 == KEEP_TIMER {
            keep_on_top();
            return LRESULT(0);
        }
        if message == WM_TIMER && wparam.0 == CATCH_UP_TIMER {
            let _ = unsafe { KillTimer(Some(tray), CATCH_UP_TIMER) };
            catch_up();
            return LRESULT(0);
        }
        if message == WM_TIMER && wparam.0 == SETTLE_TIMER {
            settle_again();
            return LRESULT(0);
        }
        // Explorer's own commands to its taskbar (show the desktop, exit, …) stay Explorer's.
        if message == WM_COMMAND || message == WM_CLOSE || (WM_USER..REGISTERED).contains(&message) {
            return forward(explorer(), message, wparam, lparam).unwrap_or_default();
        }
    } else if hwnd == TASKBAND.get() && !hwnd.is_invalid() && (WM_USER..REGISTERED).contains(&message) {
        return taskband_message(message, wparam, lparam);
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

fn copy_data(wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: the lParam of WM_COPYDATA is a COPYDATASTRUCT that lives until this message returns.
    let copy = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
    let data: &[u8] = if copy.lpData.is_null() || copy.cbData == 0 {
        &[]
    } else {
        // SAFETY: lpData points to cbData bytes for the length of the message.
        unsafe { std::slice::from_raw_parts(copy.lpData as *const u8, copy.cbData as usize) }
    };
    if copy.dwData == NOTIFY_ICON_DATA
        && let Some(message) = tray::parse(data)
    {
        // Tests keep their own icons from Explorer's tray.
        if !(cfg!(test) && is_own(message.owner)) {
            forward(explorer(), WM_COPYDATA, wparam, lparam);
        }
        let accepted = accept(&mut lock(&KNOWN), &message);
        fan_out(|| TaskbandNews::Icon(message.owned_copy()));
        return LRESULT(accepted.into());
    }
    if copy.dwData == APP_BAR_DATA
        && is_own(wparam.0 as isize)
        && let Some(answer) = own_app_bar(data, wparam)
    {
        return answer;
    }
    // Other app bars, icon positions and anything else are Explorer's to answer.
    let answer = forward(explorer(), WM_COPYDATA, wparam, lparam).unwrap_or_default();
    if copy.dwData == ICON_RECT_DATA && matches!(answer.0 as i32, 0 | -1) {
        return LRESULT(tray::locate(data).unwrap_or_default());
    }
    answer
}

/// Passes on what a Bar of this process sends with a rectangle in it. `SHAppBarMessage` puts that in memory shared with
/// the taskbar's process; as that is this one, it is only a pointer here. Explorer cannot read it, yet answers that all is
/// well, and gives the Bar no space. So Explorer gets a block of its own, and what it writes there is copied back.
/// None when there is no such block, or it cannot be shared.
fn own_app_bar(data: &[u8], wparam: WPARAM) -> Option<LRESULT> {
    /// Offsets in the data, and its size: an `APPBARDATA` of 40 bytes, the message, then the block and its process.
    const MESSAGE: usize = 40;
    const BLOCK: usize = 48;
    const PROCESS: usize = 56;
    const SIZE: usize = 64;
    let mut data: [u8; SIZE] = data.try_into().ok()?;
    let message = u32::from_le_bytes(data[MESSAGE..MESSAGE + 4].try_into().ok()?);
    let block = usize::from_le_bytes(data[BLOCK..PROCESS].try_into().ok()?);
    if !matches!(message, ABM_QUERYPOS | ABM_SETPOS | ABM_GETTASKBARPOS) || block == 0 {
        return None;
    }
    let to = explorer()?;
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(to, Some(&mut pid)) };
    let own = unsafe { SHLockShared(HANDLE(block as *mut _), GetCurrentProcessId()) };
    if own.is_null() {
        return None;
    }
    let shared = unsafe { SHAllocShared(Some(own), MESSAGE as u32, pid) };
    let mut answer = None;
    if !shared.is_invalid() {
        data[BLOCK..PROCESS].copy_from_slice(&(shared.0 as usize).to_le_bytes());
        data[PROCESS..PROCESS + 4].copy_from_slice(&pid.to_le_bytes());
        let copy = COPYDATASTRUCT { dwData: APP_BAR_DATA, cbData: SIZE as u32, lpData: data.as_mut_ptr().cast() };
        answer = forward(Some(to), WM_COPYDATA, wparam, LPARAM(&raw const copy as isize));
        let theirs = unsafe { SHLockShared(shared, pid) };
        if !theirs.is_null() {
            // SAFETY: both blocks hold the 40 bytes of an APPBARDATA, and stay locked until after the copy.
            unsafe { std::ptr::copy_nonoverlapping(theirs.cast::<u8>(), own.cast::<u8>(), MESSAGE) };
            let _ = unsafe { SHUnlockShared(theirs) };
        }
        let _ = unsafe { SHFreeShared(shared, pid) };
    }
    let _ = unsafe { SHUnlockShared(own) };
    answer
}

fn is_own(window: isize) -> bool {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(HWND(window as *mut _), Some(&mut pid)) };
    pid == unsafe { GetCurrentProcessId() }
}

fn taskband_message(message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let window = wparam.0 as isize;
    match message - WM_USER {
        SET_PROGRESS_VALUE => {
            let value = progress_value(lparam.0);
            fan_out(|| TaskbandNews::ProgressValue { window, value });
        }
        SET_PROGRESS_STATE => {
            let state = progress_state(lparam.0);
            fan_out(|| TaskbandNews::ProgressState { window, state });
        }
        SET_OVERLAY_ICON => fan_out(|| TaskbandNews::Overlay { window, icon: icons::copy(lparam.0) }),
        SET_OVERLAY_TEXT => {
            let text = overlay_text(window, lparam);
            fan_out(|| TaskbandNews::OverlayText { window, text: text.clone() });
        }
        _ => {}
    }
    let explorer_taskband = explorer()
        .map(|explorer| unsafe { GetPropW(explorer, TASKBAND_PROPERTY) })
        .filter(|handle| !handle.is_invalid())
        .map(|handle| HWND(handle.0));
    forward(explorer_taskband, message, wparam, lparam).unwrap_or_default()
}

/// `SetProgressValue`'s lParam: the completed part scaled to `PROGRESS_FULL` (measured: 50 of 100 arrives as
/// 0x7FFF). Value and state are posted; the overlay icon and text are sent, so their handles are still valid here.
fn progress_value(lparam: isize) -> f32 {
    (lparam as f32 / PROGRESS_FULL).clamp(0.0, 1.0)
}

const PROGRESS_FULL: f32 = 0xFFFE as f32;

fn progress_state(lparam: isize) -> Option<ProgressState> {
    match lparam {
        1 => Some(ProgressState::Indeterminate),
        2 => Some(ProgressState::Normal),
        4 => Some(ProgressState::Error),
        8 => Some(ProgressState::Paused),
        _ => None,
    }
}

/// The overlay description: `SHAllocShared` memory valid in the app's process (in this one, the handle is a plain
/// pointer `SHLockShared` understands), freed by the app once the message returns.
fn overlay_text(window: isize, lparam: LPARAM) -> String {
    if lparam.0 == 0 {
        return String::new();
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(HWND(window as *mut _), Some(&mut pid)) };
    let view = unsafe { SHLockShared(HANDLE(lparam.0 as *mut _), pid) };
    if view.is_null() {
        return String::new();
    }
    // SAFETY: the shared block holds a NUL-terminated string; the read stops at its end (the view is at least a
    // page, and the description is at most MAX_PATH characters).
    let text = unsafe {
        let start = view.cast::<u16>();
        let len = (0..260).take_while(|&i| *start.add(i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(start, len))
    };
    let _ = unsafe { SHUnlockShared(view) };
    text
}

fn explorer_restarted() {
    EXPLORER.set(HWND::default());
    // The new Explorer has no icons either: apps must add theirs, not change them.
    lock(&KNOWN).clear();
    // Apps that heard Explorer's broadcast before Mochi raised its window gave their icons to Explorer.
    if keep_on_top() {
        broadcast();
    }
    fan_out(|| TaskbandNews::ExplorerRestarted);
    settle();
}

/// A desktop of the tests' own, where no other taskbar is. Apps look for the taskbar on their own desktop only; on the
/// user's, a running Mochi and Explorer keep raising theirs above the tests' and would get their messages.
#[cfg(test)]
pub(crate) mod alone {
    use super::*;
    use std::sync::atomic::AtomicIsize;
    use windows::Win32::Foundation::GENERIC_ALL;
    use windows::Win32::System::StationsAndDesktops::{
        CloseDesktop, CreateDesktopW, DESKTOP_CONTROL_FLAGS, HDESK, SetThreadDesktop,
    };
    use windows::core::HSTRING;

    /// Tells a test's helper process the desktop's name.
    const NAME: &str = "MOCHI_TEST_DESKTOP";
    /// The desktop in use, for the taskband thread; 0 for the user's.
    static DESKTOP: AtomicIsize = AtomicIsize::new(0);

    /// Creates the desktop, or opens it when it is there.
    fn open(name: &str) -> HDESK {
        let flags = DESKTOP_CONTROL_FLAGS(0);
        unsafe { CreateDesktopW(&HSTRING::from(name), PCWSTR::null(), None, flags, GENERIC_ALL.0, None) }
            .expect("a desktop")
    }

    /// Moves this thread, which has no windows yet, to the tests' desktop when one is in use.
    pub(super) fn enter() {
        let desktop = DESKTOP.load(Ordering::SeqCst);
        if desktop != 0 {
            unsafe { SetThreadDesktop(HDESK(desktop as *mut _)) }.expect("the thread moves to the tests' desktop");
        }
    }

    fn name() -> String {
        format!("MochiTest{}", std::process::id())
    }

    /// Runs `test` on the desktop, in turn with the other tests of the taskbar.
    pub(crate) fn run(test: impl FnOnce() + Send) {
        let _serial = lock(&TEST_LOCK);
        let desktop = open(&name());
        DESKTOP.store(desktop.0 as isize, Ordering::SeqCst);
        let body = || {
            enter();
            test();
        };
        let result = std::thread::scope(|scope| scope.spawn(body).join());
        // A test that failed with the taskband off must not fail the ones after it.
        set_enabled(true);
        DESKTOP.store(0, Ordering::SeqCst);
        let _ = unsafe { CloseDesktop(desktop) };
        if let Err(panic) = result {
            std::panic::resume_unwind(panic);
        }
    }

    /// Runs the ignored test `helper` in a process of its own, on this desktop.
    pub(super) fn run_helper(helper: &str) -> bool {
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command.args(["--ignored", "--exact", helper, "--nocapture"]).env(NAME, name()).status().unwrap().success()
    }

    /// Moves this thread of a helper process to the desktop of the test that started it.
    pub(super) fn enter_as_helper() {
        let desktop = open(&std::env::var(NAME).expect("started by a test"));
        unsafe { SetThreadDesktop(desktop) }.expect("the helper moves to the tests' desktop");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Shell::{ITaskbarList3, TBPF_PAUSED, TaskbarList};
    use windows::Win32::UI::WindowsAndMessaging::{IDI_APPLICATION, LoadIconW, WINDOW_EX_STYLE, WS_OVERLAPPED};

    fn first_tray() -> Option<HWND> {
        unsafe { FindWindowW(TRAY_CLASS, PCWSTR::null()) }.ok()
    }

    fn is_mochis(window: HWND) -> bool {
        !unsafe { GetPropW(window, MOCHI_PROPERTY) }.is_invalid()
    }

    #[test]
    fn is_the_first_taskbar_while_held_and_on() {
        alone::run(|| {
            // Stands in for Explorer's.
            let instance = unsafe { GetModuleHandleW(None) }.unwrap();
            register_classes(instance);
            let instance = Some(instance.into());
            let explorer = unsafe {
                CreateWindowExW(WS_EX_TOPMOST, TRAY_CLASS, w!(""), WS_POPUP, 0, 0, 0, 0, None, None, instance, None)
            }
            .unwrap();
            assert_eq!(first_tray(), Some(explorer), "no other taskbar here");

            let band = Taskband::acquire(|_| {}).expect("the taskband");
            let first = first_tray().expect("a taskbar window");
            assert!(first != explorer && is_mochis(first), "Mochi's window is the one apps find");
            assert_eq!(explorer_tray(), Some(explorer), "Explorer's is still found as Explorer's");

            let second = Taskband::acquire(|_| {}).expect("a second hold");
            drop(band);
            assert_eq!(first_tray(), Some(first), "one holder left keeps the window");

            set_enabled(false);
            assert_eq!(first_tray(), Some(explorer), "off means no window");
            set_enabled(true);
            assert!(first_tray().is_some_and(is_mochis), "on again with a holder makes a new one");
            drop(second);
            assert_eq!(first_tray(), Some(explorer));
            unsafe { DestroyWindow(explorer).unwrap() };
        });
    }

    thread_local! {
        /// The `TBBUTTON` data of the stand-in toolbar's buttons.
        static BUTTONS: std::cell::RefCell<Vec<Vec<u8>>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// Answers as the toolbar of a classic tray does.
    unsafe extern "system" fn toolbar_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        BUTTONS.with_borrow(|buttons| match message.wrapping_sub(WM_USER) {
            24 => LRESULT(buttons.len() as isize),
            23 => {
                let button = lparam.0 as *mut u64;
                // SAFETY: the reader gives a block of a TBBUTTON's 32 bytes; the third 8 are its data.
                unsafe { button.add(2).write(buttons[wparam.0].as_ptr() as u64) };
                LRESULT(1)
            }
            _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
        })
    }

    #[test]
    fn icons_only_explorer_has_are_found() {
        alone::run(|| {
            let instance = unsafe { GetModuleHandleW(None) }.unwrap();
            register_classes(instance);
            for (name, proc) in [(w!("SysPager"), band_proc as _), (w!("ToolbarWindow32"), toolbar_proc as _)] {
                let class = WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(proc),
                    hInstance: instance.into(),
                    lpszClassName: name,
                    ..Default::default()
                };
                assert_ne!(unsafe { RegisterClassExW(&class) }, 0);
            }
            let window = |class, style, parent| {
                let instance = Some(instance.into());
                unsafe {
                    CreateWindowExW(Default::default(), class, w!(""), style, 0, 0, 0, 0, parent, None, instance, None)
                }
                .unwrap()
            };
            let explorer = window(TRAY_CLASS, WS_POPUP, None);
            let area = window(NOTIFY_CLASS, WS_CHILD, Some(explorer));
            let pager = window(w!("SysPager"), WS_CHILD, Some(area));
            window(w!("ToolbarWindow32"), WS_CHILD, Some(pager));

            let icon = unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap().0 as usize as u32;
            let owner = explorer.0 as usize as u32;
            let mut record = vec![0u8; tray::RECORD];
            for (offset, value) in [(0, owner), (8, 7), (12, 0x8001), (20, 4), (24, icon)] {
                record[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            }
            record[568..572].copy_from_slice(&[b'H', 0, b'i', 0]);
            let mut gone = record.clone();
            gone[..4].copy_from_slice(&0x7FFF_FFF0u32.to_le_bytes());
            BUTTONS.set(vec![gone, record]);

            let (tx, rx) = mpsc::channel();
            let hold = move || {
                let tx = tx.clone();
                Taskband::acquire(move |news| {
                    if let TaskbandNews::Icon(icon) = news {
                        let _ = tx.send(icon);
                    }
                })
                .expect("the taskband")
            };
            // The stand-in's thread must answer while it waits.
            let next = |wait: Duration| {
                let until = Instant::now() + wait;
                loop {
                    let mut msg = MSG::default();
                    let flags = windows::Win32::UI::WindowsAndMessaging::PM_REMOVE;
                    let _ =
                        unsafe { windows::Win32::UI::WindowsAndMessaging::PeekMessageW(&mut msg, None, 0, 0, flags) };
                    match rx.recv_timeout(Duration::from_millis(5)) {
                        Ok(icon) => return Some(icon),
                        Err(_) if Instant::now() > until => return None,
                        Err(_) => {}
                    }
                }
            };
            let first = hold();
            let mut found = next(Duration::from_secs(5)).expect("the icon only Explorer has");
            assert_eq!((found.action, found.owner, found.id), (IconAction::Add, explorer.0 as isize, 7));
            assert_eq!((found.callback, found.version, found.tip.as_deref()), (Some(0x8001), Some(4), Some("Hi")));
            assert_eq!(found.guid, None);
            icons::destroy(found.take_icon().flatten().expect("a copy of its picture"));

            // One who joins later has seen none, so both get it once more; then it is known.
            let second = hold();
            assert!(next(Duration::from_secs(5)).is_some() && next(Duration::from_secs(5)).is_some());

            // Explorer's window comes to the front and an app adds an icon there.
            BUTTONS.with_borrow_mut(|buttons| buttons[1][8] = 8);
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            unsafe { SetWindowPos(first_tray().unwrap(), Some(explorer), 0, 0, 0, 0, flags) }.unwrap();
            assert_eq!(next(Duration::from_secs(5)).expect("the icon added meanwhile").id, 8);
            assert!(first_tray().is_some_and(is_mochis));

            drop((first, second));
            unsafe { DestroyWindow(explorer).unwrap() };
        });
    }

    #[test]
    fn a_bar_of_this_process_gets_its_space() {
        use crate::appbar::AppBar;
        use crate::monitors;
        use mochi_core::config::Edge;
        let _serial = lock(&TEST_LOCK);
        if explorer_tray().is_none() || monitors::all().is_empty() {
            return;
        }
        let band = Taskband::acquire(|_| {}).expect("the taskband");
        let spec = window::WindowSpec {
            title: "Mochi test bar",
            kind: window::WindowKind::Hidden,
            rect: mochi_core::geometry::Rect::default(),
        };
        let bar_window = window::Window::create(&spec, |_, _| {}).unwrap();
        // More than once: the first message can still reach Explorer by itself.
        for _ in 0..3 {
            let before = monitors::all().remove(0);
            let bar = AppBar::register(&bar_window).expect("Explorer lists it");
            let strip = bar.reserve(Edge::Bottom, before.rect, 12);
            std::thread::sleep(Duration::from_millis(400));
            let work = monitors::all().remove(0).work;
            assert!(!strip.overlaps(&work), "{strip:?} is kept free of {work:?}");
            drop(bar);
            std::thread::sleep(Duration::from_millis(400));
            assert_eq!(monitors::all().remove(0).work, before.work, "and given back");
        }
        bar_window.destroy();
        drop(band);
    }

    #[test]
    fn reads_taskbar_button_updates() {
        alone::run(button_updates);
    }

    fn button_updates() {
        let _com = crate::com::Com::init_single_threaded();
        let (tx, rx) = mpsc::channel();
        let band = Taskband::acquire(move |news| {
            let _ = tx.send(news);
        })
        .expect("the taskband");
        let window = unsafe {
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WS_OVERLAPPED, 0, 0, 0, 0, None, None, None, None)
        }
        .unwrap();
        let id = window.0 as isize;
        let next = || loop {
            let news = rx.recv_timeout(Duration::from_secs(5)).expect("news of the window");
            match &news {
                TaskbandNews::ProgressValue { window, .. }
                | TaskbandNews::ProgressState { window, .. }
                | TaskbandNews::Overlay { window, .. }
                | TaskbandNews::OverlayText { window, .. }
                    if *window == id =>
                {
                    return news;
                }
                _ => {}
            }
        };

        let list: ITaskbarList3 = unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER) }.unwrap();
        unsafe { list.HrInit() }.unwrap();
        unsafe { list.SetProgressValue(window, 50, 100) }.unwrap();
        match next() {
            TaskbandNews::ProgressValue { value, .. } => assert!((value - 0.5).abs() < 0.001, "{value}"),
            other => panic!("unexpected {other:?}"),
        }
        unsafe { list.SetProgressState(window, TBPF_PAUSED) }.unwrap();
        assert!(matches!(next(), TaskbandNews::ProgressState { state: Some(ProgressState::Paused), .. }));

        let shared = unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap();
        unsafe { list.SetOverlayIcon(window, shared, w!("Two new messages")) }.unwrap();
        let mut overlay = None;
        let mut text = None;
        while overlay.is_none() || text.is_none() {
            match next() {
                TaskbandNews::Overlay { icon, .. } => overlay = Some(icon.expect("a copy of the icon")),
                TaskbandNews::OverlayText { text: said, .. } => text = Some(said),
                other => panic!("unexpected {other:?}"),
            }
        }
        let overlay = overlay.unwrap();
        assert!(overlay.serial != 0 && overlay.handle != shared.0 as isize);
        icons::destroy(overlay);
        assert_eq!(text.as_deref(), Some("Two new messages"));

        unsafe { DestroyWindow(window).unwrap() };
        drop(band);
    }

    /// Run by `overlay_from_another_process` in a process of its own.
    #[test]
    #[ignore]
    fn overlay_helper() {
        alone::enter_as_helper();
        let _com = crate::com::Com::init_single_threaded();
        let window = unsafe {
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WS_OVERLAPPED, 0, 0, 0, 0, None, None, None, None)
        }
        .unwrap();
        let list: ITaskbarList3 = unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER) }.unwrap();
        unsafe { list.HrInit() }.unwrap();
        let shared = unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap();
        unsafe { list.SetOverlayIcon(window, shared, w!("From afar")) }.unwrap();
        unsafe { DestroyWindow(window).unwrap() };
    }

    #[test]
    fn overlay_from_another_process() {
        alone::run(|| {
            let (tx, rx) = mpsc::channel();
            let band = Taskband::acquire(move |news| {
                if let TaskbandNews::OverlayText { text, .. } = news {
                    let _ = tx.send(text);
                }
            })
            .unwrap();
            assert!(alone::run_helper("taskband::tests::overlay_helper"));
            assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "From afar");
            drop(band);
        });
    }
}
