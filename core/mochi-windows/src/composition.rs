//! Windows.UI.Composition on a Win32 window: a blurred, tinted, rounded glass shape that Windows animates by itself.
//!
//! Springs and the clip that follows the shape run inside the system compositor, so Mochi does no work per frame.

use mochi_glaze::{Rgba, Spring};
use windows::Foundation::{IReference, PropertyValue, TimeSpan};
use windows::System::DispatcherQueueController;
use windows::UI::Color;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{CompositionPropertySet, ContainerVisual};
use windows::Win32::Foundation::TRUE;
use windows::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmFlush, DwmSetWindowAttribute};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::core::{Interface, h};
use windows_numerics::{Vector2, Vector3};

use crate::window::Window;

/// The compositor of the calling thread. Create one per UI thread, before any `Glass`.
pub struct Compositor {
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
        Ok(Self { inner: windows::UI::Composition::Compositor::new()?, _queue: queue })
    }

    pub(crate) fn inner(&self) -> &windows::UI::Composition::Compositor {
        &self.inner
    }
}

/// Size and corner radius of a `Glass` shape, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub width: f32,
    pub height: f32,
    pub radius: f32,
}

/// A rounded shape filled with the blurred desktop behind the window and a tint, anchored at its top centre.
pub struct Glass {
    compositor: windows::UI::Composition::Compositor,
    shape: ContainerVisual,
    props: CompositionPropertySet,
    _target: DesktopWindowTarget,
}

impl Glass {
    pub fn new(compositor: &Compositor, window: &Window, tint: Rgba) -> crate::Result<Self> {
        let c = &compositor.inner;
        let hwnd = window.hwnd();
        let on = TRUE;
        unsafe {
            DwmSetWindowAttribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, (&raw const on).cast(), size_of_val(&on) as u32)?;
        }
        let interop: ICompositorDesktopInterop = c.cast()?;
        let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, true)? };

        let fill = Vector2 { X: 1.0, Y: 1.0 };
        let root = c.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(fill)?;
        target.SetRoot(&root)?;

        let shape = c.CreateContainerVisual()?;
        shape.SetAnchorPoint(Vector2 { X: 0.5, Y: 0.0 })?;
        let backdrop = c.CreateSpriteVisual()?;
        backdrop.SetBrush(&c.CreateHostBackdropBrush()?)?;
        backdrop.SetRelativeSizeAdjustment(fill)?;
        let tinted = c.CreateSpriteVisual()?;
        tinted.SetBrush(&c.CreateColorBrushWithColor(Color { A: tint.a, R: tint.r, G: tint.g, B: tint.b })?)?;
        tinted.SetRelativeSizeAdjustment(fill)?;
        shape.Children()?.InsertAtBottom(&backdrop)?;
        shape.Children()?.InsertAtTop(&tinted)?;
        root.Children()?.InsertAtTop(&shape)?;

        // The clip follows the shape's size, and its radius never exceeds half the height, so the shape morphs
        // between pill and rounded panel with only Size and radius being animated.
        let props = c.CreatePropertySet()?;
        props.InsertScalar(h!("radius"), 0.0)?;
        let geometry = c.CreateRoundedRectangleGeometry()?;
        let size = c.CreateExpressionAnimationWithExpression(h!("shape.Size"))?;
        size.SetReferenceParameter(h!("shape"), &shape)?;
        geometry.StartAnimation(h!("Size"), &size)?;
        let corner = c.CreateExpressionAnimationWithExpression(h!(
            "Vector2(Min(props.radius, shape.Size.Y / 2), Min(props.radius, shape.Size.Y / 2))"
        ))?;
        corner.SetReferenceParameter(h!("shape"), &shape)?;
        corner.SetReferenceParameter(h!("props"), &props)?;
        geometry.StartAnimation(h!("CornerRadius"), &corner)?;
        shape.SetClip(&c.CreateGeometricClipWithGeometry(&geometry)?)?;

        Ok(Self { compositor: c.clone(), shape, props, _target: target })
    }

    /// Places the shape's top centre at this point of the window, in physical pixels.
    pub fn set_anchor(&self, x: f32, y: f32) -> crate::Result<()> {
        self.shape.SetOffset(Vector3 { X: x, Y: y, Z: 0.0 })
    }

    /// Jumps to `shape` with no animation.
    pub fn set(&self, shape: Shape) -> crate::Result<()> {
        self.shape.StopAnimation(h!("Size.X"))?;
        self.shape.StopAnimation(h!("Size.Y"))?;
        self.props.StopAnimation(h!("radius"))?;
        self.shape.SetSize(Vector2 { X: shape.width, Y: shape.height })?;
        self.props.InsertScalar(h!("radius"), shape.radius)
    }

    /// Springs from wherever the shape is now to `shape`; Windows runs the animation.
    pub fn spring_to(&self, shape: Shape, spring: Spring) -> crate::Result<()> {
        // Each channel gets its own scalar spring; together they move like one.
        self.shape.StartAnimation(h!("Size.X"), &self.spring(shape.width, spring)?)?;
        self.shape.StartAnimation(h!("Size.Y"), &self.spring(shape.height, spring)?)?;
        self.props.StartAnimation(h!("radius"), &self.spring(shape.radius, spring)?)
    }

    fn spring(
        &self,
        to: f32,
        spring: Spring,
    ) -> crate::Result<windows::UI::Composition::SpringScalarNaturalMotionAnimation> {
        let animation = self.compositor.CreateSpringScalarAnimation()?;
        animation.SetFinalValue(&PropertyValue::CreateSingle(to)?.cast::<IReference<f32>>()?)?;
        animation.SetDampingRatio(spring.damping_ratio)?;
        animation.SetPeriod(TimeSpan { Duration: (spring.period_ms * 10_000.0) as i64 })?;
        Ok(animation)
    }
}

/// What fills a `Panel`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    /// The blurred desktop behind the window with this colour over it.
    Glass(Rgba),
    Solid(Rgba),
}

fn color(c: Rgba) -> Color {
    Color { A: c.a, R: c.r, G: c.g, B: c.b }
}

/// The visual tree of one window: panels (rounded, glass or solid rectangles) under painted surfaces.
pub struct Layer {
    compositor: windows::UI::Composition::Compositor,
    root: ContainerVisual,
    panels: ContainerVisual,
    content: ContainerVisual,
    _target: DesktopWindowTarget,
}

impl Layer {
    pub fn attach(compositor: &Compositor, window: &Window) -> crate::Result<Self> {
        let c = &compositor.inner;
        let hwnd = window.hwnd();
        let on = TRUE;
        unsafe {
            DwmSetWindowAttribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, (&raw const on).cast(), size_of_val(&on) as u32)?;
        }
        let interop: ICompositorDesktopInterop = c.cast()?;
        let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, true)? };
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
        Ok(Self { compositor: c.clone(), root, panels, content, _target: target })
    }

    /// Adds a rounded rectangle under all painted content. Coordinates in physical pixels.
    pub fn add_panel(&self, x: f32, y: f32, w: f32, h: f32, radius: f32, fill: Fill) -> crate::Result<Panel> {
        let c = &self.compositor;
        let shape = c.CreateContainerVisual()?;
        let geometry = c.CreateRoundedRectangleGeometry()?;
        let size = c.CreateExpressionAnimationWithExpression(h!("shape.Size"))?;
        size.SetReferenceParameter(h!("shape"), &shape)?;
        geometry.StartAnimation(h!("Size"), &size)?;
        shape.SetClip(&c.CreateGeometricClipWithGeometry(&geometry)?)?;
        let one = Vector2 { X: 1.0, Y: 1.0 };
        let tint = match fill {
            Fill::Glass(tint) => {
                let backdrop = c.CreateSpriteVisual()?;
                backdrop.SetBrush(&c.CreateHostBackdropBrush()?)?;
                backdrop.SetRelativeSizeAdjustment(one)?;
                shape.Children()?.InsertAtTop(&backdrop)?;
                tint
            }
            Fill::Solid(colour) => colour,
        };
        let sprite = c.CreateSpriteVisual()?;
        sprite.SetBrush(&c.CreateColorBrushWithColor(color(tint))?)?;
        sprite.SetRelativeSizeAdjustment(one)?;
        shape.Children()?.InsertAtTop(&sprite)?;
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

    /// Fades the whole layer in and slides it `from_dy` pixels into place, as a popover opening; Windows runs it.
    pub fn reveal(&self, from_dy: f32, spring: Spring) -> crate::Result<()> {
        let c = &self.compositor;
        let fade = c.CreateScalarKeyFrameAnimation()?;
        fade.InsertKeyFrame(0.0, 0.0)?;
        fade.InsertKeyFrame(1.0, 1.0)?;
        fade.SetDuration(TimeSpan { Duration: 120 * 10_000 })?;
        self.root.StartAnimation(h!("Opacity"), &fade)?;
        self.root.SetOffset(Vector3 { X: 0.0, Y: from_dy, Z: 0.0 })?;
        let slide = c.CreateSpringScalarAnimation()?;
        slide.SetFinalValue(&PropertyValue::CreateSingle(0.0)?.cast::<IReference<f32>>()?)?;
        slide.SetDampingRatio(spring.damping_ratio)?;
        slide.SetPeriod(TimeSpan { Duration: (spring.period_ms * 10_000.0) as i64 })?;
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
