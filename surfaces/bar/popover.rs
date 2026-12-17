//! A Bit's open look, or the look of one of its items, in a popover next to its pill or item: focusable,
//! keyboard-driven, closed by Escape or by clicking elsewhere.

use mochi_bits::Click;
use mochi_core::command::{Action, Outgoing};
use mochi_core::config::Edge;
use mochi_core::geometry::Rect;
use mochi_glaze::{Material, Theme};
use mochi_ui::controls::{self, SLIDER_STEP};
use mochi_ui::{DrawOp, HitTarget, Laid, Node, RectF, layout};
use mochi_windows::composition::{Fill, Layer, Panel};
use mochi_windows::monitors::Monitor;
use mochi_windows::paint::Surface;
use mochi_windows::window::{MouseButton, Window, WindowEvent, WindowKind, WindowSpec};

use crate::geometry;
use crate::peek::Previews;
use crate::{Env, Target};

/// Space between the popover's edge and its content, DIPs.
const PAD: f32 = 14.0;
const MAX_WIDTH: f32 = 380.0;
/// Space between the Bar and the popover, DIPs.
const GAP: f32 = 8.0;

const VK_TAB: u16 = 0x09;
const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_SPACE: u16 = 0x20;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const VK_APPS: u16 = 0x5D;
const VK_F10: u16 = 0x79;

pub(crate) enum Request {
    Nothing,
    Close {
        lost_focus: bool,
    },
    /// Item `key`, at `anchor` on screen, was clicked or activated from the keyboard.
    Item {
        key: String,
        click: Click,
        anchor: Rect,
    },
    /// The pointer came to rest on item `key`, at `anchor` on screen.
    Rest {
        key: String,
        anchor: Rect,
    },
    /// The pointer moved onto another item, or off items.
    Pointer(Option<(String, Rect)>),
}

pub(crate) struct Popover {
    pub id: u32,
    pub bar: u32,
    pub pill: usize,
    /// The item whose look this shows, or None for the Bit's open look.
    pub item: Option<String>,
    /// Reopen the Bar's keyboard focus when this closes.
    pub return_to_bar: bool,
    window: Window,
    layer: Layer,
    surface: Surface,
    panel: Option<Panel>,
    laid: Laid,
    focus: Option<usize>,
    hover: Option<usize>,
    anchor: Rect,
    monitor: Monitor,
    edge: Edge,
    previews: Previews,
}

impl Popover {
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        env: &Env,
        id: u32,
        bar: u32,
        pill: usize,
        item: Option<String>,
        content: &Node,
        anchor: Rect,
        monitor: &Monitor,
        edge: Edge,
        theme: &Theme,
    ) -> mochi_windows::Result<Self> {
        let spec = WindowSpec { title: "Mochi popover", kind: WindowKind::Popup, rect: anchor };
        let window = Window::create(&spec, env.handler(Target::Popover(id)))?;
        let layer = Layer::attach(&env.compositor, &window)?;
        let surface = env.painter.surface(1, 1)?;
        layer.add_surface(&surface, 0.0, 0.0)?;
        let mut popover = Self {
            id,
            bar,
            pill,
            item,
            return_to_bar: false,
            window,
            layer,
            surface,
            panel: None,
            laid: Laid::default(),
            focus: None,
            hover: None,
            anchor,
            monitor: monitor.clone(),
            edge,
            previews: Previews::default(),
        };
        popover.set_content(env, content, theme)?;
        if theme.motion {
            let s = monitor.scale();
            let from = match edge {
                Edge::Top => -8.0 * s,
                Edge::Bottom => 8.0 * s,
                Edge::Left | Edge::Right => 0.0,
            };
            let _ = popover.layer.reveal(from, theme.springs.open);
        }
        popover.window.activate();
        Ok(popover)
    }

    fn scale(&self) -> f32 {
        self.monitor.scale()
    }

    /// Where the popover is on screen.
    pub fn rect(&self) -> Rect {
        self.window.rect()
    }

    /// The key of the item under the pointer.
    pub fn hovered_item(&self) -> Option<&str> {
        self.hover.and_then(|h| self.laid.hits.get(h)).and_then(controls::item_key)
    }

    /// Lays out new content, resizes and moves the popover to fit, and repaints.
    pub fn set_content(&mut self, env: &Env, content: &Node, theme: &Theme) -> mochi_windows::Result<()> {
        let s = self.scale();
        self.laid = layout(content, MAX_WIDTH, theme, env.painter.measurer());
        let count = self.laid.hits.len();
        self.focus = self.focus.filter(|&f| f < count);
        self.hover = self.hover.filter(|&h| h < count);
        let size =
            (((self.laid.width + 2.0 * PAD) * s).ceil() as i32, ((self.laid.height + 2.0 * PAD) * s).ceil() as i32);
        let rect = geometry::popover_rect(self.anchor, size, self.edge, self.monitor.rect, (GAP * s).round() as i32);
        let resized = self.window.rect() != rect;
        self.window.set_rect(rect)?;
        if resized || self.panel.is_none() {
            let _ = self.layer.clear_panels();
            let surface = theme.palette.surface;
            let fill = match theme.material {
                Material::Solid => Fill::Solid(surface.with_alpha(255)),
                _ => Fill::Glass(surface.with_alpha(215)),
            };
            self.panel = Some(self.layer.add_panel(0.0, 0.0, size.0 as f32, size.1 as f32, theme.radius * s, fill)?);
        }
        self.paint(env, theme)?;
        let ops: Vec<DrawOp> = self.laid.ops.iter().cloned().map(|op| op.offset(PAD, PAD)).collect();
        self.previews.sync(&self.window, &ops, s);
        Ok(())
    }

    fn paint(&mut self, env: &Env, theme: &Theme) -> mochi_windows::Result<()> {
        let s = self.scale();
        let (w, h) = self.window.client_size();
        let size = (w.max(1) as u32, h.max(1) as u32);
        if self.surface.size() != size {
            self.surface.resize(size.0, size.1)?;
        }
        let p = &theme.palette;
        let bounds = RectF::new(0.0, 0.0, w as f32 / s, h as f32 / s);
        let radius = (theme.radius * 0.6).round();
        let mut ops = controls::draw(&self.laid, self.hover, self.focus, (PAD, PAD), radius, p);
        ops.push(DrawOp::Stroke { rect: bounds.inset(0.5), radius: theme.radius, colour: p.border, width: 1.0 });
        env.painter.draw(&self.surface, &ops, s)
    }

    fn hit_at(&self, x: i32, y: i32) -> Option<usize> {
        let s = self.scale();
        self.laid.hit_at(x as f32 / s - PAD, y as f32 / s - PAD).map(|(i, _)| i)
    }

    /// The key of control `index` and where it is on screen, when it is an item.
    fn item(&self, index: Option<usize>) -> Option<(String, Rect)> {
        let hit = self.laid.hits.get(index?)?;
        let key = controls::item_key(hit)?;
        let s = self.scale();
        let origin = self.window.rect();
        let r = hit.rect.offset(PAD, PAD);
        let (x, y) = ((r.x * s).round() as i32, (r.y * s).round() as i32);
        let anchor = Rect::new(
            origin.x + x,
            origin.y + y,
            (r.right() * s).round() as i32 - x,
            (r.bottom() * s).round() as i32 - y,
        );
        Some((key.to_string(), anchor))
    }

    fn item_request(&self, index: Option<usize>, click: Click) -> Option<Request> {
        self.item(index).map(|(key, anchor)| Request::Item { key, click, anchor })
    }

    fn run(&self, env: &Env, action: Action) -> Request {
        let keep = controls::keeps_open(&action);
        env.emit(Outgoing::Action(action));
        if keep { Request::Nothing } else { Request::Close { lost_focus: false } }
    }

    /// Activates control `index`, clicked at `at_x` DIPs from the popover's left or, from the keyboard, with a
    /// slider moved by `step`.
    fn activate(&mut self, env: &Env, theme: &Theme, index: usize, at_x: Option<f32>, step: f32) -> Request {
        let Some(hit) = self.laid.hits.get(index) else { return Request::Nothing };
        match controls::action(hit, at_x.map(|x| x - PAD), step) {
            Some(action) => self.run(env, action),
            None => {
                // A text field: clicking it gives it focus.
                self.focus = Some(index);
                let _ = self.paint(env, theme);
                Request::Nothing
            }
        }
    }

    pub fn window_event(&mut self, env: &Env, theme: &Theme, event: WindowEvent) -> Request {
        match event {
            WindowEvent::Activated(false) => Request::Close { lost_focus: true },
            WindowEvent::MouseMove { x, y } => {
                let hover = self.hit_at(x, y);
                if hover != self.hover {
                    let before = self.item(self.hover).map(|(key, _)| key);
                    self.hover = hover;
                    let _ = self.paint(env, theme);
                    let after = self.item(hover);
                    if after.as_ref().map(|(key, _)| key) != before.as_ref() {
                        return Request::Pointer(after);
                    }
                }
                Request::Nothing
            }
            WindowEvent::MouseLeave => {
                if self.hover.take().is_some() {
                    let _ = self.paint(env, theme);
                }
                Request::Pointer(None)
            }
            WindowEvent::Hover { x, y } => match self.item(self.hit_at(x, y)) {
                Some((key, anchor)) => Request::Rest { key, anchor },
                None => Request::Nothing,
            },
            WindowEvent::Click { button, x, y } => {
                let index = self.hit_at(x, y);
                let click = match button {
                    MouseButton::Left => Click::Left,
                    MouseButton::Right => Click::Right,
                    MouseButton::Middle => Click::Middle,
                };
                if let Some(request) = self.item_request(index, click) {
                    return request;
                }
                match index {
                    Some(i) if button == MouseButton::Left => {
                        self.activate(env, theme, i, Some(x as f32 / self.scale()), 0.0)
                    }
                    _ => Request::Nothing,
                }
            }
            WindowEvent::Char(ch) => {
                let Some(target) = controls::typing_target(&self.laid, self.focus) else { return Request::Nothing };
                self.focus = Some(target);
                match controls::typed(&self.laid.hits[target], ch) {
                    Some(action) => env.emit(Outgoing::Action(action)),
                    None => {
                        let _ = self.paint(env, theme);
                    }
                }
                Request::Nothing
            }
            WindowEvent::Key { vk, .. }
                if let Some(actions) = self.focus.and_then(|f| controls::field_key(&self.laid.hits[f], vk)) =>
            {
                for action in actions {
                    env.emit(Outgoing::Action(action));
                }
                Request::Nothing
            }
            WindowEvent::Key { vk, modifiers } => {
                let count = self.laid.hits.len();
                let step = match vk {
                    VK_TAB if modifiers.shift => -1,
                    VK_TAB | VK_DOWN => 1,
                    VK_UP => -1,
                    _ => 0,
                };
                if step != 0 {
                    self.focus = controls::step_focus(self.focus, step, count);
                    let _ = self.paint(env, theme);
                    return Request::Nothing;
                }
                let menu = vk == VK_APPS || (vk == VK_F10 && modifiers.shift);
                if menu && let Some(request) = self.item_request(self.focus, Click::Right) {
                    return request;
                }
                if matches!(vk, VK_RETURN | VK_SPACE)
                    && let Some(request) = self.item_request(self.focus, Click::Left)
                {
                    return request;
                }
                match vk {
                    VK_ESCAPE => Request::Close { lost_focus: false },
                    VK_RETURN | VK_SPACE => match self.focus {
                        Some(i) => self.activate(env, theme, i, None, 0.0),
                        None => Request::Nothing,
                    },
                    VK_LEFT | VK_RIGHT => {
                        let delta = if vk == VK_LEFT { -SLIDER_STEP } else { SLIDER_STEP };
                        let on_slider = self
                            .focus
                            .and_then(|i| self.laid.hits.get(i))
                            .is_some_and(|h| matches!(h.target, HitTarget::Slider { .. }));
                        match self.focus {
                            Some(i) if on_slider => self.activate(env, theme, i, None, delta),
                            _ => {
                                self.focus = controls::step_focus(self.focus, delta.signum() as i32, count);
                                let _ = self.paint(env, theme);
                                Request::Nothing
                            }
                        }
                    }
                    _ => Request::Nothing,
                }
            }
            _ => Request::Nothing,
        }
    }
}

impl Drop for Popover {
    fn drop(&mut self) {
        // Previews go before the window they are drawn in.
        self.previews = Previews::default();
        self.window.destroy();
    }
}
