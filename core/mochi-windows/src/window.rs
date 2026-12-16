//! Plain Win32 windows: creating them, the message loop, and the few window events surfaces react to.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Once;

use mochi_core::geometry::Rect;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    COLOR_WINDOW, GetMonitorInfoW, HBRUSH, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

const WM_WAKE: u32 = WM_APP + 1;
const CLASS_BARE: PCWSTR = w!("MochiWindow");
const CLASS_PLAIN: PCWSTR = w!("MochiPlainWindow");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowKind {
    /// Borderless, always on top, never takes focus, and drawn only through composition.
    Overlay,
    /// A normal captioned window with a plain background.
    Normal,
    /// Never shown; exists to receive timers and broadcasts such as TaskbarCreated.
    Hidden,
}

#[derive(Clone, Debug)]
pub struct WindowSpec<'a> {
    pub title: &'a str,
    pub kind: WindowKind,
    pub rect: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowEvent {
    LeftClick,
    RightClick,
    Key(u16),
    /// A `Waker` was used: another thread has something for this one.
    Wake,
    Timer(usize),
    DpiChanged {
        dpi: u32,
        suggested: Rect,
    },
    DisplayChanged,
    CloseRequested,
    Destroyed,
    /// A registered (system-wide) window message, such as the one Explorer sends when the taskbar is created.
    Broadcast(u32),
}

type Handler = Box<dyn FnMut(Window, WindowEvent)>;

struct Slot {
    handler: RefCell<Option<Handler>>,
    adopted: Cell<bool>,
}

/// A window owned by the thread that created it. Copyable; using it after the window is destroyed is harmless.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window(HWND);

/// Wakes a window's thread from any thread; the window receives `WindowEvent::Wake`.
#[derive(Clone, Copy, Debug)]
pub struct Waker(isize);

impl Waker {
    pub fn wake(&self) {
        // Fails only once the window is gone, when nobody is left to wake.
        let _ = unsafe { PostMessageW(Some(HWND(self.0 as _)), WM_WAKE, WPARAM(0), LPARAM(0)) };
    }
}

impl Window {
    /// Creates a hidden window; `handler` receives its events on this thread until it is destroyed.
    pub fn create(spec: &WindowSpec, handler: impl FnMut(Window, WindowEvent) + 'static) -> crate::Result<Self> {
        register_classes();
        let (class, style, ex_style) = match spec.kind {
            WindowKind::Overlay => {
                (CLASS_BARE, WS_POPUP, WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE)
            }
            WindowKind::Normal => (CLASS_PLAIN, WS_OVERLAPPEDWINDOW, WINDOW_EX_STYLE(0)),
            WindowKind::Hidden => (CLASS_BARE, WS_POPUP, WS_EX_TOOLWINDOW),
        };
        let slot = Rc::new(Slot { handler: RefCell::new(Some(Box::new(handler))), adopted: Cell::new(false) });
        let raw = Rc::into_raw(slot.clone());
        let r = spec.rect;
        let created = unsafe {
            CreateWindowExW(
                ex_style,
                class,
                &HSTRING::from(spec.title),
                style,
                r.x,
                r.y,
                r.width,
                r.height,
                None,
                None,
                GetModuleHandleW(None).ok().map(Into::into),
                Some(raw.cast()),
            )
        };
        if !slot.adopted.get() {
            // The window never took ownership (WM_NCCREATE did not run), so release its reference here.
            drop(unsafe { Rc::from_raw(raw) });
        }
        created.map(Window)
    }

    pub(crate) fn hwnd(&self) -> HWND {
        self.0
    }

    pub fn id(&self) -> crate::toplevel::WindowId {
        crate::toplevel::WindowId::from_hwnd(self.0)
    }

    pub fn waker(&self) -> Waker {
        Waker(self.0.0 as isize)
    }

    pub fn show(&self) {
        let cmd = if self.ex_style().contains(WS_EX_NOACTIVATE) { SW_SHOWNOACTIVATE } else { SW_SHOW };
        let _ = unsafe { ShowWindow(self.0, cmd) };
    }

    pub fn destroy(&self) {
        // Fails only if the window is already gone.
        let _ = unsafe { DestroyWindow(self.0) };
    }

    pub fn set_rect(&self, rect: Rect) -> crate::Result<()> {
        let flags = SWP_NOZORDER | SWP_NOACTIVATE;
        unsafe { SetWindowPos(self.0, None, rect.x, rect.y, rect.width, rect.height, flags) }
    }

    /// Width and height of the area inside the frame, in physical pixels.
    pub fn client_size(&self) -> (i32, i32) {
        let mut rect = RECT::default();
        let _ = unsafe { GetClientRect(self.0, &mut rect) };
        (rect.right - rect.left, rect.bottom - rect.top)
    }

    /// Dots per inch of the screen the window is on; 96 is 100%.
    pub fn dpi(&self) -> u32 {
        unsafe { GetDpiForWindow(self.0) }
    }

    /// The full bounds of the screen the window is on, or is nearest to.
    pub fn monitor_rect(&self) -> Rect {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = unsafe { GetMonitorInfoW(MonitorFromWindow(self.0, MONITOR_DEFAULTTONEAREST), &mut info) };
        from_rect(info.rcMonitor)
    }

    /// Starts or restarts a repeating timer; the window receives `WindowEvent::Timer(id)`.
    pub fn set_timer(&self, id: usize, every_ms: u32) {
        unsafe { SetTimer(Some(self.0), id, every_ms, None) };
    }

    pub fn kill_timer(&self, id: usize) {
        let _ = unsafe { KillTimer(Some(self.0), id) };
    }

    fn ex_style(&self) -> WINDOW_EX_STYLE {
        WINDOW_EX_STYLE(unsafe { GetWindowLongW(self.0, GWL_EXSTYLE) } as u32)
    }
}

/// Runs this thread's message loop until `quit` is called on it.
pub fn run_message_loop() {
    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Ends the message loop of the calling thread.
pub fn quit() {
    unsafe { PostQuitMessage(0) };
}

/// Ends the message loop of another thread, by its id.
pub fn quit_thread(thread_id: u32) {
    let _ = unsafe { PostThreadMessageW(thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
}

pub fn current_thread_id() -> u32 {
    unsafe { GetCurrentThreadId() }
}

pub(crate) fn from_rect(r: RECT) -> Rect {
    Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
}

pub(crate) fn to_rect(r: Rect) -> RECT {
    RECT { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() }
}

fn register_classes() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let instance = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
        let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
        for (name, background) in
            [(CLASS_BARE, HBRUSH::default()), (CLASS_PLAIN, HBRUSH((COLOR_WINDOW.0 + 1) as usize as _))]
        {
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(window_proc),
                hInstance: instance.into(),
                hCursor: cursor,
                hbrBackground: background,
                lpszClassName: name,
                ..Default::default()
            };
            unsafe { RegisterClassExW(&class) };
        }
    });
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        // SAFETY: lparam of WM_NCCREATE is the CREATESTRUCTW whose lpCreateParams is the raw Rc from `create`.
        let create = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
        let raw = create.lpCreateParams as *const Slot;
        unsafe {
            (*raw).adopted.set(true);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw as isize);
        }
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let raw = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const Slot;
    if raw.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    if msg == WM_NCDESTROY {
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Rc::from_raw(raw));
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
    }
    let event = match msg {
        WM_LBUTTONUP => WindowEvent::LeftClick,
        WM_RBUTTONUP => WindowEvent::RightClick,
        WM_KEYDOWN => WindowEvent::Key(wparam.0 as u16),
        WM_WAKE => WindowEvent::Wake,
        WM_TIMER => WindowEvent::Timer(wparam.0),
        WM_DPICHANGED => {
            // SAFETY: lparam of WM_DPICHANGED points to the suggested window rectangle.
            let suggested = from_rect(unsafe { *(lparam.0 as *const RECT) });
            WindowEvent::DpiChanged { dpi: (wparam.0 >> 16) as u32 & 0xFFFF, suggested }
        }
        WM_DISPLAYCHANGE => WindowEvent::DisplayChanged,
        WM_CLOSE => WindowEvent::CloseRequested,
        WM_DESTROY => WindowEvent::Destroyed,
        0xC000..=0xFFFF => {
            dispatch(raw, hwnd, WindowEvent::Broadcast(msg));
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    };
    dispatch(raw, hwnd, event);
    LRESULT(0)
}

fn dispatch(raw: *const Slot, hwnd: HWND, event: WindowEvent) {
    // Hold a reference of our own: the handler may destroy the window, which releases the window's reference.
    let slot = unsafe {
        Rc::increment_strong_count(raw);
        Rc::from_raw(raw)
    };
    // A handler that triggers another event for its own window synchronously does not see that event.
    let Some(mut handler) = slot.handler.borrow_mut().take() else { return };
    handler(Window(hwnd), event);
    slot.handler.borrow_mut().get_or_insert(handler);
}
