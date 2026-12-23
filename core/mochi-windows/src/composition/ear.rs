//! The outline of a notch's ear: the concave corner that joins the notch to the screen edge beside it.

use windows::Graphics::{IGeometrySource2D, IGeometrySource2D_Impl};
use windows::UI::Composition::CompositionPath;
use windows::Win32::Foundation::E_NOTIMPL;
use windows::Win32::Graphics::Direct2D::Common::{D2D_SIZE_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE, D2D1CreateFactory, ID2D1Factory, ID2D1Geometry,
};
use windows::Win32::System::WinRT::Graphics::Direct2D::{IGeometrySource2DInterop, IGeometrySource2DInterop_Impl};
use windows::core::{Interface, Ref, Result, implement};
use windows_numerics::Vector2;

/// How far an ear reaches under the shape it joins, so no gap shows between them. Pixels.
pub const LAP: f32 = 1.0;

/// Hands a Direct2D outline to Windows' compositor.
#[implement(IGeometrySource2D, IGeometrySource2DInterop)]
struct Outline(ID2D1Geometry);

impl IGeometrySource2D_Impl for Outline_Impl {}

impl IGeometrySource2DInterop_Impl for Outline_Impl {
    fn GetGeometry(&self) -> Result<ID2D1Geometry> {
        Ok(self.0.clone())
    }

    fn TryGetGeometryUsingFactory(&self, _: Ref<ID2D1Factory>) -> Result<ID2D1Geometry> {
        Err(E_NOTIMPL.into())
    }
}

/// An ear in a box `size + LAP` wide and `size` high. It fills the corner beside the shape and the screen edge, and
/// curves away from it.
pub fn path(size: f32, right: bool, bottom: bool) -> Result<CompositionPath> {
    // Drawn for the top left ear, and mirrored for the others.
    let at =
        |x: f32, y: f32| Vector2 { X: if right { size + LAP - x } else { x }, Y: if bottom { size - y } else { y } };
    let factory: ID2D1Factory = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
    let geometry = unsafe { factory.CreatePathGeometry()? };
    let sink = unsafe { geometry.Open()? };
    let arc = D2D1_ARC_SEGMENT {
        point: at(0.0, 0.0),
        size: D2D_SIZE_F { width: size, height: size },
        rotationAngle: 0.0,
        sweepDirection: if right == bottom {
            D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
        } else {
            D2D1_SWEEP_DIRECTION_CLOCKWISE
        },
        arcSize: D2D1_ARC_SIZE_SMALL,
    };
    unsafe { sink.BeginFigure(at(0.0, 0.0), D2D1_FIGURE_BEGIN_FILLED) };
    unsafe { sink.AddLine(at(size + LAP, 0.0)) };
    unsafe { sink.AddLine(at(size + LAP, size)) };
    unsafe { sink.AddLine(at(size, size)) };
    unsafe { sink.AddArc(&arc) };
    unsafe { sink.EndFigure(D2D1_FIGURE_END_CLOSED) };
    unsafe { sink.Close()? };
    let source: IGeometrySource2D = Outline(geometry.cast()?).into();
    CompositionPath::Create(&source)
}
