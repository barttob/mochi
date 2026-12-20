//! The peek: a never-focused window beside an item the pointer rests on, holding its Bit's `item_peek` look (live
//! previews, buttons), plus `Previews`, which puts live window previews in any window's thumbnail boxes.

use mochi_core::command::Action;
use mochi_core::config::Edge;
use mochi_core::geometry::Rect;
use mochi_glaze::{Material, Theme};
use mochi_ui::{DrawOp, HitTarget, Laid, Node, RectF, controls, grid, layout};
use mochi_windows::composition::{Fill, Layer, Panel};
use mochi_windows::monitors::Monitor;
use mochi_windows::paint::Surface;
use mochi_windows::thumbnails::Thumbnail;
use mochi_windows::toplevel::WindowId;
use mochi_windows::window::{MouseButton, Window, WindowEvent, WindowKind, WindowSpec};

use crate::geometry;
use crate::{Env, Target};

/// Space between the peek's edge and its content, DIPs.
const PAD: f32 = 8.0;
const MAX_WIDTH: f32 = 720.0;
/// Space between the peek and what it is beside, DIPs.
const GAP: f32 = 6.0;
/// The timer that closes the peek once the pointer has left both it and its item.
pub(crate) const LEAVE_TIMER: usize = 1;
/// How long the pointer may be away from the item and the peek before the peek closes, ms.
pub(crate) const LEAVE_MS: u32 = 300;

/// Live previews in one window, one per `DrawOp::Thumbnail` it draws.
#[derive(Default)]
pub(crate) struct Previews(Vec<(isize, Thumbnail)>);

impl Previews {
    /// Shows a preview in every thumbnail box of `ops` (DIPs from `host`'s top left, at `scale`), fitted to its
    /// window's shape and centred, keeping the previews already registered and removing the rest.
    pub fn sync(&mut self, host: &Window, ops: &[DrawOp], scale: f32) {
        let mut old = std::mem::take(&mut self.0);
        let mut height = None;
        for op in ops {
            let DrawOp::Thumbnail { rect, window } = op else { continue };
            let cell = px(*rect, scale);
            if cell.bottom() <= 0 || cell.y >= *height.get_or_insert_with(|| host.client_size().1) {
                continue;
            }
            let thumbnail = match old.iter().position(|(w, _)| w == window) {
                Some(i) => old.swap_remove(i).1,
                None => match Thumbnail::register(host, WindowId::from_raw(*window)) {
                    Ok(thumbnail) => thumbnail,
                    // The window closed meanwhile; its box stays empty until the look changes.
                    Err(_) => continue,
                },
            };
            let (w, h) = thumbnail.source_size().unwrap_or((cell.width, cell.height));
            if thumbnail.show(grid::fit(w, h, cell)).is_ok() {
                self.0.push((*window, thumbnail));
            }
        }
    }
}

/// Physical pixels covered by a DIP rectangle.
fn px(r: RectF, scale: f32) -> Rect {
    let (x, y) = ((r.x * scale).round() as i32, (r.y * scale).round() as i32);
    Rect::new(x, y, (r.right() * scale).round() as i32 - x, (r.bottom() * scale).round() as i32 - y)
}

/// Where a peek goes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Place {
    /// Off a Bar along `edge`, at an item on it (screen pixels).
    Bar { anchor: Rect, edge: Edge },
    /// Beside a popover at `owner`, level with an item in it.
    Beside { anchor: Rect, owner: Rect },
}

pub(crate) enum Request {
    Nothing,
    /// The pointer is over the peek.
    Inside,
    /// The pointer left the peek.
    Left,
    /// The pointer stayed away long enough: close.
    Elapsed,
    /// A button was clicked: run this and close.
    Run(Action),
    /// An item in the peek was clicked, at this screen rectangle.
    Item {
        key: String,
        click: mochi_bits::Click,
        anchor: Rect,
    },
}

pub(crate) struct Peek {
    pub id: u32,
    window: Window,
    layer: Layer,
    surface: Surface,
    panel: Option<Panel>,
    laid: Laid,
    hover: Option<usize>,
    previews: Previews,
    scale: f32,
    /// Last pointer position in screen pixels while over the peek.
    pointer: Option<(i32, i32)>,
}

impl Peek {
    pub fn new(env: &Env, id: u32) -> mochi_windows::Result<Self> {
        let spec = WindowSpec { title: "Mochi peek", kind: WindowKind::Overlay, rect: Rect::new(0, 0, 1, 1) };
        let window = Window::create(&spec, env.handler(Target::Peek(id)))?;
        let layer = Layer::attach(&env.compositor, &window)?;
        let surface = env.painter.surface(1, 1)?;
        layer.add_surface(&surface, 0.0, 0.0)?;
        Ok(Self {
            id,
            window,
            layer,
            surface,
            panel: None,
            laid: Laid::default(),
            hover: None,
            previews: Previews::default(),
            scale: 1.0,
            pointer: None,
        })
    }

    /// Shows `content` at `place` on `monitor`; `reveal` slides it in (when motion is on).
    pub fn show(
        &mut self,
        env: &Env,
        content: &Node,
        place: &Place,
        monitor: &Monitor,
        theme: &Theme,
        reveal: bool,
    ) -> mochi_windows::Result<()> {
        let s = monitor.scale();
        let gap = (GAP * s).round() as i32;
        let place_rect = |size| match place {
            Place::Bar { anchor, edge } => geometry::popover_rect(*anchor, size, *edge, monitor.work, gap),
            Place::Beside { anchor, owner } => geometry::beside(*anchor, *owner, size, monitor.work, gap),
        };
        let room = place_rect((monitor.work.width, monitor.work.height));
        let width = MAX_WIDTH.min(room.width as f32 / s - 2.0 * PAD);
        self.laid = layout(content, width, theme, env.painter.measurer());
        let s = s.min(room.height as f32 / (self.laid.height + 2.0 * PAD));
        let rect = place_rect((
            ((self.laid.width + 2.0 * PAD) * s).ceil() as i32,
            ((self.laid.height + 2.0 * PAD) * s).ceil() as i32,
        ));
        let old = self.window.rect();
        let resized = old.width != rect.width || old.height != rect.height || self.scale != s;
        self.scale = s;
        if old != rect {
            self.window.set_rect(rect)?;
        }
        self.hover = self.pointer.and_then(|(x, y)| self.hit_at(x - rect.x, y - rect.y));
        if resized || self.panel.is_none() {
            let _ = self.layer.clear_panels();
            let surface = theme.palette.surface;
            let fill = match theme.material {
                Material::Solid => Fill::Solid(surface.with_alpha(255)),
                _ => Fill::Glass(surface.with_alpha(215)),
            };
            let radius = (theme.radius * 0.8).round() * s;
            self.panel = Some(self.layer.add_panel(0.0, 0.0, rect.width as f32, rect.height as f32, radius, fill)?);
        }
        self.paint(env, theme, true)?;
        if reveal && theme.motion {
            let from = match place {
                Place::Bar { edge: Edge::Top, .. } => -6.0 * s,
                Place::Bar { edge: Edge::Bottom, .. } => 6.0 * s,
                _ => 0.0,
            };
            let _ = self.layer.reveal(from, theme.springs.open);
        }
        self.window.show();
        self.window.raise();
        Ok(())
    }

    fn paint(&mut self, env: &Env, theme: &Theme, sync_previews: bool) -> mochi_windows::Result<()> {
        let s = self.scale;
        let (w, h) = self.window.client_size();
        let size = (w.max(1) as u32, h.max(1) as u32);
        if self.surface.size() != size {
            self.surface.resize(size.0, size.1)?;
        }
        let p = &theme.palette;
        let bounds = RectF::new(0.0, 0.0, w as f32 / s, h as f32 / s);
        let radius = (theme.radius * 0.6).round();
        let mut ops = controls::draw(&self.laid, self.hover, None, (PAD, PAD), radius, p);
        ops.push(DrawOp::Stroke {
            rect: bounds.inset(0.5),
            radius: (theme.radius * 0.8).round(),
            colour: p.border,
            width: 1.0,
        });
        env.painter.draw(&self.surface, &ops, s)?;
        if sync_previews {
            self.previews.sync(&self.window, &ops, s);
        }
        Ok(())
    }

    pub fn inside(&self) -> bool {
        self.pointer.is_some()
    }

    /// Starts the countdown that closes the peek, or stops it.
    pub fn leaving(&self, leaving: bool) {
        if leaving {
            self.window.set_timer(LEAVE_TIMER, LEAVE_MS);
        } else {
            self.window.kill_timer(LEAVE_TIMER);
        }
    }

    fn hit_at(&self, x: i32, y: i32) -> Option<usize> {
        let s = self.scale;
        self.laid.hit_at(x as f32 / s - PAD, y as f32 / s - PAD).map(|(i, _)| i)
    }

    pub fn window_event(&mut self, env: &Env, theme: &Theme, event: WindowEvent) -> Request {
        match event {
            WindowEvent::MouseMove { x, y } => {
                let origin = self.window.rect();
                let entered = self.pointer.replace((origin.x + x, origin.y + y)).is_none();
                let hover = self.hit_at(x, y);
                if hover != self.hover {
                    self.hover = hover;
                    let _ = self.paint(env, theme, false);
                }
                if entered { Request::Inside } else { Request::Nothing }
            }
            WindowEvent::MouseLeave => {
                self.pointer = None;
                if self.hover.take().is_some() {
                    let _ = self.paint(env, theme, false);
                }
                Request::Left
            }
            WindowEvent::Timer(LEAVE_TIMER) => {
                self.window.kill_timer(LEAVE_TIMER);
                Request::Elapsed
            }
            WindowEvent::Click { button, x, y } => {
                let Some(hit) = self.hit_at(x, y).and_then(|i| self.laid.hits.get(i)) else { return Request::Nothing };
                if let HitTarget::Item { key } = &hit.target {
                    let click = match button {
                        MouseButton::Left => mochi_bits::Click::Left,
                        MouseButton::Right => mochi_bits::Click::Right,
                        MouseButton::Middle => mochi_bits::Click::Middle,
                    };
                    let s = self.scale;
                    let origin = self.window.rect();
                    let r = px(hit.rect.offset(PAD, PAD), s);
                    let anchor = Rect::new(origin.x + r.x, origin.y + r.y, r.width, r.height);
                    return Request::Item { key: key.clone(), click, anchor };
                }
                if button != MouseButton::Left {
                    return Request::Nothing;
                }
                let at_x = x as f32 / self.scale - PAD;
                match controls::action(hit, Some(at_x), 0.0) {
                    Some(action) => Request::Run(action),
                    None => Request::Nothing,
                }
            }
            _ => Request::Nothing,
        }
    }
}

impl Drop for Peek {
    fn drop(&mut self) {
        // Previews go before the window they are drawn in.
        self.previews = Previews::default();
        self.window.destroy();
    }
}
