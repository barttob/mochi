//! The Blob's window: a mostly empty, click-through overlay whose shape springs between looks, and whose input
//! region follows the shape.

use mochi_core::geometry::Rect;
use mochi_glaze::{Rgba, Spring, Theme};
use mochi_ui::{DrawOp, RectF};
use mochi_windows::composition::{Compositor, Fill, Morph, Swap};
use mochi_windows::dragdrop::DropTarget;
use mochi_windows::paint::{Painter, Surface};
use mochi_windows::window::{Window, WindowEvent, WindowKind, WindowSpec};

use crate::geometry::{MARGIN, OPEN_RADIUS, Placement};

/// Tightens the input region once the shape has settled after shrinking.
pub(crate) const REGION_TIMER: usize = 3;
/// About how long a spring takes to settle, ms.
const SETTLE_MS: u32 = 600;

/// The open Blob's shadow: how dark, how far it fades out from the shape and how far down it falls, DIPs.
const SHADOW: f32 = 0.45;
const SHADOW_BLUR: f32 = 18.0;
const SHADOW_DOWN: f32 = 5.0;
/// How long the shadow takes to come or go, ms.
const SHADOW_MS: u32 = 200;

/// The shadow of a small shape with `MARGIN` around it, to be stretched: soft steps from nothing outside it to
/// `SHADOW` inside. Returns its side and the part of it that must not stretch, DIPs.
fn shadow() -> (Vec<DrawOp>, f32, f32) {
    let corner = MARGIN + OPEN_RADIUS + SHADOW_BLUR;
    let side = 2.0 * corner + 2.0;
    let bounds = RectF::new(0.0, 0.0, side, side);
    let steps = 2 * SHADOW_BLUR as i32;
    let mut covered = 0.0_f32;
    let mut ops = Vec::new();
    for step in 1..=steps {
        let along = step as f32 / steps as f32;
        let wanted = SHADOW * along * along * (3.0 - 2.0 * along);
        // Each step lies over the ones before it, so it only adds what they lack.
        let alpha = (wanted - covered) / (1.0 - covered);
        covered = wanted;
        let outside = SHADOW_BLUR - step as f32;
        let colour = Rgba::rgb(0, 0, 0).with_alpha((alpha * 255.0).round() as u8);
        let radius = (OPEN_RADIUS + outside).max(0.0);
        ops.push(DrawOp::Fill { rect: bounds.inset(MARGIN - outside), radius, colour });
    }
    (ops, side, corner)
}

/// One look, in physical pixels.
pub(crate) struct Look {
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    /// False draws nothing: the shape shrinks into the edge.
    pub shown: bool,
    /// The open Blob, not one of its closed looks.
    pub open: bool,
    /// Floats above what is behind it, with a shadow.
    pub lifted: bool,
    /// Ops in DIPs from the visible box's top left.
    pub ops: Vec<DrawOp>,
    /// Width of the strip along the screen edge that keeps taking the pointer (hidden style), if any.
    pub strip: Option<f32>,
}

pub(crate) struct Island {
    pub window: Window,
    pub placement: Placement,
    morph: Morph,
    /// The content of the latest look, and the one before it, which fades out.
    surfaces: [Surface; 2],
    current: usize,
    shadow: Surface,
    lifted: bool,
    /// The visible box of the latest look, in window pixels.
    pub boxed: Rect,
    /// Where the pointer is on the Blob, in window pixels: `boxed`, and around it while closed.
    pub reach: Vec<Rect>,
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
        let morph = Morph::new(compositor, &window, Fill::panel(theme, placement.scale), placement.from_bottom)?;
        let surfaces = [painter.surface(1, 1)?, painter.surface(1, 1)?];
        for surface in &surfaces {
            morph.attach(surface)?;
        }
        morph.cross_fade(&surfaces[1], &surfaces[0], None)?;
        morph.set_anchor(placement.anchor.1, placement.overlap)?;
        morph.set_ears(placement.ear())?;
        let shadow = painter.surface(1, 1)?;
        window.set_region(Some(&[]));
        window.show();
        let island = Self {
            window,
            placement,
            morph,
            surfaces,
            current: 0,
            shadow,
            lifted: false,
            boxed: Rect::default(),
            reach: Vec::new(),
            region: Vec::new(),
            fresh: true,
            drops: None,
        };
        island.paint_shadow(painter)?;
        Ok(island)
    }

    fn paint_shadow(&self, painter: &Painter) -> mochi_windows::Result<()> {
        let s = self.placement.scale;
        let (ops, side, corner) = shadow();
        let pixels = (side * s).round() as u32;
        self.shadow.resize(pixels, pixels)?;
        painter.draw(&self.shadow, &ops, s)?;
        self.morph.set_shadow(&self.shadow, MARGIN * s, corner * s, SHADOW_DOWN * s)
    }

    /// Moves to a new place on the same edge; the next look appears there without a spring.
    pub fn move_to(&mut self, painter: &Painter, placement: Placement, theme: &Theme) -> mochi_windows::Result<()> {
        if placement.scale != self.placement.scale {
            self.morph.set_fill(Fill::panel(theme, placement.scale))?;
        }
        self.window.set_rect(placement.window)?;
        self.morph.set_anchor(placement.anchor.1, placement.overlap)?;
        if placement.ear() != self.placement.ear() {
            self.morph.set_ears(placement.ear())?;
        }
        let rescaled = placement.scale != self.placement.scale;
        self.placement = placement;
        self.fresh = true;
        if rescaled {
            self.paint_shadow(painter)?;
        }
        Ok(())
    }

    pub fn set_theme(&self, theme: &Theme) -> mochi_windows::Result<()> {
        self.morph.set_fill(Fill::panel(theme, self.placement.scale))
    }

    /// Pointer, focus and scroll changes only need fresh pixels, not another spring or input region.
    pub fn repaint(&self, painter: &Painter, ops: &[DrawOp]) -> mochi_windows::Result<()> {
        painter.draw(&self.surfaces[self.current], ops, self.placement.scale)
    }

    /// Paints `look` and springs the shape to it (jumps when `spring` is None). With `swap` its content is another
    /// one, and takes the place of the old by that cross-fade (or at once, without a spring).
    pub fn show(
        &mut self,
        painter: &Painter,
        look: &Look,
        spring: Option<Spring>,
        swap: Option<Swap>,
    ) -> mochi_windows::Result<()> {
        let p = self.placement;
        if look.shown {
            let old = self.current;
            if swap.is_some() {
                self.current = 1 - old;
            }
            let surface = &self.surfaces[self.current];
            surface.resize(look.width as u32, look.height as u32)?;
            painter.draw(surface, &look.ops, p.scale)?;
            if swap.is_some() {
                let swap = swap.filter(|_| spring.is_some() && !self.fresh);
                self.morph.cross_fade(&self.surfaces[old], surface, swap)?;
            }
        }
        if look.lifted != self.lifted {
            self.morph.fade_shadow(look.lifted, if spring.is_some() { SHADOW_MS } else { 0 })?;
            self.lifted = look.lifted;
        }
        let height = if look.shown { look.height } else { 0.0 };
        let shape = p.shape(look.width, height, look.radius);
        let spring = spring.filter(|_| !std::mem::take(&mut self.fresh));
        match spring {
            Some(spring) => self.morph.spring_to(shape, spring)?,
            None => self.morph.set(shape)?,
        }
        self.boxed = p.visible(look.width, height);
        if spring.is_none() {
            self.put_away()?;
        }
        self.reach = if look.open { vec![self.boxed] } else { p.closed_reach(self.boxed) };
        let mut region = self.reach.clone();
        if look.open && look.shown {
            if look.lifted {
                region.push(p.with_shadow(self.boxed));
            }
            region.extend(p.ears(self.boxed).into_iter().flatten());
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

    /// Fits the input region to the settled shape, and gives back the picture that has faded out.
    pub fn settle(&self) {
        self.window.kill_timer(REGION_TIMER);
        self.window.set_region(Some(&self.region));
        if let Err(error) = self.put_away() {
            eprintln!("mochi: blob: {error}");
        }
    }

    /// Empties the pictures that are out of sight, so nothing goes on moving there: the one before the latest look,
    /// and that one too while the Blob is hidden.
    fn put_away(&self) -> mochi_windows::Result<()> {
        self.surfaces[1 - self.current].resize(1, 1)?;
        if self.boxed.height == 0 {
            self.surfaces[self.current].resize(1, 1)?;
        }
        Ok(())
    }
}

impl Drop for Island {
    fn drop(&mut self) {
        // A window must stop taking drops before it goes.
        self.drops = None;
        self.window.destroy();
    }
}
