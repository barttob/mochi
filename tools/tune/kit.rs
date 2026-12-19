//! A window for Mochi's own apps (Tune, setup): a solid composition backdrop with `mochi_ui` content painted on
//! top, an optional sidebar beside it, driven by mouse and keyboard like a popover, with items that can be dragged
//! onto each other, resizable and DPI-aware.

use std::cell::RefCell;
use std::rc::Rc;

use mochi_core::command::{Action, Invocation};
use mochi_core::geometry::Rect;
use mochi_glaze::{Scheme, Theme};
use mochi_ui::{DrawOp, HitTarget, Laid, Measure, Node, RectF, controls, layout};
use mochi_windows::composition::{Compositor, Fill, Layer, Panel};
use mochi_windows::monitors;
use mochi_windows::paint::{Painter, Surface};
use mochi_windows::window::{self, Modifiers, MouseButton, Waker, Window, WindowEvent, WindowKind, WindowSpec};

/// Space between the window's edge and its content, DIPs.
pub(crate) const PAD: f32 = 20.0;
/// Space between the sidebar and the content, DIPs.
const SIDEBAR_GAP: f32 = 24.0;
/// The widest the sidebar may be, DIPs.
const SIDEBAR_WIDTH: f32 = 180.0;
/// About what a Windows 11 caption and frame add to the content, DIPs.
const FRAME: (f32, f32) = (16.0, 40.0);
/// How far the pointer moves with the button down before an item is being dragged, DIPs.
const DRAG_START: f32 = 4.0;

pub(crate) const VK_TAB: u16 = 0x09;
pub(crate) const VK_ESCAPE: u16 = 0x1B;
const VK_BACK: u16 = 0x08;
const VK_RETURN: u16 = 0x0D;
const VK_SPACE: u16 = 0x20;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;

/// Whether the window stays after something happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Flow {
    Stay,
    Close,
}

/// What a window shows and how it reacts. Every change is followed by a fresh layout and paint.
pub(crate) trait App {
    /// The content, laid out to the window's width.
    fn view(&self) -> Node;

    /// What goes in a column on the left, laid out at its own height.
    fn sidebar(&self) -> Option<Node> {
        None
    }

    /// A button was pressed, or a text field changed or was submitted.
    fn act(&mut self, invocation: Invocation) -> Flow;

    /// The window exists; `waker` wakes it from other threads, which then calls `woke`.
    fn started(&mut self, _waker: Waker) {}

    /// Another thread used the waker.
    fn woke(&mut self) -> Flow {
        Flow::Stay
    }

    /// The window became the active one.
    fn activated(&mut self) {}

    /// A key, before the window's own handling; `focused` is the control with keyboard focus. Some when the app
    /// took the key.
    fn key(&mut self, _vk: u16, _modifiers: Modifiers, _focused: Option<&HitTarget>) -> Option<Flow> {
        None
    }

    /// An item (`Node::Item`) was clicked, or pressed with Enter or Space.
    fn item(&mut self, _key: &str) -> Flow {
        Flow::Stay
    }

    /// The item `key` was dragged and let go over the item `onto`.
    fn dropped(&mut self, _key: &str, _onto: &str) -> Flow {
        Flow::Stay
    }

    /// The text field (by its `on_change`) that should take keyboard focus now, asked after every change.
    fn take_focus(&mut self) -> Option<String> {
        None
    }
}

/// The window's title, its size and the smallest the user may make it, in DIPs of content (frame not included).
pub(crate) struct Spec {
    pub title: &'static str,
    pub width: f32,
    pub height: f32,
    pub min_width: f32,
    pub min_height: f32,
}

/// The sidebar and content laid out side by side, as one list of draw operations and hits (sidebar hits first), at
/// `width` DIPs.
pub(crate) fn lay_out(app: &dyn App, width: f32, theme: &Theme, measure: &dyn Measure) -> Laid {
    let Some(sidebar) = app.sidebar() else { return layout(&app.view(), width, theme, measure) };
    let mut laid = layout(&sidebar, SIDEBAR_WIDTH, theme, measure);
    let x = laid.width + SIDEBAR_GAP;
    let body = layout(&app.view(), (width - x).max(0.0), theme, measure);
    let rule = RectF::new(x - SIDEBAR_GAP / 2.0, 0.0, 1.0, laid.height.max(body.height));
    laid.ops.push(DrawOp::Fill { rect: rule, radius: 0.0, colour: theme.palette.border });
    laid.ops.extend(body.ops.into_iter().map(|op| op.offset(x, 0.0)));
    laid.hits.extend(body.hits.into_iter().map(|mut hit| {
        hit.rect = hit.rect.offset(x, 0.0);
        hit
    }));
    laid.width = x + body.width;
    laid.height = laid.height.max(body.height);
    laid
}

struct Kit<A> {
    app: A,
    theme: Theme,
    window: Window,
    surface: Surface,
    panel: Panel,
    /// Holds the panel and surface on the window.
    _layer: Layer,
    painter: Painter,
    /// Kept for the painter and layer, which draw through it; dropped last.
    _compositor: Compositor,
    laid: Laid,
    focus: Option<usize>,
    hover: Option<usize>,
    /// The item under the pointer when the left button went down, and where: a drag starts once it moves.
    press: Option<(usize, i32, i32)>,
    /// The item being dragged; `hover` is then the item it would be dropped on.
    dragging: Option<usize>,
    /// Escape ended a drag with the button still down: its release is not a click.
    swallow_click: bool,
}

/// Runs `app` in a new window until it closes.
pub(crate) fn run<A: App + 'static>(spec: &Spec, theme: Theme, mut app: A) -> Result<(), String> {
    let text = |error: mochi_windows::Error| error.to_string();
    let compositor = Compositor::for_current_thread().map_err(text)?;
    let painter = Painter::new(&compositor).map_err(text)?;
    let slot: Rc<RefCell<Option<Kit<A>>>> = Rc::default();
    let handler_slot = slot.clone();
    let window_spec = WindowSpec { title: spec.title, kind: WindowKind::App, rect: centred(spec) };
    let window = Window::create(&window_spec, move |window, event| {
        let Ok(mut slot) = handler_slot.try_borrow_mut() else {
            // Busy further up this thread's stack: try again from the queue.
            if event == WindowEvent::Wake {
                window.waker().wake();
            }
            return;
        };
        let Some(kit) = slot.as_mut() else { return };
        if kit.event(event) == Flow::Close {
            // The handler does not hear the WM_DESTROY its own `destroy` sends, so it ends the loop itself.
            window.destroy();
            window::quit();
        }
    })
    .map_err(text)?;
    window.set_min_size(spec.min_width + FRAME.0, spec.min_height + FRAME.1);
    window.set_dark_caption(theme.palette.scheme == Scheme::Dark);
    let layer = Layer::attach(&compositor, &window).map_err(text)?;
    let panel = layer.add_panel(0.0, 0.0, 1.0, 1.0, 0.0, Fill::Solid(theme.palette.surface.with_alpha(255)));
    let panel = panel.map_err(text)?;
    let surface = painter.surface(1, 1).map_err(text)?;
    layer.add_surface(&surface, 0.0, 0.0).map_err(text)?;
    app.started(window.waker());
    let mut kit = Kit {
        app,
        theme,
        window,
        surface,
        panel,
        _layer: layer,
        painter,
        _compositor: compositor,
        laid: Laid::default(),
        focus: None,
        hover: None,
        press: None,
        dragging: None,
        swallow_click: false,
    };
    kit.refresh();
    *slot.borrow_mut() = Some(kit);
    window.activate();
    window::run_message_loop();
    drop(slot.borrow_mut().take());
    Ok(())
}

/// Where focus goes after `before` is laid out again as `after`: the same control when it is still there (rows
/// added or removed above it move it), else the same place.
pub(crate) fn follow(before: &Laid, after: &Laid, focus: Option<usize>) -> Option<usize> {
    let focus = focus?;
    let same = |a: &HitTarget, b: &HitTarget| match (a, b) {
        (HitTarget::Action(a), HitTarget::Action(b)) => a == b,
        (HitTarget::Input { on_change: a, .. }, HitTarget::Input { on_change: b, .. }) => a == b,
        (HitTarget::Slider { command: a, .. }, HitTarget::Slider { command: b, .. }) => a == b,
        (HitTarget::Item { key: a }, HitTarget::Item { key: b }) => a == b,
        _ => false,
    };
    let button = |h: &mochi_ui::Hit| matches!(h.target, HitTarget::Action(_)) && !h.label.is_empty();
    let moved = before.hits.get(focus).and_then(|was| {
        let same_target = after.hits.iter().position(|h| same(&was.target, &h.target));
        // A button whose action changed (one that moves a Bit carries where it is) is still the one with its label.
        same_target.or_else(|| {
            button(was).then(|| after.hits.iter().position(|h| button(h) && h.label == was.label)).flatten()
        })
    });
    moved.or_else(|| (focus < after.hits.len()).then_some(focus))
}

/// The window's outer rectangle: `spec`'s size plus a frame, in the middle of the main screen's work area.
fn centred(spec: &Spec) -> Rect {
    let Some(screen) = monitors::all().into_iter().next() else { return Rect::new(100, 100, 800, 600) };
    let s = screen.scale();
    let (w, h) = (((spec.width + FRAME.0) * s).round() as i32, ((spec.height + FRAME.1) * s).round() as i32);
    let work = screen.work;
    Rect::new(work.x + ((work.width - w) / 2).max(0), work.y + ((work.height - h) / 2).max(0), w, h)
}

impl<A: App> Kit<A> {
    fn scale(&self) -> f32 {
        self.window.dpi() as f32 / 96.0
    }

    fn refresh(&mut self) {
        let s = self.scale();
        let (w, _) = self.window.client_size();
        let width = (w as f32 / s - 2.0 * PAD).max(0.0);
        let laid = lay_out(&self.app, width, &self.theme, self.painter.measurer());
        self.focus = follow(&self.laid, &laid, self.focus);
        self.laid = laid;
        if let Some(field) = self.app.take_focus() {
            let input =
                |h: &mochi_ui::Hit| matches!(&h.target, HitTarget::Input { on_change, .. } if *on_change == field);
            self.focus = self.laid.hits.iter().position(input).or(self.focus);
        }
        self.hover = self.hover.filter(|&h| h < self.laid.hits.len());
        if self.dragging.is_some() || self.press.is_some() {
            // What was under the pointer may be gone.
            self.cancel_drag();
        }
        // A failed paint leaves the last frame; the next change tries again.
        let _ = self.paint();
    }

    fn paint(&mut self) -> mochi_windows::Result<()> {
        let s = self.scale();
        let (w, h) = self.window.client_size();
        let size = (w.max(1) as u32, h.max(1) as u32);
        if self.surface.size() != size {
            self.surface.resize(size.0, size.1)?;
            self.panel.set_rect(0.0, 0.0, size.0 as f32, size.1 as f32)?;
        }
        let radius = (self.theme.radius * 0.6).round();
        let palette = &self.theme.palette;
        let mut ops = controls::draw(&self.laid, self.hover, self.focus, (PAD, PAD), radius, palette);
        if let Some(hit) = self.dragging.and_then(|i| self.laid.hits.get(i)) {
            let rect = hit.rect.offset(PAD, PAD).inset(-1.0);
            ops.push(DrawOp::Stroke { rect, radius, colour: palette.accent, width: 2.0 });
        }
        self.painter.draw(&self.surface, &ops, s)
    }

    /// The item under (`x`, `y`), if what is there is an item.
    fn item_at(&self, x: i32, y: i32) -> Option<usize> {
        self.hit_at(x, y).filter(|&i| matches!(self.laid.hits[i].target, HitTarget::Item { .. }))
    }

    fn item_key(&self, index: usize) -> Option<String> {
        self.laid.hits.get(index).and_then(controls::item_key).map(str::to_string)
    }

    fn cancel_drag(&mut self) {
        self.press = None;
        if self.dragging.take().is_some() {
            self.window.release_capture();
        }
    }

    /// The pointer moved with the left button down since `press`: starts the drag once it went far enough, and
    /// shows where it would land.
    fn drag_to(&mut self, x: i32, y: i32) {
        let Some((index, px, py)) = self.press else { return };
        if self.dragging.is_none() {
            let far = (DRAG_START * self.scale()) as i32;
            if (x - px).abs() < far && (y - py).abs() < far {
                return;
            }
            self.dragging = Some(index);
            self.window.capture();
        }
        self.hover = self.item_at(x, y).filter(|&i| Some(i) != self.dragging);
        let _ = self.paint();
    }

    /// The left button went up after a drag: drops the item on the one under the pointer, if any.
    fn drop_at(&mut self, x: i32, y: i32) -> Flow {
        let from = self.dragging.and_then(|i| self.item_key(i));
        let onto = self.item_at(x, y).and_then(|i| self.item_key(i));
        self.cancel_drag();
        match (from, onto) {
            (Some(from), Some(onto)) if from != onto => {
                let flow = self.app.dropped(&from, &onto);
                self.refresh();
                flow
            }
            _ => {
                let _ = self.paint();
                Flow::Stay
            }
        }
    }

    fn hit_at(&self, x: i32, y: i32) -> Option<usize> {
        let s = self.scale();
        self.laid.hit_at(x as f32 / s - PAD, y as f32 / s - PAD).map(|(i, _)| i)
    }

    fn act(&mut self, action: Option<Action>) -> Flow {
        let flow = match action {
            Some(Action::Command(invocation)) => self.app.act(invocation),
            _ => Flow::Stay,
        };
        self.refresh();
        flow
    }

    /// Presses control `index`: a button runs its action; a text field takes focus.
    fn press(&mut self, index: usize) -> Flow {
        let Some(hit) = self.laid.hits.get(index) else { return Flow::Stay };
        match &hit.target {
            HitTarget::Action(action) => {
                let action = action.clone();
                self.act(Some(action))
            }
            HitTarget::Input { .. } => {
                self.focus = Some(index);
                let _ = self.paint();
                Flow::Stay
            }
            HitTarget::Slider { .. } => {
                let action = controls::action(hit, None, 0.0);
                self.act(action)
            }
            HitTarget::Item { key } => {
                let key = key.clone();
                self.focus = Some(index);
                let flow = self.app.item(&key);
                self.refresh();
                flow
            }
        }
    }

    fn event(&mut self, event: WindowEvent) -> Flow {
        match event {
            WindowEvent::MouseDown { button: MouseButton::Left, x, y } => {
                self.press = self.item_at(x, y).map(|i| (i, x, y));
                self.swallow_click = false;
                Flow::Stay
            }
            WindowEvent::Click { button: MouseButton::Left, .. } if self.swallow_click => {
                self.swallow_click = false;
                Flow::Stay
            }
            WindowEvent::MouseMove { x, y } if self.press.is_some() => {
                self.drag_to(x, y);
                Flow::Stay
            }
            WindowEvent::Click { button: MouseButton::Left, x, y } if self.dragging.is_some() => self.drop_at(x, y),
            // The window holds the capture while dragging, so leaving it ends nothing; losing the capture does.
            WindowEvent::MouseLeave if self.dragging.is_some() => Flow::Stay,
            WindowEvent::CaptureLost if self.dragging.is_some() => {
                self.cancel_drag();
                self.hover = None;
                let _ = self.paint();
                Flow::Stay
            }
            WindowEvent::MouseMove { x, y } => {
                let hover = self.hit_at(x, y);
                if hover != self.hover {
                    self.hover = hover;
                    let _ = self.paint();
                }
                Flow::Stay
            }
            WindowEvent::MouseLeave => {
                if self.hover.take().is_some() {
                    let _ = self.paint();
                }
                Flow::Stay
            }
            WindowEvent::Click { button: MouseButton::Left, x, y } => {
                self.press = None;
                match self.hit_at(x, y) {
                    Some(i) => self.press(i),
                    None => Flow::Stay,
                }
            }
            WindowEvent::Char(ch) => {
                let focused = self.focus.and_then(|f| self.laid.hits.get(f)).filter(|h| controls::is_input(h));
                match focused.and_then(|hit| controls::typed(hit, ch)) {
                    Some(action) => self.act(Some(action)),
                    None => Flow::Stay,
                }
            }
            WindowEvent::Key { vk, modifiers } => self.key(vk, modifiers),
            WindowEvent::Activated(true) => {
                self.app.activated();
                self.refresh();
                Flow::Stay
            }
            WindowEvent::Wake => {
                let flow = self.app.woke();
                self.refresh();
                flow
            }
            WindowEvent::DpiChanged { suggested, .. } => {
                let _ = self.window.set_rect(suggested);
                self.refresh();
                Flow::Stay
            }
            WindowEvent::Resized => {
                self.refresh();
                Flow::Stay
            }
            WindowEvent::CloseRequested => Flow::Close,
            _ => Flow::Stay,
        }
    }

    fn key(&mut self, vk: u16, modifiers: Modifiers) -> Flow {
        if vk == VK_ESCAPE && self.dragging.is_some() {
            self.cancel_drag();
            self.swallow_click = true;
            self.hover = None;
            let _ = self.paint();
            return Flow::Stay;
        }
        let target = self.focus.and_then(|f| self.laid.hits.get(f)).map(|hit| hit.target.clone());
        if let Some(flow) = self.app.key(vk, modifiers, target.as_ref()) {
            self.refresh();
            return flow;
        }
        let focused = self.focus.and_then(|f| self.laid.hits.get(f));
        if let Some(hit) = focused.filter(|h| controls::is_input(h)) {
            let action = match vk {
                VK_BACK => controls::erased(hit),
                VK_ESCAPE => controls::cleared(hit),
                // Enter runs `on_submit` only; the app decides what the field shows next.
                VK_RETURN => match &hit.target {
                    HitTarget::Input { value, on_submit: Some(submit), .. } => {
                        Some(Action::Command(Invocation::with_arg(submit.clone(), value.trim())))
                    }
                    _ => None,
                },
                // Space arrives as a character; the caret does not move.
                VK_SPACE | VK_LEFT | VK_RIGHT => return Flow::Stay,
                _ => None,
            };
            if action.is_some() {
                return self.act(action);
            }
            if matches!(vk, VK_BACK | VK_ESCAPE | VK_RETURN) {
                return Flow::Stay;
            }
        }
        let step = match vk {
            VK_TAB if modifiers.shift => -1,
            VK_TAB | VK_DOWN | VK_RIGHT => 1,
            VK_UP | VK_LEFT => -1,
            _ => 0,
        };
        if step != 0 {
            self.focus = controls::step_focus(self.focus, step, self.laid.hits.len());
            let _ = self.paint();
            return Flow::Stay;
        }
        match (vk, self.focus) {
            (VK_RETURN | VK_SPACE, Some(i)) => self.press(i),
            _ => Flow::Stay,
        }
    }
}
