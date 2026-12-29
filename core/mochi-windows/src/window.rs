//! Plain Win32 windows: creating them, the message loop, and the window events surfaces react to.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::sync::Once;

use mochi_core::geometry::Rect;
use mochi_ui::Measure;
use mochi_ui::aloud::{Act, Scene};
pub use mochi_ui::edit::Modifiers;
use mochi_ui::edit::{Editor, Press};
use windows::Win32::Foundation::POINT;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::Graphics::Gdi::{
    COLOR_WINDOW, GetMonitorInfoW, HBRUSH, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{
    HPOWERNOTIFY, POWERBROADCAST_SETTING, RegisterPowerSettingNotification, UnregisterPowerSettingNotification,
};
use windows::Win32::System::SystemServices::GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetCapture, GetDoubleClickTime, GetKeyState, ReleaseCapture, SetCapture, TME_HOVER, TME_LEAVE,
    TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use crate::reader::{self, Reader};

const WM_WAKE: u32 = WM_APP + 1;
/// A screen reader wants something done: `Reader` has it.
pub(crate) const WM_READER: u32 = WM_APP + 2;
/// The callback message app bars register with (see `appbar`); arrives as `WindowEvent::AppBar`.
pub const APPBAR_MESSAGE: u32 = WM_APP + 3;
const WM_MOUSEHOVER: u32 = 0x02A1;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_NCMOUSELEAVE: u32 = 0x02A2;
/// The strip at the top of an `App` window that drags it and holds its buttons, DIPs. The window draws it.
pub const CAPTION_HEIGHT: f32 = 32.0;
/// The width of each button at the strip's right end, DIPs.
pub const CAPTION_BUTTON: f32 = 46.0;
const WM_DWMCOLORIZATIONCOLORCHANGED: u32 = 0x0320;
/// The resource id app/build.rs gives mochi.exe's icon.
const ICON: usize = 1;
const CLASS_BARE: PCWSTR = w!("MochiWindow");
const CLASS_PLAIN: PCWSTR = w!("MochiPlainWindow");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowKind {
    /// Borderless, always on top, never takes focus, and drawn only through composition.
    Overlay,
    /// Like `Overlay`, but takes keyboard focus when activated: popovers and a focused Bar.
    Popup,
    /// A normal captioned window with a plain background.
    Normal,
    /// A resizable application window drawn only through composition (Mochi Tune, setup). Its content reaches the top
    /// edge: it draws its own `CaptionButton`s in the top `CAPTION_HEIGHT`, and Windows still drags, snaps and
    /// maximises it by that strip. It receives `WindowEvent::Resized` and honours `Window::set_min_size`.
    App,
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
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// The buttons at the top right of an `App` window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptionButton {
    Minimise,
    Maximise,
    Close,
}

impl CaptionButton {
    /// From left to right.
    pub const ALL: [Self; 3] = [Self::Minimise, Self::Maximise, Self::Close];

    fn hit(self) -> u32 {
        match self {
            Self::Minimise => HTMINBUTTON,
            Self::Maximise => HTMAXBUTTON,
            Self::Close => HTCLOSE,
        }
    }

    fn from_hit(hit: WPARAM) -> Option<Self> {
        Self::ALL.into_iter().find(|button| button.hit() as usize == hit.0)
    }
}

/// What happened to a window. Positions are client coordinates in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowEvent {
    /// A button released over the window after being pressed over it.
    Click {
        button: MouseButton,
        x: i32,
        y: i32,
    },
    MouseDown {
        button: MouseButton,
        x: i32,
        y: i32,
        press: Press,
    },
    MouseMove {
        x: i32,
        y: i32,
    },
    /// The pointer rested over the window for the system hover time.
    Hover {
        x: i32,
        y: i32,
    },
    MouseLeave,
    /// `delta` in wheel notches times 120; positive is away from the user.
    Wheel {
        delta: i32,
        x: i32,
        y: i32,
    },
    Key {
        vk: u16,
        modifiers: Modifiers,
    },
    /// A character typed (after the keyboard layout and dead keys), control characters included.
    Char(char),
    /// The window became the active window (true) or stopped being it (false).
    Activated(bool),
    /// A `Waker` was used: another thread has something for this one.
    Wake,
    Timer(usize),
    DpiChanged {
        dpi: u32,
        suggested: Rect,
    },
    /// Screens were added, removed, moved or resized.
    DisplayChanged,
    /// A system setting changed: colours, dark mode, wallpaper, work area. Sent to top-level windows.
    SettingChanged,
    /// Battery or power source changed.
    PowerStatusChanged,
    /// The clock was set, or the PC woke from sleep.
    TimeChanged,
    /// Drives (USB sticks, memory cards, mounted images) were added (`arrived`) or removed; `letters` has bit 0 for
    /// A:, bit 1 for B: and so on. Sent to top-level windows.
    Drives {
        arrived: bool,
        letters: u32,
    },
    /// The built-in screen's brightness changed, in percent, while `Window::watch_brightness` lives. Also sent once
    /// right after it starts, with the brightness then.
    Brightness(u8),
    /// A hotkey registered on this window, by its id.
    Hotkey(i32),
    /// An app bar notification (`ABN_*`) and its parameter.
    AppBar {
        notification: u32,
        param: isize,
    },
    CloseRequested,
    Destroyed,
    /// A registered (system-wide) window message, such as the one Explorer sends when the taskbar is created.
    Broadcast(u32),
    /// An `App` window's client area changed size (not sent while it is minimised).
    Resized,
    /// The pointer moved onto one of an `App` window's buttons, or off them (None). Pressing them needs no answer.
    Caption(Option<CaptionButton>),
    /// A screen reader asks about the window for the first time, wants something done (`Window::take_act`), or the
    /// window was activated or left while one listens: give it the scene (`Window::tell`).
    Reader,
    /// The window held the mouse capture (`Window::capture`) and lost it to something else, such as Alt+Tab. Not
    /// sent for `Window::release_capture`.
    CaptureLost,
}

#[derive(Clone, Copy)]
struct LastPress {
    button: MouseButton,
    /// Windows' message time, milliseconds; it wraps around.
    time: i32,
    x: i32,
    y: i32,
    clicks: u8,
}

impl LastPress {
    /// `self` counted on from the press before it, when that was the same button at most `within_ms` earlier and
    /// `reach` (pixels each way) from it.
    fn after(self, last: Option<Self>, within_ms: u32, reach: (i32, i32)) -> Self {
        let follows = last.filter(|last| {
            last.button == self.button
                && self.time.wrapping_sub(last.time) as u32 <= within_ms
                && (self.x - last.x).abs() <= reach.0
                && (self.y - last.y).abs() <= reach.1
        });
        Self { clicks: follows.map_or(1, |last| (last.clicks + 1).min(3)), ..self }
    }
}

type Handler = Box<dyn FnMut(Window, WindowEvent)>;

struct Slot {
    handler: RefCell<Option<Handler>>,
    adopted: Cell<bool>,
    /// Whether TrackMouseEvent is armed for hover and leave.
    tracking: Cell<bool>,
    /// The button pressed over the window, so a release elsewhere is not a click.
    pressed: Cell<Option<MouseButton>>,
    /// The last press, to tell double clicks.
    last_press: Cell<Option<LastPress>>,
    /// The shape the pointer has over the window.
    pointer: Cell<Pointer>,
    /// The first half of a character outside the Basic Multilingual Plane, waiting for its second half.
    surrogate: Cell<Option<u16>>,
    /// Whether this is an `App` window, which hears about size changes.
    app: bool,
    /// The window button under the pointer, and the one the left button went down on.
    caption: Cell<Option<CaptionButton>>,
    caption_pressed: Cell<Option<CaptionButton>>,
    /// The smallest outer size, in DIPs, the user may drag the window to.
    min_size: Cell<Option<(f32, f32)>>,
    /// The window this one stays below (see `Window::keep_below`).
    above: Cell<Option<HWND>>,
    title: String,
    /// Made when a screen reader asks or something is said.
    reader: OnceCell<Reader>,
}

impl Slot {
    fn reader(&self, window: HWND) -> &Reader {
        self.reader.get_or_init(|| Reader::new(window, &self.title))
    }

    fn is_heard(&self) -> bool {
        self.reader.get().is_some_and(Reader::is_asked)
    }
}

/// A window owned by the thread that created it. Copyable; using it after the window is destroyed is harmless.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window(HWND);

/// Wakes a window's thread from any thread; the window receives `WindowEvent::Wake`.
#[derive(Clone, Copy, Debug)]
pub struct Waker(isize);

impl Waker {
    /// The window handle inside, to pass through a system callback's context pointer.
    pub(crate) fn raw(self) -> isize {
        self.0
    }

    pub(crate) fn from_raw(raw: isize) -> Self {
        Self(raw)
    }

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
            WindowKind::Popup => (CLASS_BARE, WS_POPUP, WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW),
            WindowKind::Normal => (CLASS_PLAIN, WS_OVERLAPPEDWINDOW, WINDOW_EX_STYLE(0)),
            WindowKind::App => (CLASS_BARE, WS_OVERLAPPEDWINDOW, WS_EX_NOREDIRECTIONBITMAP),
            WindowKind::Hidden => (CLASS_BARE, WS_POPUP, WS_EX_TOOLWINDOW),
        };
        let slot = Rc::new(Slot {
            handler: RefCell::new(Some(Box::new(handler))),
            adopted: Cell::new(false),
            tracking: Cell::new(false),
            pressed: Cell::new(None),
            last_press: Cell::new(None),
            pointer: Cell::new(Pointer::Arrow),
            surrogate: Cell::new(None),
            app: spec.kind == WindowKind::App,
            caption: Cell::new(None),
            caption_pressed: Cell::new(None),
            min_size: Cell::new(None),
            above: Cell::new(None),
            title: spec.title.to_string(),
            reader: OnceCell::new(),
        });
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

    /// Gives screen readers the window as it is now. `scene` is only made once one has asked. Its focus counts while
    /// the window is active.
    pub fn tell(&self, scene: impl FnOnce() -> Scene) {
        let Some(slot) = self.slot().filter(|slot| slot.is_heard()) else { return };
        let mut scene = scene();
        scene.focus = scene.focus.filter(|_| self.is_active());
        slot.reader(self.0).show(scene);
    }

    /// Has screen readers read `text` out, such as a pop-up that takes no focus.
    pub fn say(&self, text: impl Into<String>) {
        if let Some(slot) = self.slot() {
            slot.reader(self.0).say(text.into());
        }
    }

    /// The next thing a screen reader wants done: the id of a node in the last scene, and what.
    pub fn take_act(&self) -> Option<(u64, Act)> {
        self.slot()?.reader.get()?.take_act()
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

    /// Shows the window and gives it keyboard focus. Windows allows this only while Mochi has just had input.
    pub fn activate(&self) -> bool {
        unsafe {
            let _ = ShowWindow(self.0, SW_SHOW);
            SetForegroundWindow(self.0).as_bool()
        }
    }

    pub fn hide(&self) {
        let _ = unsafe { ShowWindow(self.0, SW_HIDE) };
    }

    /// Lets an `Overlay` window take keyboard focus (true) or never take it (false).
    pub fn set_activatable(&self, activatable: bool) {
        let style = self.ex_style();
        let style = if activatable { style & !WS_EX_NOACTIVATE } else { style | WS_EX_NOACTIVATE };
        unsafe { SetWindowLongPtrW(self.0, GWL_EXSTYLE, style.0 as isize) };
    }

    /// Limits where the window is drawn and takes clicks to these rectangles (client pixels); None for all of it.
    /// Clicks elsewhere go to whatever is below.
    pub fn set_region(&self, rects: Option<&[Rect]>) {
        use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, DeleteObject, RGN_OR, SetWindowRgn};
        let Some(rects) = rects else {
            unsafe { SetWindowRgn(self.0, None, true) };
            return;
        };
        unsafe {
            let region = CreateRectRgn(0, 0, 0, 0);
            for r in rects {
                let part = CreateRectRgn(r.x, r.y, r.right(), r.bottom());
                CombineRgn(Some(region), Some(region), Some(part), RGN_OR);
                let _ = DeleteObject(part.into());
            }
            // The window owns the region from here on.
            SetWindowRgn(self.0, Some(region), true);
        }
    }

    /// Lets every click and the pointer fall through to the windows below, while what is drawn stays visible.
    pub fn set_click_through(&self) {
        let style = self.ex_style() | WS_EX_LAYERED | WS_EX_TRANSPARENT;
        unsafe { SetWindowLongPtrW(self.0, GWL_EXSTYLE, style.0 as isize) };
        // A layered window shows nothing until it has attributes; fully opaque keeps composition content as drawn.
        let _ = unsafe { SetLayeredWindowAttributes(self.0, windows::Win32::Foundation::COLORREF(0), 255, LWA_ALPHA) };
    }

    /// Keeps the user from dragging the window smaller than `width` × `height` DIPs (its outer size, frame
    /// included), at whatever scale its screen has.
    pub fn set_min_size(&self, width: f32, height: f32) {
        if let Some(slot) = self.slot() {
            slot.min_size.set(Some((width, height)));
        }
    }

    pub fn is_maximised(&self) -> bool {
        unsafe { IsZoomed(self.0) }.as_bool()
    }

    /// Draws the frame and system menu dark (true) or light, to match the content of an `App` window.
    pub fn set_dark_caption(&self, dark: bool) {
        use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
        let value = windows::core::BOOL::from(dark);
        // Older Windows builds without the attribute keep their light caption.
        let _ = unsafe {
            DwmSetWindowAttribute(
                self.0,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const value).cast(),
                size_of_val(&value) as u32,
            )
        };
    }

    pub fn is_visible(&self) -> bool {
        unsafe { IsWindowVisible(self.0) }.as_bool()
    }

    pub fn is_active(&self) -> bool {
        unsafe { GetForegroundWindow() == self.0 }
    }

    pub fn destroy(&self) {
        // Fails only if the window is already gone.
        let _ = unsafe { DestroyWindow(self.0) };
    }

    pub fn set_rect(&self, rect: Rect) -> crate::Result<()> {
        let flags = SWP_NOZORDER | SWP_NOACTIVATE;
        unsafe { SetWindowPos(self.0, None, rect.x, rect.y, rect.width, rect.height, flags) }
    }

    /// Puts an always-on-top window back above other always-on-top windows, without activating it.
    pub fn raise(&self) {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        let _ = unsafe { SetWindowPos(self.0, Some(HWND_TOPMOST), 0, 0, 0, 0, flags) };
    }

    /// Puts this always-on-top window right below `above`, another one, and keeps it there: whatever raises this one,
    /// be it a click, raises both. None lets it go.
    pub fn keep_below(&self, above: Option<crate::toplevel::WindowId>) {
        let above = above.map(|id| id.hwnd());
        if let Some(slot) = self.slot() {
            slot.above.set(above);
        }
        if above.is_some() {
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            // Fails only if that window is gone.
            let _ = unsafe { SetWindowPos(self.0, above, 0, 0, 0, 0, flags) };
        }
    }

    pub fn rect(&self) -> Rect {
        let mut rect = RECT::default();
        let _ = unsafe { GetWindowRect(self.0, &mut rect) };
        from_rect(rect)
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

    /// Sends every pointer move and the button's release to this window, wherever the pointer goes (positions may
    /// lie outside the client area), until `release_capture` or something else takes the capture.
    pub fn capture(&self) {
        unsafe { SetCapture(self.0) };
    }

    /// Ends `capture`, if this window still holds it.
    pub fn release_capture(&self) {
        if unsafe { GetCapture() } == self.0 {
            let _ = unsafe { ReleaseCapture() };
        }
        // Hover and leave tracking may have stopped while the capture lasted; arm it again on the next move.
        if let Some(slot) = self.slot() {
            slot.tracking.set(false);
        }
    }

    /// Shows the pointer over this window as an I-beam (over text that can be edited) or as the arrow. Call it as the
    /// pointer moves.
    pub fn set_text_cursor(&self, on: bool) {
        self.set_cursor(if on { Pointer::Text } else { Pointer::Arrow });
    }

    /// Shows the pointer over this window as a cross, to choose a place with. Call it as the pointer moves.
    pub fn set_cross_cursor(&self) {
        self.set_cursor(Pointer::Cross);
    }

    fn set_cursor(&self, pointer: Pointer) {
        // Windows asked for the pointer's shape before it told of the move, so a change shows right away.
        if self.slot().is_some_and(|slot| slot.pointer.replace(pointer) != pointer) {
            show_cursor(pointer);
        }
    }

    /// What the mouse does to `text`, drawn in this window at `origin` (DIPs) and `scale`: a press on it puts the
    /// caret there, and dragging selects; over it the pointer is an I-beam. Whether to draw again; None when `event`
    /// is not for the text.
    pub fn text_mouse(
        &self,
        text: &mut Editor,
        event: &WindowEvent,
        scale: f32,
        origin: (f32, f32),
        measure: &dyn Measure,
    ) -> Option<bool> {
        let dips = |x: i32, y: i32| (x as f32 / scale - origin.0, y as f32 / scale - origin.1);
        match *event {
            WindowEvent::MouseDown { button: MouseButton::Left, x, y, press } => {
                let (x, y) = dips(x, y);
                text.press(x, y, press, measure).then(|| {
                    self.capture();
                    true
                })
            }
            WindowEvent::MouseMove { x, y } => {
                let (x, y) = dips(x, y);
                let dragged = text.drag(x, measure);
                self.set_text_cursor(dragged.is_some() || text.is_over(x, y));
                dragged
            }
            WindowEvent::Click { button: MouseButton::Left, .. }
            | WindowEvent::MouseDown { .. }
            | WindowEvent::CaptureLost
                if text.release() =>
            {
                self.release_capture();
                Some(false)
            }
            _ => None,
        }
    }

    /// The live slot of this window, when called on its own thread before it is destroyed.
    fn slot(&self) -> Option<&Slot> {
        let raw = unsafe { GetWindowLongPtrW(self.0, GWLP_USERDATA) } as *const Slot;
        // SAFETY: a non-null GWLP_USERDATA is this window's live slot, released only at WM_NCDESTROY; windows are
        // used on their own thread, so it outlives this borrow.
        (!raw.is_null()).then(|| unsafe { &*raw })
    }

    /// Starts or restarts a repeating timer; the window receives `WindowEvent::Timer(id)`.
    pub fn set_timer(&self, id: usize, every_ms: u32) {
        unsafe { SetTimer(Some(self.0), id, every_ms, None) };
    }

    pub fn kill_timer(&self, id: usize) {
        let _ = unsafe { KillTimer(Some(self.0), id) };
    }

    /// Makes the window receive `WindowEvent::Brightness` while the returned guard lives. Machines without a
    /// built-in screen never send one.
    pub fn watch_brightness(&self) -> crate::Result<BrightnessWatch> {
        let handle = unsafe {
            RegisterPowerSettingNotification(
                HANDLE(self.0.0),
                &GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS,
                DEVICE_NOTIFY_WINDOW_HANDLE,
            )?
        };
        Ok(BrightnessWatch(handle))
    }

    fn ex_style(&self) -> WINDOW_EX_STYLE {
        WINDOW_EX_STYLE(unsafe { GetWindowLongW(self.0, GWL_EXSTYLE) } as u32)
    }
}

/// Brightness notices for a window; dropping it stops them.
pub struct BrightnessWatch(HPOWERNOTIFY);

impl Drop for BrightnessWatch {
    fn drop(&mut self) {
        // Fails only for a handle that was never registered, which `watch_brightness` rules out.
        let _ = unsafe { UnregisterPowerSettingNotification(self.0) };
    }
}

/// Whether key `vk` (a virtual-key code) is held down right now, whichever window has the keyboard.
pub fn key_down(vk: u16) -> bool {
    let state = unsafe { GetAsyncKeyState(i32::from(vk)) };
    state < 0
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
        // mochi.exe's own icon, the first resource app/build.rs gives it; test programs have none.
        let icon = |width, height| {
            let (width, height) = unsafe { (GetSystemMetrics(width), GetSystemMetrics(height)) };
            let name = PCWSTR(ICON as *const u16);
            let icon = unsafe { LoadImageW(Some(instance.into()), name, IMAGE_ICON, width, height, LR_DEFAULTCOLOR) };
            HICON(icon.unwrap_or_default().0)
        };
        let (large, small) = (icon(SM_CXICON, SM_CYICON), icon(SM_CXSMICON, SM_CYSMICON));
        for (name, background) in
            [(CLASS_BARE, HBRUSH::default()), (CLASS_PLAIN, HBRUSH((COLOR_WINDOW.0 + 1) as usize as _))]
        {
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(window_proc),
                hInstance: instance.into(),
                hIcon: large,
                hIconSm: small,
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
    if msg == WM_GETMINMAXINFO {
        // SAFETY: `raw` is the live slot of this window (checked above).
        if let Some((width, height)) = unsafe { (*raw).min_size.get() } {
            let scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
            // SAFETY: lparam of WM_GETMINMAXINFO points to a MINMAXINFO the window may change.
            let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
            info.ptMinTrackSize = POINT { x: (width * scale).round() as i32, y: (height * scale).round() as i32 };
            return LRESULT(0);
        }
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    if msg == WM_WINDOWPOSCHANGING {
        // SAFETY: `raw` is the live slot of this window (checked above).
        if let Some(above) = unsafe { (*raw).above.get() }.filter(|above| unsafe { IsWindowVisible(*above) }.as_bool())
        {
            // SAFETY: lparam of WM_WINDOWPOSCHANGING points to a WINDOWPOS the window may change.
            let change = unsafe { &mut *(lparam.0 as *mut WINDOWPOS) };
            if !change.flags.contains(SWP_NOZORDER) && [HWND_TOP, HWND_TOPMOST].contains(&change.hwndInsertAfter) {
                Window(above).raise();
                change.hwndInsertAfter = above;
            }
        }
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    if msg == WM_GETOBJECT && reader::is_question(lparam) {
        // The first question finds the scene the surface makes of it.
        let window = Window(hwnd);
        if window.slot().is_some_and(|slot| slot.reader(hwnd).ask()) {
            dispatch(raw, hwnd, WindowEvent::Reader);
        }
        return window.slot().map_or(LRESULT(0), |slot| slot.reader(hwnd).answer(wparam, lparam));
    }
    // SAFETY: `raw` is the live slot of this window (checked above).
    let pointer = unsafe { (*raw).pointer.get() };
    if msg == WM_SETCURSOR && lparam.0 as u32 & 0xFFFF == HTCLIENT && pointer != Pointer::Arrow {
        show_cursor(pointer);
        return LRESULT(1);
    }
    // SAFETY: `raw` is the live slot of this window (checked above).
    if unsafe { (*raw).app }
        && let Some(result) = caption_message(raw, hwnd, msg, wparam, lparam)
    {
        return result;
    }
    if msg == WM_NCDESTROY {
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Rc::from_raw(raw));
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
    }
    let event = match msg {
        WM_WAKE => WindowEvent::Wake,
        WM_READER => WindowEvent::Reader,
        WM_TIMER => WindowEvent::Timer(wparam.0),
        WM_DPICHANGED => {
            // SAFETY: lparam of WM_DPICHANGED points to the suggested window rectangle.
            let suggested = from_rect(unsafe { *(lparam.0 as *const RECT) });
            WindowEvent::DpiChanged { dpi: (wparam.0 >> 16) as u32 & 0xFFFF, suggested }
        }
        WM_DISPLAYCHANGE => WindowEvent::DisplayChanged,
        WM_CLOSE => WindowEvent::CloseRequested,
        WM_DESTROY => {
            // SAFETY: `raw` is the live slot of this window (checked above).
            if let Some(reader) = unsafe { (*raw).reader.get() } {
                reader.forget();
            }
            WindowEvent::Destroyed
        }
        0xC000..=0xFFFF => {
            dispatch(raw, hwnd, WindowEvent::Broadcast(msg));
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        // Alt with a character key (Pop's Alt+1 … Alt+9) arrives as a key event; left to Windows, it beeps for a
        // menu that Mochi's windows do not have. Alt+Space still opens an app window's system menu.
        WM_SYSCHAR if wparam.0 != usize::from(b' ') => return LRESULT(0),
        _ => match input_event(raw, hwnd, msg, wparam, lparam) {
            Some(event) => event,
            None => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        },
    };
    dispatch(raw, hwnd, event);
    // What has the keyboard is only known now. The window may be gone.
    if msg == WM_ACTIVATE && Window(hwnd).slot().is_some_and(Slot::is_heard) {
        dispatch(raw, hwnd, WindowEvent::Reader);
    }
    match msg {
        // Let Windows finish activation, setting changes and power messages its own way too.
        WM_ACTIVATE | WM_SETTINGCHANGE | WM_POWERBROADCAST | WM_SYSKEYDOWN => unsafe {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        },
        // Device notices expect TRUE.
        WM_DEVICECHANGE => LRESULT(1),
        _ => LRESULT(0),
    }
}

/// The pointer's shape over a window.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pointer {
    Arrow,
    Text,
    Cross,
}

fn show_cursor(pointer: Pointer) {
    let name = match pointer {
        Pointer::Arrow => IDC_ARROW,
        Pointer::Text => IDC_IBEAM,
        Pointer::Cross => IDC_CROSS,
    };
    unsafe {
        if let Ok(cursor) = LoadCursorW(None, name) {
            SetCursor(Some(cursor));
        }
    }
}

/// The height of the frame's top edge at the window's scale, which resizes it and lies off screen when maximised.
fn frame_height(hwnd: HWND) -> i32 {
    unsafe {
        let dpi = GetDpiForWindow(hwnd);
        GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

/// What stands in for Windows' title bar on an `App` window: its content covers the bar, and hit tests give the top
/// strip and its buttons their usual meaning, Windows 11's snap layouts on Maximise included.
fn caption_message(raw: *const Slot, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    let default = || unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    let hover = |button| {
        // SAFETY: `raw` is the live slot of this window (checked by the caller); the borrow ends before `dispatch`.
        if unsafe { (*raw).caption.replace(button) } != button {
            dispatch(raw, hwnd, WindowEvent::Caption(button));
        }
    };
    match msg {
        WM_NCCALCSIZE => {
            let rect = lparam.0 as *mut RECT;
            // SAFETY: lparam of WM_NCCALCSIZE points to a RECT, or to a NCCALCSIZE_PARAMS that begins with one.
            let top = unsafe { (*rect).top };
            let result = default();
            let inset = if unsafe { IsZoomed(hwnd) }.as_bool() { frame_height(hwnd) } else { 0 };
            // SAFETY: as above.
            unsafe { (*rect).top = top + inset };
            Some(result)
        }
        WM_NCHITTEST => {
            let result = default();
            if result.0 != HTCLIENT as isize {
                return Some(result);
            }
            let (x, y) = point(lparam);
            let mut p = POINT { x, y };
            let _ = unsafe { ScreenToClient(hwnd, &mut p) };
            let scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
            if p.y as f32 >= CAPTION_HEIGHT * scale {
                return Some(result);
            }
            if p.y < frame_height(hwnd) && !unsafe { IsZoomed(hwnd) }.as_bool() {
                return Some(LRESULT(HTTOP as isize));
            }
            let from_right = (Window(hwnd).client_size().0 - 1 - p.x) as f32 / (CAPTION_BUTTON * scale);
            let button = CaptionButton::ALL.into_iter().rev().nth(from_right.max(0.0) as usize);
            Some(LRESULT(button.map_or(HTCAPTION, CaptionButton::hit) as isize))
        }
        WM_NCMOUSEMOVE => {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE | TME_NONCLIENT,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = unsafe { TrackMouseEvent(&mut track) };
            hover(CaptionButton::from_hit(wparam));
            Some(default())
        }
        WM_NCMOUSELEAVE => {
            // SAFETY: as in `hover`. A press that left the strip is no longer a click.
            unsafe { (*raw).caption_pressed.set(None) };
            hover(None);
            Some(default())
        }
        // Left to Windows, a press on a button draws the old title bar's buttons.
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => {
            let button = CaptionButton::from_hit(wparam);
            // SAFETY: as in `hover`.
            unsafe { (*raw).caption_pressed.set(button) };
            button.map(|_| LRESULT(0))
        }
        WM_NCLBUTTONUP => {
            // SAFETY: as in `hover`.
            let pressed = unsafe { (*raw).caption_pressed.take() };
            let button = CaptionButton::from_hit(wparam)?;
            if pressed == Some(button) {
                let command = match button {
                    CaptionButton::Minimise => SC_MINIMIZE,
                    CaptionButton::Maximise if unsafe { IsZoomed(hwnd) }.as_bool() => SC_RESTORE,
                    CaptionButton::Maximise => SC_MAXIMIZE,
                    CaptionButton::Close => SC_CLOSE,
                };
                hover(None);
                let _ = unsafe { PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0)) };
            }
            Some(LRESULT(0))
        }
        _ => None,
    }
}

fn point(lparam: LPARAM) -> (i32, i32) {
    (lparam.0 as i16 as i32, (lparam.0 >> 16) as i16 as i32)
}

fn modifiers() -> Modifiers {
    let down = |vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| unsafe { GetKeyState(vk.0 as i32) } < 0;
    Modifiers { shift: down(VK_SHIFT), ctrl: down(VK_CONTROL), alt: down(VK_MENU) }
}

/// Mouse, keyboard and system notifications; None for messages Mochi leaves to Windows.
fn input_event(raw: *const Slot, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<WindowEvent> {
    // SAFETY: `raw` is the live slot of this window (checked by the caller).
    let slot = unsafe { &*raw };
    let button = match msg {
        WM_LBUTTONDOWN | WM_LBUTTONUP => Some(MouseButton::Left),
        WM_RBUTTONDOWN | WM_RBUTTONUP => Some(MouseButton::Right),
        WM_MBUTTONDOWN | WM_MBUTTONUP => Some(MouseButton::Middle),
        _ => None,
    };
    let event = match msg {
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            let (x, y) = point(lparam);
            let button = button?;
            slot.pressed.set(Some(button));
            // SAFETY: plain queries; the message time is that of the press being handled.
            let (time, within_ms, reach) = unsafe {
                let dpi = GetDpiForWindow(hwnd);
                let reach = |metric| GetSystemMetricsForDpi(metric, dpi) / 2;
                (GetMessageTime(), GetDoubleClickTime(), (reach(SM_CXDOUBLECLK), reach(SM_CYDOUBLECLK)))
            };
            let last = LastPress { button, time, x, y, clicks: 1 }.after(slot.last_press.get(), within_ms, reach);
            slot.last_press.set(Some(last));
            WindowEvent::MouseDown { button, x, y, press: Press { clicks: last.clicks, shift: modifiers().shift } }
        }
        WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
            let (x, y) = point(lparam);
            if slot.pressed.take() != button {
                return Some(WindowEvent::MouseMove { x, y });
            }
            WindowEvent::Click { button: button?, x, y }
        }
        WM_MOUSEMOVE => {
            if !slot.tracking.replace(true) {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_HOVER | TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0xFFFF_FFFF, // HOVER_DEFAULT: the system hover time
                };
                let _ = unsafe { TrackMouseEvent(&mut track) };
            }
            let (x, y) = point(lparam);
            WindowEvent::MouseMove { x, y }
        }
        WM_MOUSEHOVER => {
            // Hover fires once per arming; arm again on the next move.
            slot.tracking.set(false);
            let (x, y) = point(lparam);
            WindowEvent::Hover { x, y }
        }
        WM_MOUSELEAVE => {
            slot.tracking.set(false);
            // While the window holds the capture, the release still comes here and is still a click.
            if unsafe { GetCapture() } != hwnd {
                slot.pressed.set(None);
            }
            WindowEvent::MouseLeave
        }
        WM_CAPTURECHANGED if lparam.0 != hwnd.0 as isize => {
            // A cancelled drag must not turn a later button-up into a click on another control.
            slot.pressed.set(None);
            WindowEvent::CaptureLost
        }
        WM_MOUSEWHEEL => {
            let (sx, sy) = point(lparam);
            let mut p = POINT { x: sx, y: sy };
            let _ = unsafe { ScreenToClient(hwnd, &mut p) };
            WindowEvent::Wheel { delta: (wparam.0 >> 16) as i16 as i32, x: p.x, y: p.y }
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => WindowEvent::Key { vk: wparam.0 as u16, modifiers: modifiers() },
        WM_CHAR => {
            let unit = wparam.0 as u16;
            if (0xD800..0xDC00).contains(&unit) {
                slot.surrogate.set(Some(unit));
                return None;
            }
            let units: Vec<u16> = slot.surrogate.take().into_iter().chain([unit]).collect();
            WindowEvent::Char(char::decode_utf16(units).next()?.ok()?)
        }
        WM_SIZE if slot.app && wparam.0 != SIZE_MINIMIZED as usize => WindowEvent::Resized,
        WM_ACTIVATE => WindowEvent::Activated(wparam.0 & 0xFFFF != WA_INACTIVE as usize),
        WM_SETTINGCHANGE | WM_THEMECHANGED | WM_DWMCOLORIZATIONCOLORCHANGED => WindowEvent::SettingChanged,
        WM_POWERBROADCAST if wparam.0 == PBT_APMPOWERSTATUSCHANGE as usize => WindowEvent::PowerStatusChanged,
        WM_POWERBROADCAST if wparam.0 == PBT_APMRESUMEAUTOMATIC as usize => WindowEvent::TimeChanged,
        WM_POWERBROADCAST if wparam.0 == PBT_POWERSETTINGCHANGE as usize => brightness(lparam)?,
        WM_DEVICECHANGE => drives(wparam, lparam)?,
        WM_TIMECHANGE => WindowEvent::TimeChanged,
        WM_HOTKEY => WindowEvent::Hotkey(wparam.0 as i32),
        APPBAR_MESSAGE => WindowEvent::AppBar { notification: wparam.0 as u32, param: lparam.0 },
        _ => return None,
    };
    Some(event)
}

/// `WindowEvent::Brightness` from a power setting notice, None for other settings.
fn brightness(lparam: LPARAM) -> Option<WindowEvent> {
    let setting = lparam.0 as *const POWERBROADCAST_SETTING;
    if setting.is_null() {
        return None;
    }
    // SAFETY: lparam of PBT_POWERSETTINGCHANGE points to a POWERBROADCAST_SETTING followed by DataLength bytes.
    let header = unsafe { &*setting };
    if header.PowerSetting != GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS || header.DataLength < 4 {
        return None;
    }
    // SAFETY: Data holds at least the four bytes checked above: the brightness as a DWORD, maybe unaligned.
    let percent = unsafe { (&raw const (*setting).Data).cast::<u32>().read_unaligned() };
    Some(WindowEvent::Brightness(percent.min(100) as u8))
}

/// `WindowEvent::Drives` from a device notice about drive letters, None for other devices and notices.
fn drives(wparam: WPARAM, lparam: LPARAM) -> Option<WindowEvent> {
    let arrived = match wparam.0 as u32 {
        DBT_DEVICEARRIVAL => true,
        DBT_DEVICEREMOVECOMPLETE => false,
        _ => return None,
    };
    let header = lparam.0 as *const DEV_BROADCAST_HDR;
    if header.is_null() {
        return None;
    }
    // SAFETY: lparam of an arrival or removal notice points to a DEV_BROADCAST_HDR.
    if unsafe { (*header).dbch_devicetype } != DBT_DEVTYP_VOLUME {
        return None;
    }
    // SAFETY: a header of type DBT_DEVTYP_VOLUME begins a DEV_BROADCAST_VOLUME.
    let letters = unsafe { (*(header as *const DEV_BROADCAST_VOLUME)).dbcv_unitmask };
    Some(WindowEvent::Drives { arrived, letters })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_kept_below_another_stays_there_when_raised() {
        let window = |title| {
            let spec = WindowSpec { title, kind: WindowKind::Overlay, rect: Rect::new(0, 0, 1, 1) };
            let window = Window::create(&spec, |_, _| {}).unwrap();
            window.set_region(Some(&[]));
            window.show();
            window
        };
        let is_above = |upper: Window, lower: Window| {
            let mut next = unsafe { GetWindow(upper.0, GW_HWNDNEXT) };
            while let Ok(hwnd) = next
                && hwnd != lower.0
            {
                next = unsafe { GetWindow(hwnd, GW_HWNDNEXT) };
            }
            next.is_ok()
        };
        let (blob, bar) = (window("upper"), window("lower"));
        assert!(is_above(bar, blob), "the newer one starts on top");
        bar.keep_below(Some(blob.id()));
        assert!(is_above(blob, bar));
        bar.raise();
        assert!(is_above(blob, bar));
        // As a click does.
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        unsafe { SetWindowPos(bar.0, Some(HWND_TOP), 0, 0, 0, 0, flags) }.unwrap();
        assert!(is_above(blob, bar));
        // Both come up together.
        let other = window("other");
        bar.raise();
        assert!(is_above(blob, bar) && is_above(bar, other));
        blob.destroy();
        other.raise();
        bar.raise();
        assert!(is_above(bar, other), "free again once that window is gone");
        other.destroy();
        bar.destroy();
    }

    #[test]
    fn presses_close_together_count_up() {
        let press = |button, time, x| LastPress { button, time, x, y: 10, clicks: 1 };
        let left = |time, x| press(MouseButton::Left, time, x);
        let clicks = |presses: &[LastPress]| {
            presses.iter().fold(None, |last, press| Some(press.after(last, 500, (2, 2)))).unwrap().clicks
        };
        assert_eq!(clicks(&[left(0, 10)]), 1);
        assert_eq!(clicks(&[left(0, 10), left(500, 12)]), 2);
        assert_eq!(clicks(&[left(0, 10), left(100, 10), left(200, 10), left(300, 10)]), 3);
        assert_eq!(clicks(&[left(0, 10), left(501, 10)]), 1, "too late");
        assert_eq!(clicks(&[left(0, 10), left(100, 13)]), 1, "too far");
        assert_eq!(clicks(&[press(MouseButton::Right, 0, 10), left(100, 10)]), 1, "another button");
        assert_eq!(clicks(&[left(i32::MAX, 10), left(i32::MIN + 5, 10)]), 2, "the clock wraps around");
    }
}
