//! Choosing a part of the screen: every screen darkens, a drag of the mouse lights the part, and letting go takes it.
//! Escape and a right click leave without one.
//!
//! The windows are made when choosing starts and gone when it ends. Windows of Mochi's never call the app: the part
//! chosen waits for `take`, and the waker tells of it.

mod logic;

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use mochi_core::geometry::Rect;
use mochi_glaze::{Rgba, TextSize, Theme};
use mochi_ui::{DrawOp, Node, RectF, layout};
use mochi_windows::composition::{Compositor, Fill, Layer};
use mochi_windows::monitors::{self, Monitor};
use mochi_windows::paint::{Painter, Surface};
use mochi_windows::toplevel::{self, WindowId};
use mochi_windows::window::{MouseButton, Waker, Window, WindowEvent, WindowKind, WindowSpec};

const VK_ESCAPE: u16 = 0x1B;
const DARK: Rgba = Rgba { r: 0, g: 0, b: 0, a: 110 };
/// The frame around the part, DIPs.
const LINE: f32 = 2.0;
/// Between the hint and the top of its screen, and around its words, DIPs.
const HINT_TOP: f32 = 64.0;
const HINT_PAD: (f32, f32) = (18.0, 11.0);

/// Chooses a part of the screen. Runs on the interface thread.
pub struct Pick {
    compositor: Rc<Compositor>,
    painter: Rc<Painter>,
    waker: Waker,
    theme: Theme,
    open: Option<Rc<RefCell<Open>>>,
}

/// One choosing, from start to end.
struct Open {
    waker: Waker,
    screens: Vec<Screen>,
    /// The screen being dragged on, and where the drag began.
    from: Option<(usize, (i32, i32))>,
    /// It has ended, with the part chosen (pixels of the whole desktop) or without one.
    ended: Option<Option<Rect>>,
    /// Had the keyboard before.
    previous: Option<WindowId>,
}

struct Screen {
    window: Window,
    layer: Layer,
    rect: Rect,
    line: i32,
    frame: Rgba,
    /// What to do, on the screen under the pointer until a drag starts.
    _hint: Option<Surface>,
}

impl Pick {
    pub fn new(compositor: Rc<Compositor>, painter: Rc<Painter>, waker: Waker) -> Self {
        Self { compositor, painter, waker, theme: Theme::default(), open: None }
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    /// Darkens the screens to choose a part of one; `hint` says what for. Starts again when already choosing.
    pub fn start(&mut self, hint: &str) -> mochi_windows::Result<()> {
        self.close();
        let under = monitors::at_cursor().map(|monitor| monitor.rect);
        let previous = toplevel::foreground();
        let open =
            Rc::new(RefCell::new(Open { waker: self.waker, screens: Vec::new(), from: None, ended: None, previous }));
        // From here on, a failure takes the windows made so far with it.
        for (index, monitor) in monitors::all().into_iter().enumerate() {
            let hint = (Some(monitor.rect) == under).then_some(hint);
            let screen = self.screen(&open, index, &monitor, hint)?;
            open.borrow_mut().screens.push(screen);
        }
        let windows: Vec<(Window, bool)> =
            open.borrow().screens.iter().map(|s| (s.window, Some(s.rect) == under)).collect();
        self.open = Some(open);
        for (window, _) in &windows {
            window.show();
        }
        // One of them listens for Escape.
        if let Some((window, _)) = windows.iter().find(|(_, under)| *under).or(windows.first()) {
            window.set_activatable(true);
            toplevel::force_to_front(window.id());
        }
        Ok(())
    }

    /// The part chosen since the last call, in pixels of the whole desktop, once the screens are light again.
    pub fn take(&mut self) -> Option<Rect> {
        let ended = self.open.as_ref()?.borrow().ended?;
        self.close();
        ended
    }

    /// Stops choosing.
    pub fn close(&mut self) {
        let Some(open) = self.open.take() else { return };
        let previous = open.borrow_mut().previous.take();
        // Hidden first, so the keyboard goes back from a window that is still there.
        let screens = std::mem::take(&mut open.borrow_mut().screens);
        for screen in &screens {
            screen.window.hide();
        }
        if let Some(previous) = previous {
            toplevel::give_back(previous);
        }
    }

    fn screen(
        &self,
        open: &Rc<RefCell<Open>>,
        index: usize,
        monitor: &Monitor,
        hint: Option<&str>,
    ) -> mochi_windows::Result<Screen> {
        let events: Weak<RefCell<Open>> = Rc::downgrade(open);
        let spec = WindowSpec { title: "Mochi Pick", kind: WindowKind::Overlay, rect: monitor.rect };
        let window = Window::create(&spec, move |window, event| {
            // Events of the calls made while it is busy, such as losing the keyboard as it hides, need no answer.
            if let Some(open) = events.upgrade()
                && let Ok(mut open) = open.try_borrow_mut()
            {
                open.event(index, window, event);
            }
        })?;
        let made = (|| {
            let layer = Layer::attach(&self.compositor, &window)?;
            layer.add_panel(0.0, 0.0, monitor.rect.width as f32, monitor.rect.height as f32, 0.0, Fill::Solid(DARK))?;
            let hint = hint.map(|hint| self.hint(&layer, monitor, hint)).transpose()?;
            Ok((layer, hint))
        })();
        match made {
            Ok((layer, _hint)) => Ok(Screen {
                window,
                layer,
                rect: monitor.rect,
                line: (LINE * monitor.scale()).round().max(1.0) as i32,
                frame: self.theme.palette.accent,
                _hint,
            }),
            Err(error) => {
                window.destroy();
                Err(error)
            }
        }
    }

    /// Writes `hint` near the top of a screen.
    fn hint(&self, layer: &Layer, monitor: &Monitor, hint: &str) -> mochi_windows::Result<Surface> {
        let scale = monitor.scale();
        let words = Node::text(hint).size(TextSize::Subtitle).bold().into();
        let laid = layout(&words, monitor.rect.width as f32 / scale * 0.8, &self.theme, self.painter.measurer());
        let (w, h) = (laid.width + 2.0 * HINT_PAD.0, laid.height + 2.0 * HINT_PAD.1);
        let back = self.theme.palette.surface.with_alpha(255);
        let mut ops = vec![DrawOp::Fill { rect: RectF::new(0.0, 0.0, w, h), radius: h / 2.0, colour: back }];
        ops.extend(laid.ops.into_iter().map(|op| op.offset(HINT_PAD.0, HINT_PAD.1)));
        let surface = self.painter.surface((w * scale).ceil() as u32, (h * scale).ceil() as u32)?;
        self.painter.draw(&surface, &ops, scale)?;
        let x = ((monitor.rect.width as f32 - w * scale) / 2.0).round();
        layer.add_surface(&surface, x, (HINT_TOP * scale).round())?;
        Ok(surface)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.window.destroy();
    }
}

impl Open {
    fn event(&mut self, index: usize, window: Window, event: WindowEvent) {
        if self.ended.is_some() {
            return;
        }
        match event {
            WindowEvent::MouseDown { button: MouseButton::Left, x, y, .. } => {
                self.from = Some((index, (x, y)));
                window.capture();
            }
            WindowEvent::MouseMove { x, y } => {
                window.set_cross_cursor();
                if let Some(part) = self.part((x, y))
                    && let Err(error) = self.screens[index].light(part)
                {
                    eprintln!("mochi: pick: {error}");
                }
            }
            WindowEvent::Click { button: MouseButton::Left, x, y } => {
                let part = self.part((x, y));
                window.release_capture();
                self.from = None;
                let Some(part) = part.filter(|part| logic::is_meant(*part)) else { return };
                let screen = self.screens[index].rect;
                self.end(Some(Rect::new(screen.x + part.x, screen.y + part.y, part.width, part.height)));
            }
            WindowEvent::Click { button: MouseButton::Right, .. }
            | WindowEvent::Key { vk: VK_ESCAPE, .. }
            | WindowEvent::CaptureLost
            | WindowEvent::DisplayChanged
            | WindowEvent::Activated(false) => self.end(None),
            _ => {}
        }
    }

    /// The part between where the drag began and `to`, on that screen.
    fn part(&self, to: (i32, i32)) -> Option<Rect> {
        let (index, from) = self.from?;
        let screen = self.screens.get(index)?.rect;
        Some(logic::between(from, to, screen.width, screen.height))
    }

    fn end(&mut self, part: Option<Rect>) {
        self.ended = Some(part);
        self.waker.wake();
    }
}

impl Screen {
    /// Darkens everything but `part`, with a frame around it.
    fn light(&self, part: Rect) -> mochi_windows::Result<()> {
        self.layer.clear_panels()?;
        let dark = logic::around(part, self.rect.width, self.rect.height).map(|r| (r, DARK));
        let frame = logic::frame(part, self.line).map(|r| (r, self.frame));
        for (r, colour) in dark.into_iter().chain(frame) {
            if r.width > 0 && r.height > 0 {
                let (x, y, w, h) = (r.x as f32, r.y as f32, r.width as f32, r.height as f32);
                self.layer.add_panel(x, y, w, h, 0.0, Fill::Solid(colour))?;
            }
        }
        Ok(())
    }
}
