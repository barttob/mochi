//! Windows.UI.Composition on a Win32 window: rounded glass or solid panels, and a shape that Windows springs between
//! sizes by itself.
//!
//! Springs and the clip that follows the shape run inside the system compositor, so Mochi does no work per frame.

mod blur;
mod ear;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mochi_glaze::{Material, Rgba, Spring, Theme};
use windows::Foundation::{IReference, PropertyValue, TimeSpan};
use windows::System::DispatcherQueueController;
use windows::UI::Color;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{CompositionPropertySet, CompositionStretch, ContainerVisual, SpriteVisual};
use windows::Win32::Foundation::TRUE;
use windows::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmFlush, DwmSetWindowAttribute};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::core::{Interface, h};
use windows_numerics::{Vector2, Vector3};

use crate::window::Window;

/// The compositor of the calling thread. Create one per UI thread, before any panels.
#[derive(Clone)]
pub struct Compositor {
    blur: Rc<blur::Blur>,
    inner: windows::UI::Composition::Compositor,
    _queue: DispatcherQueueController,
}

impl Compositor {
    pub fn for_current_thread() -> crate::Result<Self> {
        let options = DispatcherQueueOptions {
            dwSize: size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_STA,
        };
        let queue = unsafe { CreateDispatcherQueueController(options)? };
        Ok(Self { blur: Rc::default(), inner: windows::UI::Composition::Compositor::new()?, _queue: queue })
    }

    pub(crate) fn inner(&self) -> &windows::UI::Composition::Compositor {
        &self.inner
    }
}

/// How one attached surface takes the place of another in a `Morph`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Swap {
    /// The old one goes first and the new one comes slightly later, so the two are not read at once: for looks that
    /// have nothing in common.
    InTurn,
    /// The new one comes in over the old one, which starts to go slightly later: what both show hardly changes. Much
    /// later, and the light of both would add up to a flash.
    Over,
}

/// Where a `Morph` is and how big, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// The x of the centre of its anchored side, in the window.
    pub centre: f32,
    pub width: f32,
    pub height: f32,
    pub radius: f32,
}

/// A rounded shape that Windows springs between sizes, filled with glass or a colour, with one painted surface in
/// it. The shape grows from its anchored side: down from its top edge, or up from its bottom edge. The surface stays
/// centred across the shape, `inset` pixels from the anchored side, and is clipped by the shape. It can have ears that
/// join it to the screen edge, and a shadow.
pub struct Morph {
    compositor: Compositor,
    root: ContainerVisual,
    shadow: SpriteVisual,
    shape: ContainerVisual,
    ears: RefCell<Vec<ContainerVisual>>,
    filled: Cell<Fill>,
    fill: ContainerVisual,
    props: CompositionPropertySet,
    from_bottom: bool,
    target: DesktopWindowTarget,
}

impl Morph {
    pub fn new(compositor: &Compositor, window: &Window, fill: Fill, from_bottom: bool) -> crate::Result<Self> {
        let c = &compositor.inner;
        let target = compositor.target(window)?;
        let one = Vector2 { X: 1.0, Y: 1.0 };
        let root = c.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(one)?;
        target.SetRoot(&root)?;

        let shape = c.CreateContainerVisual()?;
        shape.SetAnchorPoint(Vector2 { X: 0.5, Y: if from_bottom { 1.0 } else { 0.0 } })?;
        let fill_visual = c.CreateContainerVisual()?;
        fill_visual.SetRelativeSizeAdjustment(one)?;
        shape.Children()?.InsertAtBottom(&fill_visual)?;
        let shadow = c.CreateSpriteVisual()?;
        shadow.SetOpacity(0.0)?;
        root.Children()?.InsertAtBottom(&shadow)?;
        root.Children()?.InsertAtTop(&shape)?;

        // The clip follows the shape's size, and its radius never exceeds half the shorter side, so the shape morphs
        // between pill and rounded panel with only Size and radius being animated.
        let props = c.CreatePropertySet()?;
        props.InsertScalar(h!("radius"), 0.0)?;
        props.InsertScalar(h!("inset"), 0.0)?;
        let geometry = c.CreateRoundedRectangleGeometry()?;
        let size = c.CreateExpressionAnimationWithExpression(h!("shape.Size"))?;
        size.SetReferenceParameter(h!("shape"), &shape)?;
        geometry.StartAnimation(h!("Size"), &size)?;
        let corner = c.CreateExpressionAnimationWithExpression(h!(
            "Vector2(Min(props.radius, Min(shape.Size.X, shape.Size.Y) / 2), Min(props.radius, Min(shape.Size.X, shape.Size.Y) / 2))"
        ))?;
        corner.SetReferenceParameter(h!("shape"), &shape)?;
        corner.SetReferenceParameter(h!("props"), &props)?;
        geometry.StartAnimation(h!("CornerRadius"), &corner)?;
        shape.SetClip(&c.CreateGeometricClipWithGeometry(&geometry)?)?;

        let morph = Self {
            compositor: compositor.clone(),
            root,
            shadow,
            shape,
            ears: RefCell::default(),
            filled: Cell::new(fill),
            fill: fill_visual,
            props,
            from_bottom,
            target,
        };
        morph.set_fill(fill)?;
        Ok(morph)
    }

    /// Shows in `window` from now on, with everything in it, and no longer in the window it was in.
    pub fn move_to(&mut self, window: &Window) -> crate::Result<()> {
        let target = self.compositor.target(window)?;
        self.target.SetRoot(None)?;
        target.SetRoot(&self.root)?;
        self.target = target;
        Ok(())
    }

    /// Fades everything out over `ms`, `delay_ms` from now.
    pub fn fade_out(&self, delay_ms: u32, ms: u32) -> crate::Result<()> {
        let fade = self.compositor.inner.CreateScalarKeyFrameAnimation()?;
        fade.InsertKeyFrame(1.0, 0.0)?;
        fade.SetDelayTime(TimeSpan { Duration: i64::from(delay_ms) * 10_000 })?;
        fade.SetDuration(TimeSpan { Duration: i64::from(ms) * 10_000 })?;
        self.root.StartAnimation(h!("Opacity"), &fade)
    }

    pub fn set_fill(&self, fill: Fill) -> crate::Result<()> {
        self.filled.set(fill);
        for visual in std::iter::once(&self.fill).chain(self.ears.borrow().iter()) {
            visual.Children()?.RemoveAll()?;
            self.compositor.paint_fill(visual, fill)?;
        }
        Ok(())
    }

    /// Gives the shape ears of `size` pixels where it meets the screen edge, `inset` pixels in from its anchored
    /// side; 0 takes them away. They follow the shape, and shrink with one lower than twice their size.
    pub fn set_ears(&self, size: f32) -> crate::Result<()> {
        let mut ears = self.ears.borrow_mut();
        for ear in ears.drain(..) {
            self.root.Children()?.Remove(&ear)?;
        }
        if size <= 0.0 {
            return Ok(());
        }
        let c = &self.compositor.inner;
        for right in [false, true] {
            let ear = c.CreateContainerVisual()?;
            ear.SetSize(Vector2 { X: size + ear::LAP, Y: size })?;
            let outline = c.CreatePathGeometryWithPath(&ear::path(size, right, self.from_bottom)?)?;
            ear.SetClip(&c.CreateGeometricClipWithGeometry(&outline)?)?;
            self.compositor.paint_fill(&ear, self.filled.get())?;
            // Shrinks into the corner between the shape and the edge.
            let corner = Vector3 {
                X: if right { ear::LAP } else { size },
                Y: if self.from_bottom { size } else { 0.0 },
                Z: 0.0,
            };
            ear.SetCenterPoint(corner)?;
            let x = if right { "shape.Size.X / 2" } else { "-shape.Size.X / 2" };
            let y = if self.from_bottom { "-props.inset" } else { "props.inset" };
            let offset = format!("Vector3(shape.Offset.X + {x} - corner.X, shape.Offset.Y + {y} - corner.Y, 0)");
            let offset = c.CreateExpressionAnimationWithExpression(&offset.into())?;
            offset.SetVector3Parameter(h!("corner"), corner)?;
            let scale = c.CreateExpressionAnimationWithExpression(h!(
                "Vector3(1, 1, 1) * Clamp((shape.Size.Y - props.inset) / (2 * size), 0, 1)"
            ))?;
            scale.SetScalarParameter(h!("size"), size)?;
            for (channel, animation) in [(h!("Offset"), offset), (h!("Scale"), scale)] {
                animation.SetReferenceParameter(h!("shape"), &self.shape)?;
                animation.SetReferenceParameter(h!("props"), &self.props)?;
                ear.StartAnimation(channel, &animation)?;
            }
            self.root.Children()?.InsertAtTop(&ear)?;
            ears.push(ear);
        }
        Ok(())
    }

    /// Puts a painted shadow under the shape. `surface` holds the shadow of a small shape with `margin` pixels around
    /// it; its outer `corner` pixels keep their size and the middle stretches with the shape. It falls `down` pixels
    /// lower, and is not seen until `fade_shadow`.
    pub fn set_shadow(
        &self,
        surface: &crate::paint::Surface,
        margin: f32,
        corner: f32,
        down: f32,
    ) -> crate::Result<()> {
        let c = &self.compositor.inner;
        let grid = c.CreateNineGridBrush()?;
        let source = c.CreateSurfaceBrushWithSurface(&surface.pixels()?)?;
        // Otherwise the brush keeps its proportions and leaves two sides empty.
        source.SetStretch(CompositionStretch::Fill)?;
        grid.SetSource(&source)?;
        grid.SetInsets(corner)?;
        self.shadow.SetBrush(&grid)?;
        let size = c.CreateExpressionAnimationWithExpression(h!("shape.Size + Vector2(2 * margin, 2 * margin)"))?;
        let y = if self.from_bottom { "shape.Offset.Y - shape.Size.Y" } else { "shape.Offset.Y" };
        let offset = format!("Vector3(shape.Offset.X - shape.Size.X / 2 - margin, {y} - margin + down, 0)");
        let offset = c.CreateExpressionAnimationWithExpression(&offset.into())?;
        offset.SetScalarParameter(h!("down"), down)?;
        for (channel, animation) in [(h!("Size"), size), (h!("Offset"), offset)] {
            animation.SetReferenceParameter(h!("shape"), &self.shape)?;
            animation.SetScalarParameter(h!("margin"), margin)?;
            self.shadow.StartAnimation(channel, &animation)?;
        }
        Ok(())
    }

    /// Fades the shadow in or out over `ms`.
    pub fn fade_shadow(&self, shown: bool, ms: u32) -> crate::Result<()> {
        let opacity = if shown { 1.0 } else { 0.0 };
        self.shadow.StopAnimation(h!("Opacity"))?;
        if ms == 0 {
            return self.shadow.SetOpacity(opacity);
        }
        let fade = self.compositor.inner.CreateScalarKeyFrameAnimation()?;
        fade.InsertKeyFrame(1.0, opacity)?;
        fade.SetDuration(TimeSpan { Duration: i64::from(ms) * 10_000 })?;
        self.shadow.StartAnimation(h!("Opacity"), &fade)
    }

    /// Puts the shape's anchored side at `y` in the window, and keeps the surface `inset` pixels in from that side.
    /// Physical pixels.
    pub fn set_anchor(&self, y: f32, inset: f32) -> crate::Result<()> {
        self.props.InsertScalar(h!("inset"), inset)?;
        self.shape.StopAnimation(h!("Offset.Y"))?;
        let x = self.shape.Offset()?.X;
        self.shape.SetOffset(Vector3 { X: x, Y: y, Z: 0.0 })
    }

    /// Springs the anchored side to `y`, as `spring_to` does the rest of the shape.
    pub fn spring_anchor(&self, y: f32, spring: Spring) -> crate::Result<()> {
        self.shape.StartAnimation(h!("Offset.Y"), &self.spring(y, spring)?)
    }

    /// Fades an attached surface in from nothing, `delay_ms` from now.
    pub fn fade_in(&self, surface: &crate::paint::Surface, delay_ms: u32, ms: u32) -> crate::Result<()> {
        let visual = surface.visual();
        visual.SetOpacity(0.0)?;
        let fade = self.compositor.inner.CreateScalarKeyFrameAnimation()?;
        fade.InsertKeyFrame(1.0, 1.0)?;
        fade.SetDelayTime(TimeSpan { Duration: i64::from(delay_ms) * 10_000 })?;
        fade.SetDuration(TimeSpan { Duration: i64::from(ms) * 10_000 })?;
        visual.StartAnimation(h!("Opacity"), &fade)
    }

    /// Puts `surface` in the shape, above the fill. Call once per surface.
    pub fn attach(&self, surface: &crate::paint::Surface) -> crate::Result<()> {
        let expression = if self.from_bottom {
            h!("Vector3((shape.Size.X - this.Target.Size.X) / 2, shape.Size.Y - props.inset - this.Target.Size.Y, 0)")
        } else {
            h!("Vector3((shape.Size.X - this.Target.Size.X) / 2, props.inset, 0)")
        };
        let offset = self.compositor.inner.CreateExpressionAnimationWithExpression(expression)?;
        offset.SetReferenceParameter(h!("shape"), &self.shape)?;
        offset.SetReferenceParameter(h!("props"), &self.props)?;
        let visual = surface.visual();
        visual.StartAnimation(h!("Offset"), &offset)?;
        self.shape.Children()?.InsertAtTop(visual)
    }

    /// Fades one attached surface out and another in; None swaps them at once.
    pub fn cross_fade(
        &self,
        old: &crate::paint::Surface,
        new: &crate::paint::Surface,
        swap: Option<Swap>,
    ) -> crate::Result<()> {
        let c = &self.compositor.inner;
        let linear = c.CreateLinearEasingFunction()?;
        for (surface, to) in [(old, 0.0), (new, 1.0)] {
            let visual = surface.visual();
            visual.StopAnimation(h!("Opacity"))?;
            let Some(swap) = swap else {
                visual.SetOpacity(to)?;
                continue;
            };
            let leaves = to == 0.0;
            let fade = c.CreateScalarKeyFrameAnimation()?;
            // Without a key frame at 0, a fade interrupted by another goes on from where it is.
            let (delay, ms) = match swap {
                Swap::InTurn => {
                    fade.InsertKeyFrame(1.0, to)?;
                    if leaves { (0, 100) } else { (40, 160) }
                }
                Swap::Over => {
                    if leaves {
                        fade.InsertKeyFrameWithEasingFunction(0.15, 1.0, &linear)?;
                    } else {
                        // This surface may still be fading out with what it showed before.
                        fade.InsertKeyFrame(0.0, 0.0)?;
                    }
                    fade.InsertKeyFrameWithEasingFunction(1.0, to, &linear)?;
                    (0, 140)
                }
            };
            fade.SetDelayTime(TimeSpan { Duration: delay * 10_000 })?;
            fade.SetDuration(TimeSpan { Duration: ms * 10_000 })?;
            visual.StartAnimation(h!("Opacity"), &fade)?;
        }
        Ok(())
    }

    /// Jumps to `shape` with no animation.
    pub fn set(&self, shape: Shape) -> crate::Result<()> {
        for channel in [h!("Size.X"), h!("Size.Y"), h!("Offset.X")] {
            self.shape.StopAnimation(channel)?;
        }
        self.props.StopAnimation(h!("radius"))?;
        let y = self.shape.Offset()?.Y;
        self.shape.SetOffset(Vector3 { X: shape.centre, Y: y, Z: 0.0 })?;
        self.shape.SetSize(Vector2 { X: shape.width, Y: shape.height })?;
        self.props.InsertScalar(h!("radius"), shape.radius)
    }

    /// Springs from wherever the shape is now to `shape`; Windows runs the animation.
    pub fn spring_to(&self, shape: Shape, spring: Spring) -> crate::Result<()> {
        // Each channel gets its own scalar spring; together they move like one.
        self.shape.StartAnimation(h!("Offset.X"), &self.spring(shape.centre, spring)?)?;
        self.shape.StartAnimation(h!("Size.X"), &self.spring(shape.width, spring)?)?;
        self.shape.StartAnimation(h!("Size.Y"), &self.spring(shape.height, spring)?)?;
        self.props.StartAnimation(h!("radius"), &self.spring(shape.radius, spring)?)
    }

    fn spring(
        &self,
        to: f32,
        spring: Spring,
    ) -> crate::Result<windows::UI::Composition::SpringScalarNaturalMotionAnimation> {
        let animation = self.compositor.inner.CreateSpringScalarAnimation()?;
        animation.SetFinalValue(&PropertyValue::CreateSingle(to)?.cast::<IReference<f32>>()?)?;
        animation.SetDampingRatio(spring.damping_ratio)?;
        animation.SetPeriod(TimeSpan { Duration: (spring.period_ms * 10_000.0) as i64 })?;
        Ok(animation)
    }
}

/// What fills a `Panel` or `Morph`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fill {
    /// Windows host backdrop with extra Gaussian blur in physical pixels, then the tint.
    Glass {
        tint: Rgba,
        blur: f32,
    },
    Solid(Rgba),
}

impl Fill {
    pub fn glass(theme: &Theme, scale: f32) -> Self {
        let tint = theme.glass_tint();
        if tint.a == 255 { Self::Solid(tint) } else { Self::Glass { tint, blur: theme.blur * scale } }
    }

    /// Whether nothing behind shows through.
    pub fn is_opaque(self) -> bool {
        matches!(self, Self::Solid(colour) if colour.a == 255)
    }

    pub fn panel(theme: &Theme, scale: f32) -> Self {
        if theme.material == Material::Solid {
            Self::Solid(theme.palette.surface.with_alpha(255))
        } else {
            Self::glass(theme, scale)
        }
    }
}

impl Compositor {
    /// Where a tree of visuals shows in `window`, glass included.
    fn target(&self, window: &Window) -> crate::Result<DesktopWindowTarget> {
        let hwnd = window.hwnd();
        let on = TRUE;
        unsafe {
            DwmSetWindowAttribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, (&raw const on).cast(), size_of_val(&on) as u32)?;
        }
        let interop: ICompositorDesktopInterop = self.inner.cast()?;
        unsafe { interop.CreateDesktopWindowTarget(hwnd, true) }
    }

    fn paint_fill(&self, shape: &ContainerVisual, fill: Fill) -> crate::Result<()> {
        let c = &self.inner;
        let one = Vector2 { X: 1.0, Y: 1.0 };
        let children = shape.Children()?;
        let colour = match fill {
            Fill::Glass { tint, blur } => {
                let backdrop = c.CreateSpriteVisual()?;
                let host = c.CreateHostBackdropBrush()?;
                // Older drivers may reject the effect. Keep Windows' own backdrop and the same tint.
                if blur <= 0.0 || self.blur.brush(c, &host, blur).and_then(|b| backdrop.SetBrush(&b)).is_err() {
                    backdrop.SetBrush(&host)?;
                }
                backdrop.SetRelativeSizeAdjustment(one)?;
                children.InsertAtTop(&backdrop)?;
                tint
            }
            Fill::Solid(colour) => colour,
        };
        let sprite = c.CreateSpriteVisual()?;
        sprite.SetBrush(&c.CreateColorBrushWithColor(color(colour))?)?;
        sprite.SetRelativeSizeAdjustment(one)?;
        children.InsertAtTop(&sprite)
    }
}

fn color(c: Rgba) -> Color {
    Color { A: c.a, R: c.r, G: c.g, B: c.b }
}

/// The visual tree of one window: panels (rounded, glass or solid rectangles) under painted surfaces.
pub struct Layer {
    compositor: Compositor,
    root: ContainerVisual,
    panels: ContainerVisual,
    content: ContainerVisual,
    _target: DesktopWindowTarget,
}

impl Layer {
    pub fn attach(compositor: &Compositor, window: &Window) -> crate::Result<Self> {
        let c = &compositor.inner;
        let target = compositor.target(window)?;
        let fill = Vector2 { X: 1.0, Y: 1.0 };
        let root = c.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(fill)?;
        let panels = c.CreateContainerVisual()?;
        panels.SetRelativeSizeAdjustment(fill)?;
        let content = c.CreateContainerVisual()?;
        content.SetRelativeSizeAdjustment(fill)?;
        root.Children()?.InsertAtTop(&panels)?;
        root.Children()?.InsertAtTop(&content)?;
        target.SetRoot(&root)?;
        Ok(Self { compositor: compositor.clone(), root, panels, content, _target: target })
    }

    /// Adds a rounded rectangle under all painted content. Coordinates in physical pixels.
    pub fn add_panel(&self, x: f32, y: f32, w: f32, h: f32, radius: f32, fill: Fill) -> crate::Result<Panel> {
        let c = &self.compositor.inner;
        let shape = c.CreateContainerVisual()?;
        let geometry = c.CreateRoundedRectangleGeometry()?;
        let size = c.CreateExpressionAnimationWithExpression(h!("shape.Size"))?;
        size.SetReferenceParameter(h!("shape"), &shape)?;
        geometry.StartAnimation(h!("Size"), &size)?;
        shape.SetClip(&c.CreateGeometricClipWithGeometry(&geometry)?)?;
        self.compositor.paint_fill(&shape, fill)?;
        self.panels.Children()?.InsertAtTop(&shape)?;
        let panel = Panel { shape, geometry };
        panel.set_rect(x, y, w, h)?;
        panel.geometry.SetCornerRadius(Vector2 { X: radius, Y: radius })?;
        Ok(panel)
    }

    /// Removes every panel.
    pub fn clear_panels(&self) -> crate::Result<()> {
        self.panels.Children()?.RemoveAll()
    }

    /// Shows a painted surface at this offset, in physical pixels, above every panel.
    pub fn add_surface(&self, surface: &crate::paint::Surface, x: f32, y: f32) -> crate::Result<()> {
        let visual = surface.visual();
        visual.SetOffset(Vector3 { X: x, Y: y, Z: 0.0 })?;
        self.content.Children()?.InsertAtTop(visual)
    }

    /// Fades the whole layer in from nothing and slides it `from_dy` pixels into place, as a pop-up arriving; Windows
    /// runs it.
    pub fn reveal(&self, from_dy: f32, spring: Spring) -> crate::Result<()> {
        self.root.StopAnimation(h!("Opacity"))?;
        self.root.StopAnimation(h!("Offset.Y"))?;
        self.root.SetOpacity(0.0)?;
        self.root.SetOffset(Vector3 { X: 0.0, Y: from_dy, Z: 0.0 })?;
        self.bring_back(spring)
    }

    /// Fades and slides the layer into place from wherever it is now, as in the middle of `conceal`.
    pub fn bring_back(&self, spring: Spring) -> crate::Result<()> {
        let c = &self.compositor.inner;
        let fade = c.CreateScalarKeyFrameAnimation()?;
        fade.InsertKeyFrame(1.0, 1.0)?;
        fade.SetDuration(TimeSpan { Duration: 120 * 10_000 })?;
        self.root.StartAnimation(h!("Opacity"), &fade)?;
        let slide = c.CreateSpringScalarAnimation()?;
        slide.SetFinalValue(&PropertyValue::CreateSingle(0.0)?.cast::<IReference<f32>>()?)?;
        slide.SetDampingRatio(spring.damping_ratio)?;
        slide.SetPeriod(TimeSpan { Duration: (spring.period_ms * 10_000.0) as i64 })?;
        self.root.StartAnimation(h!("Offset.Y"), &slide)
    }

    /// Fades the whole layer out over `ms` and slides it `to_dy` pixels away, from wherever it is now, as a pop-up
    /// leaving; Windows runs it, and the layer stays faded until the next `reveal`.
    pub fn conceal(&self, to_dy: f32, ms: u32) -> crate::Result<()> {
        let c = &self.compositor.inner;
        let duration = TimeSpan { Duration: i64::from(ms) * 10_000 };
        // Without a key frame at 0, both start from the current value.
        let fade = c.CreateScalarKeyFrameAnimation()?;
        fade.InsertKeyFrame(1.0, 0.0)?;
        fade.SetDuration(duration)?;
        self.root.StartAnimation(h!("Opacity"), &fade)?;
        let slide = c.CreateScalarKeyFrameAnimation()?;
        slide.InsertKeyFrame(1.0, to_dy)?;
        slide.SetDuration(duration)?;
        self.root.StartAnimation(h!("Offset.Y"), &slide)
    }
}

/// A rounded rectangle in a `Layer`.
pub struct Panel {
    shape: ContainerVisual,
    geometry: windows::UI::Composition::CompositionRoundedRectangleGeometry,
}

impl Panel {
    pub fn set_rect(&self, x: f32, y: f32, w: f32, h: f32) -> crate::Result<()> {
        self.shape.SetOffset(Vector3 { X: x, Y: y, Z: 0.0 })?;
        self.shape.SetSize(Vector2 { X: w, Y: h })
    }
}

/// Blocks until the desktop compositor has presented a frame; used once, to know when something is on screen.
pub fn wait_for_frame() -> crate::Result<()> {
    unsafe { DwmFlush() }
}
