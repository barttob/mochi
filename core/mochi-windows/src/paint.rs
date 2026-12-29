//! Painting draw lists with Direct2D and DirectWrite, onto composition surfaces or into PNG files.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::Path;

use crate::com::Com;
use mochi_core::events::{IconRef, Picture};
use mochi_glaze::Rgba;
use mochi_ui::draw::{MOVES, bars};
use mochi_ui::mark::Step;
use mochi_ui::{DrawOp, Font, Mark, Measure, RectF};
use windows::Foundation::TimeSpan;
use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::UI::Color;
use windows::UI::Composition::{
    AnimationIterationBehavior, CompositionGraphicsDevice, CompositionStretch, SpriteVisual,
};
use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, E_POINTER, GENERIC_WRITE, HMODULE, POINT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F,
    D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN,
    D2D1_FILL_MODE_WINDING, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL,
    D2D1_BITMAP_BRUSH_PROPERTIES, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_BRUSH_PROPERTIES,
    D2D1_CAP_STYLE_ROUND, D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
    D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_MULTI_THREADED, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_GAMMA_2_2, D2D1_OPACITY_MASK_CONTENT_GRAPHICS,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory, ID2D1Bitmap, ID2D1Device, ID2D1DeviceContext, ID2D1Factory,
    ID2D1Factory1, ID2D1PathGeometry, ID2D1RenderTarget,
};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, IDXGIDevice};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA, GUID_WICPixelFormat32bppPBGRA,
    IWICBitmapSource, IWICFormatConverter, IWICImagingFactory, WICBitmapCacheOnLoad, WICBitmapDitherTypeNone,
    WICBitmapEncoderNoCache, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::WinRT::Composition::{
    ICompositionDrawingSurfaceInterop, ICompositionGraphicsDeviceInterop, ICompositorInterop,
};
use windows::Win32::UI::WindowsAndMessaging::HICON;
use windows::core::{GUID, HRESULT, HSTRING, Interface, h};
use windows_numerics::{Matrix3x2, Vector2, Vector3};

/// Text formats kept by a measurer; the oldest is dropped beyond this.
const FORMAT_CACHE: usize = 32;
/// Icon bitmaps kept by a painter; the cache starts over beyond this.
const ICON_CACHE: usize = 64;
/// Scaled pictures kept by a painter: a page of small ones, and the current song's cover.
const PICTURE_CACHE: usize = 16;
/// Layout width used to measure a line's natural width; far wider than any screen, so nothing is trimmed.
const UNBOUNDED: f32 = 1.0e6;

/// DirectWrite text measurement, usable without a window or compositor (tests, render-to-image).
pub struct TextMeasurer {
    factory: IDWriteFactory,
    formats: RefCell<Vec<(Font, IDWriteTextFormat)>>,
}

impl TextMeasurer {
    pub fn new() -> crate::Result<Self> {
        let factory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        Ok(Self { factory, formats: RefCell::default() })
    }

    /// The single-line, ellipsis-trimmed, vertically centred format for `font`, created once per font.
    fn format(&self, font: &Font) -> crate::Result<IDWriteTextFormat> {
        if let Some((_, format)) = self.formats.borrow().iter().find(|(known, _)| known == font) {
            return Ok(format.clone());
        }
        let format = crate::fonts::format(&self.factory, &font.family, font.size, font.bold)?;
        unsafe { format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)? };
        unsafe { format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)? };
        let ellipsis = unsafe { self.factory.CreateEllipsisTrimmingSign(&format)? };
        let trimming = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
        unsafe { format.SetTrimming(&trimming, &ellipsis)? };

        let mut formats = self.formats.borrow_mut();
        if formats.len() >= FORMAT_CACHE {
            formats.remove(0);
        }
        formats.push((font.clone(), format.clone()));
        Ok(format)
    }

    fn layout(&self, text: &str, font: &Font, width: f32, height: f32) -> crate::Result<IDWriteTextLayout> {
        let format = if crate::fonts::needs_text_font(text, &font.family) {
            self.format(&Font { family: mochi_core::config::FONT.into(), ..font.clone() })?
        } else {
            self.format(font)?
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe { self.factory.CreateTextLayout(&wide, &format, width, height) }
    }

    fn measure(&self, text: &str, font: &Font) -> crate::Result<(f32, f32)> {
        let layout = self.layout(text, font, UNBOUNDED, 0.0)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut metrics)? };
        Ok((metrics.widthIncludingTrailingWhitespace.ceil(), metrics.height))
    }
}

impl Measure for TextMeasurer {
    /// The width is rounded up to a whole DIP, so a rect of exactly that width never shows an ellipsis. A font
    /// DirectWrite rejects (a size of zero or less) measures as nothing.
    fn text(&self, text: &str, font: &Font) -> (f32, f32) {
        self.measure(text, font).unwrap_or((0.0, 0.0))
    }
}

/// Draws draw lists onto composition surfaces. One per interface thread, after `Compositor::for_current_thread`.
pub struct Painter {
    compositor: windows::UI::Composition::Compositor,
    factory: ID2D1Factory1,
    graphics: CompositionGraphicsDevice,
    measurer: TextMeasurer,
    icons: RefCell<Icons>,
}

impl Painter {
    pub fn new(compositor: &crate::composition::Compositor) -> crate::Result<Self> {
        // Composition reaches the device from its own thread, so the factory must lock.
        let factory: ID2D1Factory1 = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_MULTI_THREADED, None)? };
        let device = rendering_device(&factory)?;
        let interop: ICompositorInterop = compositor.inner().cast()?;
        let graphics = unsafe { interop.CreateGraphicsDevice(&device)? };
        Ok(Self {
            compositor: compositor.inner().clone(),
            factory,
            graphics,
            measurer: TextMeasurer::new()?,
            icons: RefCell::new(Icons::new()?),
        })
    }

    pub fn measurer(&self) -> &TextMeasurer {
        &self.measurer
    }

    /// A transparent surface of this many physical pixels, shown top-left aligned and unscaled by its visual.
    pub fn surface(&self, width_px: u32, height_px: u32) -> crate::Result<Surface> {
        let drawing = self.graphics.CreateDrawingSurface(
            windows::Foundation::Size { Width: width_px as f32, Height: height_px as f32 },
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            DirectXAlphaMode::Premultiplied,
        )?;
        let brush = self.compositor.CreateSurfaceBrushWithSurface(&drawing)?;
        brush.SetStretch(CompositionStretch::None)?;
        brush.SetHorizontalAlignmentRatio(0.0)?;
        brush.SetVerticalAlignmentRatio(0.0)?;
        let visual = self.compositor.CreateSpriteVisual()?;
        visual.SetBrush(&brush)?;
        visual.SetSize(Vector2 { X: width_px as f32, Y: height_px as f32 })?;
        Ok(Surface {
            interop: drawing.cast()?,
            visual,
            size: Cell::new((width_px, height_px)),
            bars: RefCell::default(),
        })
    }

    /// Clears `surface` to transparent and paints `ops` (DIPs) scaled by `scale` (physical px per DIP).
    ///
    /// If the graphics device was lost, it is replaced once and the drawing repeated.
    pub fn draw(&self, surface: &Surface, ops: &[DrawOp], scale: f32) -> crate::Result<()> {
        let (width, height) = surface.size();
        if width == 0 || height == 0 {
            return Ok(());
        }
        match self.draw_once(surface, ops, scale) {
            Err(error) if device_lost(error.code()) => {
                self.replace_device()?;
                self.draw_once(surface, ops, scale)?;
            }
            done => done?,
        }
        self.animate_bars(surface, ops, scale)
    }

    /// Puts the moving bars of `ops` on `surface` as visuals of their own, which Windows animates. The ones already
    /// moving there go on undisturbed.
    fn animate_bars(&self, surface: &Surface, ops: &[DrawOp], scale: f32) -> crate::Result<()> {
        let bottom = surface.size().1 as f32 / scale;
        let wanted: Vec<(RectF, Rgba)> = ops
            .iter()
            .filter_map(|op| match op {
                DrawOp::Bars { rect, colour, moving: true } if rect.y >= 0.0 && rect.bottom() <= bottom => {
                    Some((*rect, *colour))
                }
                _ => None,
            })
            .collect();
        if *surface.bars.borrow() == wanted {
            return Ok(());
        }
        let c = &self.compositor;
        let children = surface.visual.Children()?;
        children.RemoveAll()?;
        for (rect, colour) in &wanted {
            let brush = c.CreateColorBrushWithColor(Color { A: colour.a, R: colour.r, G: colour.g, B: colour.b })?;
            for ((full, _), (heights, ms)) in bars(*rect, true).zip(MOVES) {
                let size = Vector2 { X: (full.w * scale).round().max(1.0), Y: full.h * scale };
                let bar = c.CreateSpriteVisual()?;
                bar.SetBrush(&brush)?;
                bar.SetSize(size)?;
                bar.SetOffset(Vector3 { X: (full.x * scale).round(), Y: full.y * scale, Z: 0.0 })?;
                bar.SetCenterPoint(Vector3 { X: 0.0, Y: size.Y / 2.0, Z: 0.0 })?;
                let moves = c.CreateScalarKeyFrameAnimation()?;
                for (i, height) in heights.iter().enumerate() {
                    moves.InsertKeyFrame(i as f32 / (heights.len() - 1) as f32, *height)?;
                }
                moves.SetDuration(TimeSpan { Duration: i64::from(ms) * 10_000 })?;
                moves.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
                bar.StartAnimation(h!("Scale.Y"), &moves)?;
                children.InsertAtTop(&bar)?;
            }
        }
        *surface.bars.borrow_mut() = wanted;
        Ok(())
    }

    fn draw_once(&self, surface: &Surface, ops: &[DrawOp], scale: f32) -> crate::Result<()> {
        let (width, height) = surface.size();
        let mut offset = POINT::default();
        // The surface may live in a shared atlas: drawing goes at `offset` and must stay inside the surface.
        let context: ID2D1DeviceContext = unsafe { surface.interop.BeginDraw(None, &mut offset)? };
        unsafe { context.SetDpi(96.0 * scale, 96.0 * scale) };
        let painted = paint(
            &context,
            Vector2 { X: offset.x as f32 / scale, Y: offset.y as f32 / scale },
            Vector2 { X: width as f32 / scale, Y: height as f32 / scale },
            None,
            ops,
            &self.measurer,
            &mut self.icons.borrow_mut(),
            true,
        );
        let ended = unsafe { surface.interop.EndDraw() };
        painted.and(ended)
    }

    /// Makes new Direct3D and Direct2D devices and hands them to composition; bitmaps of the old device are dropped.
    fn replace_device(&self) -> crate::Result<()> {
        self.icons.borrow_mut().bitmaps.clear();
        self.icons.borrow_mut().pictures.clear();
        let device = rendering_device(&self.factory)?;
        let interop: ICompositionGraphicsDeviceInterop = self.graphics.cast()?;
        unsafe { interop.SetRenderingDevice(&device) }
    }
}

/// A composition drawing surface and the visual that shows it, both sized in physical pixels.
pub struct Surface {
    interop: ICompositionDrawingSurfaceInterop,
    visual: SpriteVisual,
    size: Cell<(u32, u32)>,
    /// The moving bars on it, which are visuals under its own.
    bars: RefCell<Vec<(RectF, Rgba)>>,
}

impl Surface {
    /// Resizes the surface and its visual; the content is undefined until the next `Painter::draw`, and nothing
    /// moves on it.
    pub fn resize(&self, width_px: u32, height_px: u32) -> crate::Result<()> {
        if self.size.get() == (width_px, height_px) {
            return Ok(());
        }
        unsafe { self.interop.Resize(SIZE { cx: width_px as i32, cy: height_px as i32 })? };
        self.visual.SetSize(Vector2 { X: width_px as f32, Y: height_px as f32 })?;
        self.size.set((width_px, height_px));
        if !std::mem::take(&mut *self.bars.borrow_mut()).is_empty() {
            self.visual.Children()?.RemoveAll()?;
        }
        Ok(())
    }

    pub fn size(&self) -> (u32, u32) {
        self.size.get()
    }

    /// What was painted, for a brush of its own.
    pub(crate) fn pixels(&self) -> crate::Result<windows::UI::Composition::ICompositionSurface> {
        self.interop.cast()
    }

    pub(crate) fn visual(&self) -> &SpriteVisual {
        &self.visual
    }
}

/// Paints `ops` into a PNG file at `scale`, on `background` (None = transparent). Needs no compositor/window/GPU (WIC
/// bitmap render target), so it runs in `cargo test` on CI.
pub fn render_png(
    ops: &[DrawOp],
    width_dips: f32,
    height_dips: f32,
    scale: f32,
    background: Option<Rgba>,
    path: &Path,
) -> crate::Result<()> {
    let _com = Com::init();
    let width = (width_dips * scale).round().max(1.0) as u32;
    let height = (height_dips * scale).round().max(1.0) as u32;
    let (wic, straight) = render_bitmap(ops, width, height, scale, background)?;
    let stream = unsafe { wic.CreateStream()? };
    unsafe { stream.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0)? };
    let encoder = unsafe { wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())? };
    unsafe { encoder.Initialize(&stream, WICBitmapEncoderNoCache)? };
    let mut frame = None;
    let mut options = None;
    unsafe { encoder.CreateNewFrame(&mut frame, &mut options)? };
    let frame = frame.ok_or(windows::core::Error::from(E_POINTER))?;
    unsafe { frame.Initialize(options.as_ref())? };
    unsafe { frame.SetSize(width, height)? };
    let mut format = GUID_WICPixelFormat32bppBGRA;
    unsafe { frame.SetPixelFormat(&mut format)? };
    unsafe { frame.WriteSource(&straight, std::ptr::null())? };
    unsafe { frame.Commit()? };
    unsafe { encoder.Commit() }
}

/// A straight-alpha BGRA image for PNG encoding or the shell's drag helper. Dimensions are in pixels.
pub(crate) fn render_bitmap(
    ops: &[DrawOp],
    width: u32,
    height: u32,
    scale: f32,
    background: Option<Rgba>,
) -> crate::Result<(IWICImagingFactory, IWICFormatConverter)> {
    let mut icons = Icons::new()?;
    let bitmap =
        unsafe { icons.wic.CreateBitmap(width, height, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)? };
    let factory: ID2D1Factory = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
    let properties = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
        dpiX: 96.0 * scale,
        dpiY: 96.0 * scale,
        usage: D2D1_RENDER_TARGET_USAGE_NONE,
        minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
    };
    let target = unsafe { factory.CreateWicBitmapRenderTarget(&bitmap, &properties)? };
    let measurer = TextMeasurer::new()?;
    unsafe { target.BeginDraw() };
    let painted = paint(
        &target,
        Vector2 { X: 0.0, Y: 0.0 },
        Vector2 { X: width as f32 / scale, Y: height as f32 / scale },
        background,
        ops,
        &measurer,
        &mut icons,
        false,
    );
    let ended = unsafe { target.EndDraw(None, None) };
    painted.and(ended)?;

    let straight = convert(&icons.wic, &bitmap, &GUID_WICPixelFormat32bppBGRA)?;
    Ok((icons.wic, straight))
}

/// The one drawing routine behind both `Painter::draw` and `render_png`. `origin` and `size` are in DIPs of the
/// target; everything outside them is left untouched. With `animated`, moving bars are left to `animate_bars`.
#[allow(clippy::too_many_arguments)]
fn paint(
    target: &ID2D1RenderTarget,
    origin: Vector2,
    size: Vector2,
    background: Option<Rgba>,
    ops: &[DrawOp],
    measurer: &TextMeasurer,
    icons: &mut Icons,
    animated: bool,
) -> crate::Result<()> {
    let bounds = D2D_RECT_F { left: 0.0, top: 0.0, right: size.X, bottom: size.Y };
    unsafe { target.SetTransform(&Matrix3x2::translation(origin.X, origin.Y)) };
    // Surfaces are transparent, where ClearType would leave coloured fringes.
    unsafe { target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE) };
    unsafe { target.PushAxisAlignedClip(&bounds, D2D1_ANTIALIAS_MODE_ALIASED) };
    let clear = background.map_or(D2D1_COLOR_F::default(), colour);
    unsafe { target.Clear(Some(&clear)) };
    let drawn = draw_ops(target, ops, measurer, icons, size.Y, animated);
    unsafe { target.PopAxisAlignedClip() };
    drawn
}

fn draw_ops(
    target: &ID2D1RenderTarget,
    ops: &[DrawOp],
    measurer: &TextMeasurer,
    icons: &mut Icons,
    height: f32,
    animated: bool,
) -> crate::Result<()> {
    let brush = unsafe { target.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)? };
    for op in ops {
        match op {
            DrawOp::Fill { rect, radius, colour: fill } => {
                unsafe { brush.SetColor(&colour(*fill)) };
                unsafe { target.FillRoundedRectangle(&rounded(*rect, *radius), &brush) };
            }
            DrawOp::Stroke { rect, radius, colour: stroke, width } => {
                unsafe { brush.SetColor(&colour(*stroke)) };
                unsafe { target.DrawRoundedRectangle(&rounded(*rect, *radius), &brush, *width, None) };
            }
            DrawOp::Text { rect, text, font, colour: ink, centre } => {
                // Scrolling can leave entire lists outside the clip. Don't shape those lines on every frame.
                if text.is_empty() || rect.w <= 0.0 || rect.bottom() <= 0.0 || rect.y >= height {
                    continue;
                }
                let layout = measurer.layout(text, font, rect.w.max(0.0), rect.h.max(0.0))?;
                let alignment = if *centre { DWRITE_TEXT_ALIGNMENT_CENTER } else { DWRITE_TEXT_ALIGNMENT_LEADING };
                unsafe { layout.SetTextAlignment(alignment)? };
                unsafe { brush.SetColor(&colour(*ink)) };
                unsafe {
                    target.DrawTextLayout(
                        Vector2 { X: rect.x, Y: rect.y },
                        &layout,
                        &brush,
                        D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    )
                };
            }
            DrawOp::Shade { rect, text, font, colour: ink } => {
                if text.is_empty() || rect.w <= 0.0 || rect.bottom() <= 0.0 || rect.y >= height {
                    continue;
                }
                // The emoji on its own, of which only the shape is used: filled with the colour, a little to every side.
                let layout = measurer.layout(text, font, rect.w, rect.h)?;
                let size = D2D_SIZE_F { width: rect.w, height: rect.h };
                let options = D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE;
                let alone = unsafe { target.CreateCompatibleRenderTarget(Some(&size), None, None, options)? };
                unsafe { brush.SetColor(&colour(ink.with_alpha(255))) };
                unsafe { alone.BeginDraw() };
                unsafe { alone.Clear(None) };
                let coloured = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
                unsafe { alone.DrawTextLayout(Vector2::default(), &layout, &brush, coloured) };
                unsafe { alone.EndDraw(None, None)? };
                let shape = unsafe { alone.GetBitmap()? };
                unsafe { brush.SetColor(&colour(*ink)) };
                let smooth = unsafe { target.GetAntialiasMode() };
                // Masks can be filled in this mode only; the mask's own edges stay smooth.
                unsafe { target.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED) };
                // Thin on large ones too, where it would look like an outline.
                let reach = 0.8;
                for step in 0..8 {
                    let (dy, dx) = (step as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                    let to = rect.offset(dx * reach, dy * reach);
                    let to = D2D_RECT_F { left: to.x, top: to.y, right: to.right(), bottom: to.bottom() };
                    let content = D2D1_OPACITY_MASK_CONTENT_GRAPHICS;
                    unsafe { target.FillOpacityMask(&shape, &brush, content, Some(&to), None) };
                }
                unsafe { target.SetAntialiasMode(smooth) };
            }
            DrawOp::Turned { rect, text, font, colour: ink } => {
                if text.is_empty() || rect.w <= 0.0 || rect.bottom() <= 0.0 || rect.y >= height {
                    continue;
                }
                // Laid out along the box's height, then turned about its top right corner.
                let layout = measurer.layout(text, font, rect.h.max(0.0), rect.w)?;
                let mut base = Matrix3x2::default();
                unsafe { target.GetTransform(&mut base) };
                let turn = Matrix3x2 { M11: 0.0, M12: 1.0, M21: -1.0, M22: 0.0, M31: rect.right(), M32: rect.y };
                unsafe { brush.SetColor(&colour(*ink)) };
                unsafe { target.SetTransform(&(turn * base)) };
                let options = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
                unsafe { target.DrawTextLayout(Vector2::default(), &layout, &brush, options) };
                unsafe { target.SetTransform(&base) };
            }
            DrawOp::Mark { rect, mark, colour: ink } => {
                if rect.bottom() <= 0.0 || rect.y >= height {
                    continue;
                }
                let shape = icons.mark(target, *mark)?;
                let mut base = Matrix3x2::default();
                unsafe { target.GetTransform(&mut base) };
                let scale = rect.w / Mark::SIDE;
                let place = Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: rect.x, M32: rect.y };
                unsafe { brush.SetColor(&colour(*ink)) };
                unsafe { target.SetTransform(&(place * base)) };
                unsafe { target.FillGeometry(&shape, &brush, None) };
                unsafe { target.SetTransform(&base) };
            }
            DrawOp::AppIcon { rect, icon } => {
                if rect.bottom() > 0.0
                    && rect.y < height
                    && let Some(bitmap) = icons.bitmap(target, *icon)?
                {
                    let dest = D2D_RECT_F { left: rect.x, top: rect.y, right: rect.right(), bottom: rect.bottom() };
                    unsafe {
                        target.DrawBitmap(&bitmap, Some(&dest), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None)
                    };
                }
            }
            // The surface shows a live preview there itself.
            DrawOp::Thumbnail { .. } => {}
            DrawOp::Picture { rect, radius, picture } => {
                if rect.w > 0.0 && rect.bottom() > 0.0 && rect.y < height {
                    let bitmap = icons.picture(target, picture, *rect)?;
                    let actual = unsafe { bitmap.GetSize() };
                    let place = D2D1_BRUSH_PROPERTIES {
                        opacity: 1.0,
                        transform: Matrix3x2 {
                            M11: rect.w / actual.width,
                            M12: 0.0,
                            M21: 0.0,
                            M22: rect.h / actual.height,
                            M31: rect.x,
                            M32: rect.y,
                        },
                    };
                    let look = D2D1_BITMAP_BRUSH_PROPERTIES {
                        extendModeX: D2D1_EXTEND_MODE_CLAMP,
                        extendModeY: D2D1_EXTEND_MODE_CLAMP,
                        interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    };
                    let picture = unsafe { target.CreateBitmapBrush(&bitmap, Some(&look), Some(&place))? };
                    unsafe { target.FillRoundedRectangle(&rounded(*rect, *radius), &picture) };
                }
            }
            DrawOp::Ring { rect, width, value, colour: ink, track } => {
                if rect.bottom() <= 0.0 || rect.y >= height {
                    continue;
                }
                let line = rect.inset(width / 2.0);
                let radius = line.w / 2.0;
                let whole = rounded(line, radius);
                unsafe { brush.SetColor(&colour(if *value >= 1.0 { *ink } else { *track })) };
                unsafe { target.DrawRoundedRectangle(&whole, &brush, *width, None) };
                if *value <= 0.0 || *value >= 1.0 {
                    continue;
                }
                let factory = unsafe { target.GetFactory()? };
                let shape = unsafe { factory.CreatePathGeometry()? };
                let sink = unsafe { shape.Open()? };
                let (sin, cos) = (value * std::f32::consts::TAU).sin_cos();
                let middle = Vector2 { X: line.x + radius, Y: line.y + radius };
                let arc = D2D1_ARC_SEGMENT {
                    point: Vector2 { X: middle.X + radius * sin, Y: middle.Y - radius * cos },
                    size: D2D_SIZE_F { width: radius, height: radius },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: if *value > 0.5 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                };
                unsafe { sink.BeginFigure(Vector2 { X: middle.X, Y: line.y }, D2D1_FIGURE_BEGIN_HOLLOW) };
                unsafe { sink.AddArc(&arc) };
                unsafe { sink.EndFigure(D2D1_FIGURE_END_OPEN) };
                unsafe { sink.Close()? };
                let ends = D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    ..Default::default()
                };
                let ends = unsafe { factory.CreateStrokeStyle(&ends, None)? };
                unsafe { brush.SetColor(&colour(*ink)) };
                unsafe { target.DrawGeometry(&shape, &brush, *width, &ends) };
            }
            DrawOp::Glow { rect, colour: light, within } => {
                // Falls off quickly at first and slowly at the end, so no edge shows.
                let stop = |position, share: f32| {
                    let alpha = (f32::from(light.a) * share).round() as u8;
                    D2D1_GRADIENT_STOP { position, color: colour(light.with_alpha(alpha)) }
                };
                let stops = [stop(0.0, 1.0), stop(0.35, 0.62), stop(0.7, 0.18), stop(1.0, 0.0)];
                let stops =
                    unsafe { target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)? };
                let place = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: Vector2 { X: rect.x + rect.w / 2.0, Y: rect.y + rect.h / 2.0 },
                    gradientOriginOffset: Vector2::default(),
                    radiusX: rect.w / 2.0,
                    radiusY: rect.h / 2.0,
                };
                let glow = unsafe { target.CreateRadialGradientBrush(&place, None, &stops)? };
                let (area, radius) = within.unwrap_or((*rect, 0.0));
                unsafe { target.FillRoundedRectangle(&rounded(area, radius), &glow) };
            }
            DrawOp::Bars { moving: true, .. } if animated => {}
            DrawOp::Bars { rect, colour: ink, moving } => {
                unsafe { brush.SetColor(&colour(*ink)) };
                for (full, high) in bars(*rect, *moving) {
                    let bar = RectF { y: full.y + full.h * (1.0 - high) / 2.0, h: full.h * high, ..full };
                    unsafe { target.FillRoundedRectangle(&rounded(bar, bar.w / 2.0), &brush) };
                }
            }
        }
    }
    Ok(())
}

/// Application icons and pictures turned into Direct2D bitmaps, and marks into shapes.
struct Icons {
    wic: IWICImagingFactory,
    /// By HICON value and serial.
    bitmaps: HashMap<IconRef, ID2D1Bitmap>,
    /// By picture and size in pixels, each scaled once and well.
    pictures: HashMap<(u64, u32), ID2D1Bitmap>,
    /// These belong to the factory, so they outlive a lost device.
    marks: HashMap<Mark, ID2D1PathGeometry>,
}

impl Icons {
    fn new() -> crate::Result<Self> {
        let wic = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
        Ok(Self { wic, bitmaps: HashMap::new(), pictures: HashMap::new(), marks: HashMap::new() })
    }

    /// The shape of `mark`, `Mark::SIDE` DIPs square.
    fn mark(&mut self, target: &ID2D1RenderTarget, mark: Mark) -> crate::Result<ID2D1PathGeometry> {
        if let Some(shape) = self.marks.get(&mark) {
            return Ok(shape.clone());
        }
        let shape = unsafe { target.GetFactory()?.CreatePathGeometry()? };
        let sink = unsafe { shape.Open()? };
        unsafe { sink.SetFillMode(D2D1_FILL_MODE_WINDING) };
        for step in mark.outline() {
            match step {
                Step::Move([x, y]) => unsafe { sink.BeginFigure(Vector2 { X: x, Y: y }, D2D1_FIGURE_BEGIN_FILLED) },
                Step::Line([x, y]) => unsafe { sink.AddLine(Vector2 { X: x, Y: y }) },
                Step::Curve([x1, y1, x2, y2, x, y]) => {
                    let curve = D2D1_BEZIER_SEGMENT {
                        point1: Vector2 { X: x1, Y: y1 },
                        point2: Vector2 { X: x2, Y: y2 },
                        point3: Vector2 { X: x, Y: y },
                    };
                    unsafe { sink.AddBezier(&curve) };
                }
                Step::Close => unsafe { sink.EndFigure(D2D1_FIGURE_END_CLOSED) },
            }
        }
        unsafe { sink.Close()? };
        self.marks.insert(mark, shape.clone());
        Ok(shape)
    }

    /// `picture` as large as it shows in `rect` (DIPs).
    fn picture(&mut self, target: &ID2D1RenderTarget, picture: &Picture, rect: RectF) -> crate::Result<ID2D1Bitmap> {
        let (mut dpi, mut dpi_y) = (96.0, 96.0);
        unsafe { target.GetDpi(&mut dpi, &mut dpi_y) };
        let side = ((rect.w * dpi / 96.0).round() as u32).clamp(1, picture.side());
        if let Some(bitmap) = self.pictures.get(&(picture.id(), side)) {
            return Ok(bitmap.clone());
        }
        let whole = picture.side();
        let source = unsafe {
            self.wic.CreateBitmapFromMemory(
                whole,
                whole,
                &GUID_WICPixelFormat32bppPBGRA,
                whole * 4,
                picture.pixels(),
            )?
        };
        let scaler = unsafe { self.wic.CreateBitmapScaler()? };
        unsafe { scaler.Initialize(&source, side, side, WICBitmapInterpolationModeFant)? };
        let mut pixels = vec![0u8; (side * side * 4) as usize];
        unsafe { scaler.CopyPixels(std::ptr::null(), side * 4, &mut pixels)? };
        let properties = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        // SAFETY: `pixels` holds `side` rows of `side` four-byte pixels, and Direct2D copies them.
        let bitmap = unsafe {
            target.CreateBitmap(
                D2D_SIZE_U { width: side, height: side },
                Some(pixels.as_ptr().cast()),
                side * 4,
                &properties,
            )?
        };
        if self.pictures.len() >= PICTURE_CACHE {
            self.pictures.clear();
        }
        self.pictures.insert((picture.id(), side), bitmap.clone());
        Ok(bitmap)
    }

    /// The bitmap for `icon`, or `None` when the handle no longer names an icon (its window closed meanwhile).
    fn bitmap(&mut self, target: &ID2D1RenderTarget, icon: IconRef) -> crate::Result<Option<ID2D1Bitmap>> {
        if let Some(bitmap) = self.bitmaps.get(&icon) {
            return Ok(Some(bitmap.clone()));
        }
        let Ok(source) = (unsafe { self.wic.CreateBitmapFromHICON(HICON(icon.handle as *mut _)) }) else {
            return Ok(None);
        };
        let premultiplied = convert(&self.wic, &source, &GUID_WICPixelFormat32bppPBGRA)?;
        let bitmap = unsafe { target.CreateBitmapFromWicBitmap(&premultiplied, None)? };
        if self.bitmaps.len() >= ICON_CACHE {
            self.bitmaps.clear();
        }
        self.bitmaps.insert(icon, bitmap.clone());
        Ok(Some(bitmap))
    }
}

/// A view of `source` in another 32-bit pixel format.
fn convert(wic: &IWICImagingFactory, source: &IWICBitmapSource, format: &GUID) -> crate::Result<IWICFormatConverter> {
    let converter = unsafe { wic.CreateFormatConverter()? };
    unsafe { converter.Initialize(source, format, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)? };
    Ok(converter)
}

/// Makes a Direct3D device (hardware, else WARP) that composition can use, and a Direct2D device on it.
fn rendering_device(factory: &ID2D1Factory1) -> crate::Result<ID2D1Device> {
    let d3d = d3d_device(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| d3d_device(D3D_DRIVER_TYPE_WARP))?;
    let dxgi: IDXGIDevice = d3d.cast()?;
    unsafe { factory.CreateDevice(&dxgi) }
}

fn d3d_device(driver: D3D_DRIVER_TYPE) -> crate::Result<ID3D11Device> {
    let mut device = None;
    unsafe {
        D3D11CreateDevice(
            None,
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?
    };
    device.ok_or(windows::core::Error::from(E_POINTER))
}

fn device_lost(code: HRESULT) -> bool {
    code == DXGI_ERROR_DEVICE_REMOVED || code == DXGI_ERROR_DEVICE_RESET || code == D2DERR_RECREATE_TARGET
}

/// A straight-alpha colour as Direct2D takes it.
fn colour(c: Rgba) -> D2D1_COLOR_F {
    let unit = |v: u8| f32::from(v) / 255.0;
    D2D1_COLOR_F { r: unit(c.r), g: unit(c.g), b: unit(c.b), a: unit(c.a) }
}

fn rounded(rect: RectF, radius: f32) -> D2D1_ROUNDED_RECT {
    let radius = radius.min(rect.w / 2.0).min(rect.h / 2.0).max(0.0);
    D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F { left: rect.x, top: rect.y, right: rect.right(), bottom: rect.bottom() },
        radiusX: radius,
        radiusY: radius,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Graphics::Imaging::WICDecodeMetadataCacheOnDemand;
    use windows::Win32::UI::WindowsAndMessaging::{IDI_APPLICATION, LoadIconW};

    fn font(family: &str, size: f32, bold: bool) -> Font {
        Font { family: family.to_string(), size, bold }
    }

    #[test]
    fn measures_text() {
        let measurer = TextMeasurer::new().unwrap();
        let regular = font("Segoe UI", 14.0, false);
        let (width, height) = measurer.text("Hello", &regular);
        assert!(width > 0.0 && height > 0.0, "{width} x {height}");
        let (longer, _) = measurer.text("Hello, world", &regular);
        assert!(longer > width, "{longer} <= {width}");
        let (bold, _) = measurer.text("Hello", &font("Segoe UI", 14.0, true));
        assert!(bold >= width, "{bold} < {width}");
    }

    /// Width, height and straight-alpha BGRA pixels of a PNG file.
    fn decode(path: &Path) -> (u32, u32, Vec<u8>) {
        let _com = Com::init();
        let wic: IWICImagingFactory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap() };
        let decoder = unsafe {
            wic.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)
                .unwrap()
        };
        let frame = unsafe { decoder.GetFrame(0).unwrap() };
        let pixels = convert(&wic, &frame.cast().unwrap(), &GUID_WICPixelFormat32bppBGRA).unwrap();
        let (mut width, mut height) = (0, 0);
        unsafe { pixels.GetSize(&mut width, &mut height).unwrap() };
        let mut buffer = vec![0; (width * height * 4) as usize];
        unsafe { pixels.CopyPixels(std::ptr::null(), width * 4, &mut buffer).unwrap() };
        (width, height, buffer)
    }

    #[test]
    fn a_shade_reaches_a_little_past_its_emoji() {
        let rect = RectF::new(10.0, 10.0, 40.0, 40.0);
        let (text, font) = ("\u{2601}\u{FE0F}".to_string(), font("Segoe UI", 28.0, false));
        let black = Rgba::rgb(0, 0, 0);
        let emoji = DrawOp::Text { rect, text: text.clone(), font: font.clone(), colour: black, centre: false };
        let shade = DrawOp::Shade { rect, text, font, colour: black.with_alpha(90) };
        let covered = |name: &str, ops: &[DrawOp]| {
            let path = std::env::temp_dir().join(format!("mochi-shade-{}-{name}.png", std::process::id()));
            render_png(ops, 60.0, 60.0, 2.0, None, &path).unwrap();
            let pixels = decode(&path).2;
            std::fs::remove_file(&path).unwrap();
            pixels.chunks(4).filter(|pixel| pixel[3] > 20).count()
        };
        let alone = covered("alone", std::slice::from_ref(&emoji));
        let shaded = covered("shaded", &[shade, emoji]);
        assert!(alone > 100 && shaded > alone && shaded < alone * 2, "{alone} pixels, {shaded} with a shade");
    }

    #[test]
    fn renders_png() {
        let fill = Rgba::rgb(0x4c, 0xc2, 0xff);
        let white = Rgba::rgb(255, 255, 255);
        let icon = unsafe { LoadIconW(None, IDI_APPLICATION).unwrap() };
        let ops = [
            DrawOp::Fill { rect: RectF::new(0.0, 0.0, 100.0, 32.0), radius: 16.0, colour: fill },
            DrawOp::Stroke {
                rect: RectF::new(0.5, 0.5, 99.0, 31.0),
                radius: 15.5,
                colour: white.with_alpha(80),
                width: 1.0,
            },
            DrawOp::Text {
                rect: RectF::new(0.0, 0.0, 32.0, 32.0),
                text: "\u{E7E8}".into(),
                font: font("Segoe Fluent Icons", 16.0, false),
                colour: white,
                centre: true,
            },
            DrawOp::Text {
                rect: RectF::new(32.0, 0.0, 40.0, 32.0),
                text: "Hello".into(),
                font: font("Segoe UI", 12.0, true),
                colour: white,
                centre: false,
            },
            DrawOp::AppIcon { rect: RectF::new(104.0, 0.0, 32.0, 32.0), icon: IconRef::borrowed(icon.0 as isize) },
            DrawOp::Mark { rect: RectF::new(140.0, 0.0, 32.0, 32.0), mark: Mark::OpenAi, colour: white },
            DrawOp::Mark { rect: RectF::new(176.0, 0.0, 32.0, 32.0), mark: Mark::Claude, colour: white },
        ];
        let scale = 1.5;
        let path = std::env::temp_dir().join(format!(
            "mochi-paint-{}-{}.png",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        render_png(&ops, 208.0, 32.0, scale, None, &path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let (width, height, pixels) = decode(&path);
        std::fs::remove_file(&path).unwrap();

        assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]));
        assert_eq!((width, height), (312, 48));
        let pixel = |x: u32, y: u32| {
            let i = ((y * width + x) * 4) as usize;
            [pixels[i + 2], pixels[i + 1], pixels[i], pixels[i + 3]]
        };
        // Inside the fill, clear of the text, the stroke and the rounded ends.
        let [r, g, b, a] = pixel((75.0 * scale) as u32, (16.0 * scale) as u32);
        for (got, want) in [(r, fill.r), (g, fill.g), (b, fill.b), (a, 255)] {
            assert!(got.abs_diff(want) <= 2, "{:?} is not {fill:?}", [r, g, b, a]);
        }
        assert_eq!(pixel(0, 0)[3], 0, "the corner outside the rounding is transparent");
        let icon_drawn = (156..204).any(|x| (0..48).any(|y| pixel(x, y)[3] > 0));
        assert!(icon_drawn, "the application icon left no pixels");
        for (name, from) in [("OpenAI", 210), ("Claude", 264)] {
            let solid = (from..from + 48).flat_map(|x| (0..48).map(move |y| (x, y)));
            let solid = solid.filter(|&(x, y)| pixel(x, y) == [255; 4]).count();
            assert!((400..1800).contains(&solid), "the {name} mark fills {solid} of 2304 pixels");
        }
        assert_eq!(pixel(234, 24)[3], 0, "the hole in the middle of the OpenAI mark is open");
    }
}
