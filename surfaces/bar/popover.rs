//! A Bit's open look, or the look of one of its items, in a popover next to its pill or item: focusable,
//! keyboard-driven, closed by Escape or by clicking elsewhere.

use mochi_bits::Click;
use mochi_core::command::{Action, Outgoing};
use mochi_core::config::Edge;
use mochi_core::geometry::Rect;
use mochi_glaze::Theme;
use mochi_ui::aloud::{self, Scene, Spot, Wish};
use mochi_ui::controls::{self, SLIDER_STEP};
use mochi_ui::{DrawOp, HitTarget, Laid, Node, RectF, layout};
use mochi_windows::composition::{Fill, Layer, Panel};
use mochi_windows::monitors::Monitor;
use mochi_windows::paint::Surface;
use mochi_windows::window::{MouseButton, Window, WindowEvent, WindowKind, WindowSpec};

use crate::geometry;
use crate::{Env, Target};
use mochi_windows::thumbnails::Previews;

/// Space between the popover's edge and its content, DIPs.
const PAD: f32 = 14.0;
const MAX_WIDTH: f32 = 380.0;
/// Space between the Bar and the popover, DIPs.
const GAP: f32 = 8.0;

const VK_TAB: u16 = 0x09;
const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_SPACE: u16 = 0x20;
const VK_PRIOR: u16 = 0x21;
const VK_NEXT: u16 = 0x22;
const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const VK_APPS: u16 = 0x5D;
const VK_F10: u16 = 0x79;

/// Keep the entire focused control (or the top of an oversized one) in the viewport.
fn scroll_for(offset: f32, viewport: f32, height: f32, focus: Option<RectF>) -> f32 {
    let offset = match focus {
        Some(r) => offset.max(r.bottom() - viewport).min(r.y),
        None => offset,
    };
    offset.clamp(0.0, (height - viewport).max(0.0))
}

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
    /// What screen readers call it: its Bit's name.
    name: String,
    /// Reopen the Bar's keyboard focus when this closes.
    pub return_to_bar: bool,
    window: Window,
    layer: Layer,
    surface: Surface,
    panel: Option<Panel>,
    laid: Laid,
    slider: Option<controls::SliderDrag>,
    field: controls::Field,
    focus: Option<usize>,
    hover: Option<usize>,
    /// The row with quiet buttons under the pointer.
    row: Option<RectF>,
    /// Pointer in screen pixels, so a moving or scrolling popover can hit-test again.
    pointer: Option<(i32, i32)>,
    scroll: f32,
    pub anchor: Rect,
    /// The closed item's key, distinct from the look's key (e.g. an app vs its jump list).
    pub anchor_item: Option<String>,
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
        name: String,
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
            name,
            return_to_bar: false,
            window,
            layer,
            surface,
            panel: None,
            laid: Laid::default(),
            slider: None,
            field: controls::Field::default(),
            focus: None,
            hover: None,
            row: None,
            pointer: None,
            scroll: 0.0,
            anchor,
            anchor_item: None,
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
        let gap = (GAP * s).round() as i32;
        let room = geometry::popover_room(self.anchor, self.edge, self.monitor.work, gap);
        let width = MAX_WIDTH.min(room.width as f32 / s - 2.0 * PAD);
        let laid = layout(content, width, theme, env.painter.measurer());
        self.focus = controls::remap_focus(&self.laid, &laid, self.focus);
        if self.slider.as_mut().is_some_and(|drag| !drag.remap(&self.laid, &laid)) {
            self.slider = None;
            self.window.release_capture();
        }
        self.laid = laid;
        let size =
            (((self.laid.width + 2.0 * PAD) * s).ceil() as i32, ((self.laid.height + 2.0 * PAD) * s).ceil() as i32);
        let rect = geometry::popover_rect(self.anchor, size, self.edge, self.monitor.work, gap);
        let old = self.window.rect();
        if old != rect {
            self.window.set_rect(rect)?;
        }
        if old.width != rect.width || old.height != rect.height || self.panel.is_none() {
            let _ = self.layer.clear_panels();
            let fill = Fill::panel(theme, s);
            self.panel =
                Some(self.layer.add_panel(0.0, 0.0, rect.width as f32, rect.height as f32, theme.radius * s, fill)?);
        }
        self.draw(env, theme, true)
    }

    fn paint(&mut self, env: &Env, theme: &Theme) -> mochi_windows::Result<()> {
        self.draw(env, theme, false)
    }

    fn draw(&mut self, env: &Env, theme: &Theme, changed: bool) -> mochi_windows::Result<()> {
        let s = self.scale();
        let (w, h) = self.window.client_size();
        let size = (w.max(1) as u32, h.max(1) as u32);
        if self.surface.size() != size {
            self.surface.resize(size.0, size.1)?;
        }
        let p = &theme.palette;
        let bounds = RectF::new(0.0, 0.0, w as f32 / s, h as f32 / s);
        let radius = (theme.radius * 0.6).round();
        let viewport = (bounds.h - 2.0 * PAD).max(1.0);
        let focus = self.focus.map(|i| self.laid.hits[i].rect);
        let scroll = scroll_for(self.scroll, viewport, self.laid.height, focus);
        let sync = changed || scroll != self.scroll;
        self.scroll = scroll;
        if sync {
            let origin = self.rect();
            self.hover = self.pointer.and_then(|(x, y)| self.hit_at(x - origin.x, y - origin.y));
            self.row = self.pointer.and_then(|(x, y)| self.row_at(x - origin.x, y - origin.y));
        }
        let offset = (PAD, PAD - scroll);
        let mut ops = controls::draw(&self.laid, self.hover, self.row, self.focus, offset, radius, theme);
        self.field.draw(&self.laid, self.focus, &mut ops, offset, theme, env.painter.measurer());
        if let Some(drag) = &self.slider {
            drag.preview(&self.laid, &mut ops, offset, theme);
        }
        if self.laid.height > viewport {
            let thumb = (viewport * viewport / self.laid.height).max(16.0).min(viewport);
            let y = PAD + (viewport - thumb) * scroll / (self.laid.height - viewport);
            let rect = RectF::new(bounds.w - 7.0, y, 3.0, thumb);
            ops.push(DrawOp::Fill { rect, radius: 1.5, colour: p.text_muted.with_alpha(160) });
        }
        ops.extend(DrawOp::border(bounds, theme.radius, theme));
        ops.splice(0..0, DrawOp::wash(bounds, theme.radius, theme));
        for op in &mut ops {
            // The panel is drawn under the content and does not clip it.
            if let DrawOp::Glow { within, .. } = op {
                *within = Some((bounds, theme.radius));
            }
        }
        env.painter.draw(&self.surface, &ops, s)?;
        if sync {
            self.previews.sync(&self.window, &ops, s);
        }
        self.window.tell(|| self.scene());
        Ok(())
    }

    fn scene(&self) -> Scene {
        let mut scene = Scene::window(&self.name);
        let (s, (w, h)) = (self.scale(), self.window.client_size());
        let clip = RectF::new(0.0, PAD, w as f32 / s, h as f32 / s - 2.0 * PAD);
        let spot = Spot { offset: (PAD, PAD - self.scroll), scale: s, clip: Some(clip), ..Spot::default() };
        scene.add(&self.laid, &spot, self.focus);
        scene
    }

    /// Does what a screen reader wants with a control.
    fn heard(&mut self, env: &Env, theme: &Theme) -> Request {
        self.window.tell(|| self.scene());
        let Some((id, act)) = self.window.take_act() else { return Request::Nothing };
        match aloud::wish(&self.laid, 0, id, &act) {
            Some(Wish::Focus(index)) => {
                self.focus = Some(index);
                let _ = self.paint(env, theme);
                Request::Nothing
            }
            Some(Wish::Press(index)) => {
                self.focus = Some(index);
                let item = self.item_request(Some(index), Click::Left);
                item.unwrap_or_else(|| self.activate(env, theme, index, None, 0.0))
            }
            Some(Wish::Run(action)) => self.run(env, action),
            None => Request::Nothing,
        }
    }

    fn scroll_by(&mut self, env: &Env, theme: &Theme, delta: f32) {
        let viewport = (self.rect().height as f32 / self.scale() - 2.0 * PAD).max(1.0);
        let next = scroll_for(self.scroll + delta, viewport, self.laid.height, None);
        if next != self.scroll {
            self.focus = None;
            self.scroll = next;
            let _ = self.draw(env, theme, true);
        }
    }

    fn hit_at(&self, x: i32, y: i32) -> Option<usize> {
        let s = self.scale();
        self.laid.hit_at(x as f32 / s - PAD, y as f32 / s - PAD + self.scroll).map(|(i, _)| i)
    }

    fn row_at(&self, x: i32, y: i32) -> Option<RectF> {
        let s = self.scale();
        self.laid.row_at(x as f32 / s - PAD, y as f32 / s - PAD + self.scroll)
    }

    /// The key of control `index` and where it is on screen, when it is an item.
    fn item(&self, index: Option<usize>) -> Option<(String, Rect)> {
        let hit = self.laid.hits.get(index?)?;
        let key = controls::item_key(hit)?;
        Some((key.to_string(), self.to_screen(hit.rect)))
    }

    pub fn item_anchor(&self, key: &str) -> Option<Rect> {
        let hit = self.laid.hits.iter().find(|h| controls::item_key(h) == Some(key))?;
        Some(self.to_screen(hit.rect))
    }

    fn to_screen(&self, rect: RectF) -> Rect {
        let s = self.scale();
        let origin = self.window.rect();
        let r = rect.offset(PAD, PAD - self.scroll);
        let (x, y) = ((r.x * s).round() as i32, (r.y * s).round() as i32);
        Rect::new(origin.x + x, origin.y + y, (r.right() * s).round() as i32 - x, (r.bottom() * s).round() as i32 - y)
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
            WindowEvent::Reader => self.heard(env, theme),
            WindowEvent::MouseDown { button: MouseButton::Left, x, y, press } => {
                let (index, at) = (self.hit_at(x, y), x as f32 / self.scale() - PAD);
                if self.field.press(&self.laid, &mut self.focus, index, at, press, env.painter.measurer()) {
                    self.window.capture();
                    let _ = self.paint(env, theme);
                    return Request::Nothing;
                }
                self.slider = index.and_then(|i| controls::SliderDrag::begin(&self.laid, i, at));
                if self.slider.is_some() {
                    self.window.capture();
                    let _ = self.paint(env, theme);
                }
                Request::Nothing
            }
            WindowEvent::Click { button: MouseButton::Left, .. }
            | WindowEvent::MouseDown { .. }
            | WindowEvent::CaptureLost
                if self.field.release() =>
            {
                self.window.release_capture();
                Request::Nothing
            }
            WindowEvent::Hover { .. } if self.field.is_held() => Request::Nothing,
            WindowEvent::Click { button: MouseButton::Left, x, y } if let Some(drag) = self.slider.take() => {
                self.window.release_capture();
                self.hover = self.hit_at(x, y);
                if !drag.is_timeline(&self.laid) {
                    let _ = self.paint(env, theme);
                }
                match drag.finish(&self.laid, x as f32 / self.scale() - PAD) {
                    Some(action) => self.run(env, action),
                    None => Request::Nothing,
                }
            }
            WindowEvent::CaptureLost | WindowEvent::Key { vk: VK_ESCAPE, .. } | WindowEvent::MouseDown { .. }
                if self.slider.take().is_some() =>
            {
                self.window.release_capture();
                let _ = self.paint(env, theme);
                Request::Nothing
            }
            WindowEvent::Hover { .. } | WindowEvent::Wheel { .. } | WindowEvent::Key { .. } | WindowEvent::Char(_)
                if self.slider.is_some() =>
            {
                Request::Nothing
            }
            WindowEvent::MouseMove { x, y } => {
                let origin = self.rect();
                self.pointer = Some((origin.x + x, origin.y + y));
                let at = x as f32 / self.scale() - PAD;
                if let Some(changed) = self.field.drag(&self.laid, self.focus, at, env.painter.measurer()) {
                    if changed {
                        let _ = self.paint(env, theme);
                    }
                    return Request::Nothing;
                }
                if let Some(drag) = &mut self.slider {
                    if drag.move_to(at) {
                        let _ = self.paint(env, theme);
                    }
                    return Request::Nothing;
                }
                let (hover, row) = (self.hit_at(x, y), self.row_at(x, y));
                self.window.set_text_cursor(hover.is_some_and(|i| controls::is_input(&self.laid.hits[i])));
                if hover != self.hover || row != self.row {
                    let before = self.item(self.hover).map(|(key, _)| key);
                    (self.hover, self.row) = (hover, row);
                    let _ = self.paint(env, theme);
                    let after = self.item(hover);
                    if after.as_ref().map(|(key, _)| key) != before.as_ref() {
                        return Request::Pointer(after);
                    }
                }
                Request::Nothing
            }
            WindowEvent::MouseLeave => {
                self.pointer = None;
                if self.hover.take().is_some() | self.row.take().is_some() {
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
            WindowEvent::Wheel { delta, .. } => {
                self.scroll_by(env, theme, -delta as f32 * 48.0 / 120.0);
                Request::Nothing
            }
            WindowEvent::Char(ch) => {
                let Some(target) = controls::character_target(&self.laid, self.focus, ch) else {
                    return Request::Nothing;
                };
                self.focus = Some(target);
                match self.field.type_char(&mut self.laid, target, ch) {
                    Some(action) => env.emit(Outgoing::Action(action)),
                    None => {
                        let _ = self.paint(env, theme);
                    }
                }
                Request::Nothing
            }
            WindowEvent::Key { vk, modifiers }
                if let Some(actions) = self.field.key(&mut self.laid, &mut self.focus, vk, modifiers, &self.window) =>
            {
                if actions.is_empty() {
                    let _ = self.paint(env, theme);
                }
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
                    VK_HOME | VK_END if count > 0 => {
                        self.focus = Some(if vk == VK_HOME { 0 } else { count - 1 });
                        let _ = self.paint(env, theme);
                        Request::Nothing
                    }
                    VK_PRIOR | VK_NEXT | VK_HOME | VK_END => {
                        let page = (self.rect().height as f32 / self.scale() - 2.0 * PAD).max(1.0);
                        let delta = match vk {
                            VK_PRIOR => -page,
                            VK_NEXT => page,
                            VK_HOME => -self.laid.height,
                            _ => self.laid.height,
                        };
                        self.scroll_by(env, theme, delta);
                        Request::Nothing
                    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_scroll_follows_focus_and_clamps_when_a_list_shrinks() {
        let row = |top| Some(RectF::new(0.0, top, 180.0, 40.0));
        assert_eq!(scroll_for(0.0, 200.0, 700.0, row(660.0)), 500.0);
        assert_eq!(scroll_for(500.0, 200.0, 700.0, row(480.0)), 480.0);
        assert_eq!(scroll_for(480.0, 200.0, 700.0, row(520.0)), 480.0);
        assert_eq!(scroll_for(480.0, 200.0, 700.0, row(0.0)), 0.0);
        assert_eq!(scroll_for(480.0, 200.0, 260.0, None), 60.0);
        assert_eq!(scroll_for(60.0, 200.0, 120.0, None), 0.0);
    }
}
