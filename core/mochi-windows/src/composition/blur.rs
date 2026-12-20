//! Direct2D effect description consumed by Windows.UI.Composition, without a Win2D dependency.

use std::cell::RefCell;

use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{
    IGraphicsEffect, IGraphicsEffect_Impl, IGraphicsEffectSource, IGraphicsEffectSource_Impl,
};
use windows::UI::Composition::{
    CompositionBackdropBrush, CompositionEffectBrush, CompositionEffectFactory, CompositionEffectFactoryLoadStatus,
    CompositionEffectSourceParameter, Compositor,
};
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, E_NOTIMPL};
use windows::Win32::Graphics::Direct2D::Common::D2D1_BORDER_MODE_HARD;
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1GaussianBlur, D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED, D2D1_GAUSSIANBLUR_PROP,
    D2D1_GAUSSIANBLUR_PROP_BORDER_MODE, D2D1_GAUSSIANBLUR_PROP_OPTIMIZATION, D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION,
};
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    GRAPHICS_EFFECT_PROPERTY_MAPPING, IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl,
};
use windows::core::{GUID, HSTRING, Interface, PCWSTR, Result, h, implement};

/// Panels normally share the same scale and theme. Keep only the latest factory per compositor.
#[derive(Default)]
pub(super) struct Blur {
    factory: RefCell<Option<(f32, CompositionEffectFactory)>>,
}

impl Blur {
    pub(super) fn brush(
        &self,
        compositor: &Compositor,
        host: &CompositionBackdropBrush,
        amount: f32,
    ) -> Result<CompositionEffectBrush> {
        // Direct2D caps standard deviation at 250 pixels, even on high-DPI displays.
        let amount = amount.min(250.0);
        let mut cached = self.factory.borrow_mut();
        let factory = match cached.as_ref() {
            Some((previous, factory)) if *previous == amount => factory,
            _ => &cached.insert((amount, Gaussian::factory(compositor, amount)?)).1,
        };
        let brush = factory.CreateBrush()?;
        // Shader compilation is asynchronous. A new brush can be bound while it is pending.
        use CompositionEffectFactoryLoadStatus as Status;
        if !matches!(factory.LoadStatus()?, Status::Success | Status::Pending) {
            factory.ExtendedError()?.ok()?;
            return Err(E_FAIL.into());
        }
        brush.SetSourceParameter(h!("Backdrop"), host)?;
        Ok(brush)
    }
}

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct Gaussian {
    amount: f32,
    source: IGraphicsEffectSource,
}

impl Gaussian {
    fn factory(compositor: &Compositor, amount: f32) -> Result<CompositionEffectFactory> {
        let source = CompositionEffectSourceParameter::Create(h!("Backdrop"))?.cast()?;
        let effect: IGraphicsEffect = Self { amount, source }.into();
        compositor.CreateEffectFactory(&effect)
    }
}

impl IGraphicsEffectSource_Impl for Gaussian_Impl {}

// The graph is immutable and uses indexed properties, not named animation targets.
impl IGraphicsEffect_Impl for Gaussian_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(HSTRING::new())
    }

    fn SetName(&self, _: &HSTRING) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

impl IGraphicsEffectD2D1Interop_Impl for Gaussian_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(CLSID_D2D1GaussianBlur)
    }

    fn GetNamedPropertyMapping(&self, _: &PCWSTR, _: *mut u32, _: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING) -> Result<()> {
        Err(E_INVALIDARG.into())
    }

    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(3)
    }

    fn GetProperty(&self, index: u32) -> Result<IPropertyValue> {
        match D2D1_GAUSSIANBLUR_PROP(index as i32) {
            D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION => PropertyValue::CreateSingle(self.amount)?,
            D2D1_GAUSSIANBLUR_PROP_OPTIMIZATION => {
                PropertyValue::CreateUInt32(D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED.0 as u32)?
            }
            // Clamp at the edges instead of blending the panel perimeter with transparent black.
            D2D1_GAUSSIANBLUR_PROP_BORDER_MODE => PropertyValue::CreateUInt32(D2D1_BORDER_MODE_HARD.0 as u32)?,
            _ => return Err(E_INVALIDARG.into()),
        }
        .cast()
    }

    fn GetSourceCount(&self) -> Result<u32> {
        Ok(1)
    }

    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        if index != 0 {
            return Err(E_INVALIDARG.into());
        }
        Ok(self.source.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaussian_accepts_host_backdrop() -> Result<()> {
        let compositor = crate::composition::Compositor::for_current_thread().expect("create compositor");
        let c = compositor.inner();
        let host = c.CreateHostBackdropBrush().expect("create host backdrop");
        let sprite = c.CreateSpriteVisual().expect("create target sprite");
        for amount in [18.0, 60.0] {
            let brush = compositor.blur.brush(c, &host, amount).expect("create Gaussian effect brush");
            sprite.SetBrush(&brush)?;
            assert_eq!(brush.GetSourceParameter(h!("Backdrop"))?, host.cast()?);
        }
        Ok(())
    }
}
