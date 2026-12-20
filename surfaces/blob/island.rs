//! The Blob's window: a mostly empty, click-through overlay whose shape springs between looks, and whose input
//! region follows the shape.

use mochi_core::geometry::Rect;
use mochi_glaze::{Material, Spring, Theme};
use mochi_ui::DrawOp;
use mochi_windows::composition::{Compositor, Fill, Morph};
use mochi_windows::dragdrop::DropTarget;
use mochi_windows::paint::{Painter, Surface};
use mochi_windows::window::{Window, WindowEvent, WindowKind, WindowSpec};

use crate::geometry::Placement;

/// Tightens the input region once the shape has settled after shrinking.
pub(crate) const REGION_TIMER: usize = 3;
/// About how long a spring takes to settle, ms.
const SETTLE_MS: u32 = 600;

/// One look, in physical pixels.
pub(crate) struct Look {
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    /// False draws nothing: the shape shrinks into the edge.
    pub shown: bool,
    /// Ops in DIPs from the visible box's top left.
    pub ops: Vec<DrawOp>,
    /// Width of the strip along the screen edge that keeps taking the pointer (hidden style), if any.
    pub strip: Option<f32>,
}

pub(crate) struct Island {
    pub window: Window,
    pub placement: Placement,
    morph: Morph,
    surface: Surface,
    /// The visible box of the latest look, in window pixels.
    pub boxed: Rect,
    /// The input region the latest look needs.
    region: Vec<Rect>,
    /// No look shown yet: the first one appears without a spring.
    fresh: bool,
    /// Takes drops while a Bit in the Blob wants them.
    pub drops: Option<DropTarget>,
}

impl Island {
    pub fn new(
        compositor: &Compositor,
        painter: &Painter,
        placement: Placement,
        theme: &Theme,
        handler: impl FnMut(Window, WindowEvent) + 'static,
    ) -> mochi_windows::Result<Self> {
        let spec = WindowSpec { title: "Mochi Blob", kind: WindowKind::Overlay, rect: placement.window };
        let window = Window::create(&spec, handler)?;
        let morph = Morph::new(compositor, &window, fill(theme), placement.from_bottom)?;
        let surface = painter.surface(1, 1)?;
        morph.attach(&surface)?;
        morph.set_anchor(placement.anchor.1, placement.overlap)?;
        window.set_region(Some(&[]));
        window.show();
        Ok(Self {
            window,
            placement,
            morph,
            surface,
            boxed: Rect::default(),
            region: Vec::new(),
            fresh: true,
            drops: None,
        })
    }

    /// Moves to a new place on the same edge; the next look appears there without a spring.
    pub fn move_to(&mut self, placement: Placement) -> mochi_windows::Result<()> {
        self.window.set_rect(placement.window)?;
        self.morph.set_anchor(placement.anchor.1, placement.overlap)?;
        self.placement = placement;
        self.fresh = true;
        Ok(())
    }

    pub fn set_theme(&self, theme: &Theme) -> mochi_windows::Result<()> {
        self.morph.set_fill(fill(theme))
    }

    /// Pointer, focus and scroll changes only need fresh pixels, not another spring or input region.
    pub fn repaint(&self, painter: &Painter, ops: &[DrawOp]) -> mochi_windows::Result<()> {
        painter.draw(&self.surface, ops, self.placement.scale)
    }

    /// Paints `look` and springs the shape to it (jumps when `spring` is None); fades the content in with `fade`.
    pub fn show(
        &mut self,
        painter: &Painter,
        look: &Look,
        spring: Option<Spring>,
        fade: bool,
    ) -> mochi_windows::Result<()> {
        let p = self.placement;
        if look.shown {
            self.surface.resize(look.width as u32, look.height as u32)?;
            painter.draw(&self.surface, &look.ops, p.scale)?;
        }
        let height = if look.shown { look.height } else { 0.0 };
        let shape = p.shape(look.width, height, look.radius);
        let spring = spring.filter(|_| !std::mem::take(&mut self.fresh));
        match spring {
            Some(spring) => self.morph.spring_to(shape, spring)?,
            None => self.morph.set(shape)?,
        }
        if fade && look.shown {
            self.morph.fade_in(&self.surface)?;
        }
        self.boxed = p.visible(look.width, height);
        let mut region: Vec<Rect> = Vec::new();
        if look.shown {
            region.push(self.boxed);
        }
        if let Some(width) = look.strip {
            region.push(p.strip(width));
        }
        if spring.is_some() {
            // Keep taking the pointer where the shape still is while it shrinks.
            let mut wide = self.region.clone();
            wide.extend(region.iter().copied());
            self.window.set_region(Some(&wide));
            self.window.set_timer(REGION_TIMER, SETTLE_MS);
        } else {
            self.window.set_region(Some(&region));
        }
        self.region = region;
        Ok(())
    }

    /// Fits the input region to the settled shape.
    pub fn settle(&self) {
        self.window.kill_timer(REGION_TIMER);
        self.window.set_region(Some(&self.region));
    }
}

impl Drop for Island {
    fn drop(&mut self) {
        // A window must stop taking drops before it goes.
        self.drops = None;
        self.window.destroy();
    }
}

fn fill(theme: &Theme) -> Fill {
    let surface = theme.palette.surface;
    match theme.material {
        Material::Solid => Fill::Solid(surface.with_alpha(255)),
        Material::Glass | Material::Transparent => Fill::Glass(surface.with_alpha(225)),
    }
}
