//! The tooltip: a small, never-focused note next to the pill under the pointer.

use mochi_core::config::Edge;
use mochi_core::geometry::Rect;
use mochi_glaze::{TextSize, Theme};
use mochi_ui::{DrawOp, Node, RectF, layout};
use mochi_windows::composition::{Fill, Layer, Panel};
use mochi_windows::monitors::Monitor;
use mochi_windows::paint::Surface;
use mochi_windows::window::{Window, WindowKind, WindowSpec};

use crate::Env;
use crate::geometry;

const PAD: f32 = 8.0;
const MAX_WIDTH: f32 = 420.0;
const MAX_LINES: usize = 12;

pub(crate) struct Tooltip {
    pub owner: Option<u32>,
    window: Window,
    layer: Layer,
    surface: Surface,
    panel: Option<Panel>,
}

impl Tooltip {
    pub fn new(env: &Env) -> mochi_windows::Result<Self> {
        let spec = WindowSpec { title: "Mochi tooltip", kind: WindowKind::Overlay, rect: Rect::new(0, 0, 1, 1) };
        let window = Window::create(&spec, |_, _| {})?;
        window.set_click_through();
        let layer = Layer::attach(&env.compositor, &window)?;
        let surface = env.painter.surface(1, 1)?;
        layer.add_surface(&surface, 0.0, 0.0)?;
        Ok(Self { owner: None, window, layer, surface, panel: None })
    }

    pub fn show(
        &mut self,
        env: &Env,
        text: &str,
        anchor: Rect,
        monitor: &Monitor,
        edge: Edge,
        theme: &Theme,
    ) -> mochi_windows::Result<()> {
        let s = monitor.scale();
        let lines = text.lines().take(MAX_LINES).enumerate().map(|(i, line)| {
            if i == 0 {
                Node::text(line).bold().into()
            } else {
                Node::text(line).size(TextSize::Caption).tone(mochi_ui::Tone::Muted).into()
            }
        });
        let node = Node::Column { children: lines.collect(), gap: Some(2.0), align: mochi_ui::Align::Start };
        let gap = (6.0 * s).round() as i32;
        let room = geometry::popover_room(anchor, edge, monitor.work, gap);
        let width = MAX_WIDTH.min(room.width as f32 / s - 2.0 * PAD);
        let laid = layout(&node, width, theme, env.painter.measurer());
        let s = s.min(room.height as f32 / (laid.height + 2.0 * PAD));
        let size = (((laid.width + 2.0 * PAD) * s).ceil() as i32, ((laid.height + 2.0 * PAD) * s).ceil() as i32);
        let rect = geometry::popover_rect(anchor, size, edge, monitor.work, gap);
        let size = (rect.width, rect.height);
        self.window.set_rect(rect)?;
        let _ = self.layer.clear_panels();
        let radius = (theme.radius * 0.6).round() * s;
        let fill = Fill::Solid(theme.palette.surface.with_alpha(245));
        self.panel = Some(self.layer.add_panel(0.0, 0.0, size.0 as f32, size.1 as f32, radius, fill)?);
        let (w, h) = (size.0.max(1) as u32, size.1.max(1) as u32);
        if self.surface.size() != (w, h) {
            self.surface.resize(w, h)?;
        }
        let mut ops: Vec<DrawOp> = laid.ops.into_iter().map(|op| op.offset(PAD, PAD)).collect();
        let bounds = RectF::new(0.0, 0.0, size.0 as f32 / s, size.1 as f32 / s);
        ops.push(DrawOp::Stroke {
            rect: bounds.inset(0.5),
            radius: radius / s,
            colour: theme.palette.border,
            width: 1.0,
        });
        env.painter.draw(&self.surface, &ops, s)?;
        self.window.show();
        self.window.raise();
        Ok(())
    }

    pub fn hide(&mut self) {
        self.owner = None;
        self.window.hide();
    }
}

impl Drop for Tooltip {
    fn drop(&mut self) {
        self.window.destroy();
    }
}
