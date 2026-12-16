//! A Bit's open look in a popover next to its pill: focusable, keyboard-driven, closed by Escape or by clicking
//! elsewhere.

use mochi_core::command::{Action, Invocation};
use mochi_core::config::Edge;
use mochi_core::geometry::Rect;
use mochi_glaze::{Material, Theme};
use mochi_ui::{DrawOp, Hit, HitTarget, Laid, Node, RectF, layout};
use mochi_windows::composition::{Fill, Layer, Panel};
use mochi_windows::monitors::Monitor;
use mochi_windows::paint::Surface;
use mochi_windows::window::{MouseButton, Window, WindowEvent, WindowKind, WindowSpec};

use crate::geometry;
use crate::{Env, Outgoing, Target};

/// Space between the popover's edge and its content, DIPs.
const PAD: f32 = 14.0;
const MAX_WIDTH: f32 = 380.0;
/// Space between the Bar and the popover, DIPs.
const GAP: f32 = 8.0;
/// How far a slider moves per arrow key.
const SLIDER_STEP: f32 = 0.05;

const VK_TAB: u16 = 0x09;
const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_SPACE: u16 = 0x20;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;

pub(crate) enum Request {
    Nothing,
    Close { lost_focus: bool },
}

pub(crate) struct Popover {
    pub id: u32,
    pub bar: u32,
    pub pill: usize,
    /// Reopen the Bar's keyboard focus when this closes.
    pub return_to_bar: bool,
    bit_id: String,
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
}

impl Popover {
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        env: &Env,
        id: u32,
        bar: u32,
        pill: usize,
        bit_id: String,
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
            return_to_bar: false,
            bit_id,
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
        self.paint(env, theme)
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
        let mut ops = Vec::new();
        for (i, hit) in self.laid.hits.iter().enumerate() {
            if (self.hover == Some(i) || self.focus == Some(i)) && matches!(hit.target, HitTarget::Action(_)) {
                ops.push(DrawOp::Fill { rect: hit.rect.offset(PAD, PAD), radius, colour: p.raised });
            }
        }
        ops.extend(self.laid.ops.iter().cloned().map(|op| op.offset(PAD, PAD)));
        if let Some(hit) = self.focus.and_then(|f| self.laid.hits.get(f)) {
            ops.push(DrawOp::Stroke {
                rect: hit.rect.offset(PAD, PAD).inset(-1.0),
                radius,
                colour: p.focus,
                width: 2.0,
            });
        }
        ops.push(DrawOp::Stroke { rect: bounds.inset(0.5), radius: theme.radius, colour: p.border, width: 1.0 });
        env.painter.draw(&self.surface, &ops, s)
    }

    fn hit_at(&self, x: i32, y: i32) -> Option<usize> {
        let s = self.scale();
        self.laid.hit_at(x as f32 / s - PAD, y as f32 / s - PAD).map(|(i, _)| i)
    }

    /// Actions that leave the Bit's own world close the popover; ones that change what it shows keep it open.
    fn keeps_open(&self, action: &Action) -> bool {
        match action {
            Action::Command(invocation) => {
                let own = invocation.name.starts_with(&format!("bit.{}.", self.bit_id));
                own || !(invocation.name.starts_with("power.") || invocation.name.starts_with("window."))
            }
            Action::Open(_) | Action::Run(_) => false,
        }
    }

    fn run(&self, env: &Env, action: Action) -> Request {
        let keep = self.keeps_open(&action);
        env.emit(Outgoing::Action(action));
        if keep { Request::Nothing } else { Request::Close { lost_focus: false } }
    }

    fn slider_action(command: &str, value: f32) -> Action {
        Action::Command(Invocation::with_arg(command, format!("{:.3}", value.clamp(0.0, 1.0))))
    }

    fn activate(&mut self, env: &Env, index: usize, at_x: Option<f32>) -> Request {
        let Some(Hit { target, .. }) = self.laid.hits.get(index).cloned() else { return Request::Nothing };
        match target {
            HitTarget::Action(action) => self.run(env, action),
            HitTarget::Slider { track, command, value } => {
                let value = match at_x {
                    Some(x) => (x - PAD - track.x) / track.w.max(1.0),
                    None => value,
                };
                self.run(env, Self::slider_action(&command, value))
            }
        }
    }

    pub fn window_event(&mut self, env: &Env, theme: &Theme, event: WindowEvent) -> Request {
        match event {
            WindowEvent::Activated(false) => Request::Close { lost_focus: true },
            WindowEvent::MouseMove { x, y } => {
                let hover = self.hit_at(x, y);
                if hover != self.hover {
                    self.hover = hover;
                    let _ = self.paint(env, theme);
                }
                Request::Nothing
            }
            WindowEvent::MouseLeave => {
                if self.hover.take().is_some() {
                    let _ = self.paint(env, theme);
                }
                Request::Nothing
            }
            WindowEvent::Click { button: MouseButton::Left, x, y } => match self.hit_at(x, y) {
                Some(i) => self.activate(env, i, Some(x as f32 / self.scale())),
                None => Request::Nothing,
            },
            WindowEvent::Key { vk, modifiers } => {
                let count = self.laid.hits.len();
                let step = match vk {
                    VK_TAB if modifiers.shift => -1,
                    VK_TAB | VK_DOWN => 1,
                    VK_UP => -1,
                    _ => 0,
                };
                if step != 0 {
                    self.focus = geometry::step_focus(self.focus, step, count);
                    let _ = self.paint(env, theme);
                    return Request::Nothing;
                }
                match vk {
                    VK_ESCAPE => Request::Close { lost_focus: false },
                    VK_RETURN | VK_SPACE => match self.focus {
                        Some(i) => self.activate(env, i, None),
                        None => Request::Nothing,
                    },
                    VK_LEFT | VK_RIGHT => {
                        let delta = if vk == VK_LEFT { -SLIDER_STEP } else { SLIDER_STEP };
                        match self.focus.and_then(|i| self.laid.hits.get(i)).map(|h| h.target.clone()) {
                            Some(HitTarget::Slider { command, value, .. }) => {
                                self.run(env, Self::slider_action(&command, value + delta))
                            }
                            _ => {
                                self.focus = geometry::step_focus(self.focus, delta.signum() as i32, count);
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
        self.window.destroy();
    }
}
