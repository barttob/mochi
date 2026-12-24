//! Colours Windows chooses: dark or light mode, the accent colour, and the wallpaper's pixels.

use mochi_glaze::Rgba;
use windows::UI::ViewManagement::{UIColorType, UISettings};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory, WICBitmapDitherTypeNone,
    WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::HSTRING;

use crate::wallpaper;

fn colour(kind: UIColorType) -> Option<Rgba> {
    let c = UISettings::new().ok()?.GetColorValue(kind).ok()?;
    Some(Rgba { r: c.R, g: c.G, b: c.B, a: c.A })
}

/// True when Windows apps use dark mode (Settings > Personalisation > Colours).
pub fn dark_mode() -> bool {
    // Apps in dark mode get a light foreground.
    colour(UIColorType::Foreground).is_none_or(|fg| fg.luminance() > 0.5)
}

/// The Windows accent colour; Windows blue if it cannot be read.
pub fn accent() -> Rgba {
    colour(UIColorType::Accent).unwrap_or(Rgba::rgb(0, 120, 212))
}

/// The desktop wallpaper scaled down to at most 32×32 pixels, or None for a solid colour or an image Windows cannot
/// decode.
pub fn wallpaper_pixels() -> Option<Vec<Rgba>> {
    loop {
        let path = wallpaper::current()?;
        // The picture may have been moved away since; Windows shows a copy of its own.
        let pixels = pixels(&path).or_else(|| pixels(&windows_copy()?));
        // Another one may have come while a large picture was read.
        if wallpaper::current().as_ref() == Some(&path) {
            return pixels;
        }
    }
}

/// The file `SPI_GETDESKWALLPAPER` names. For a while after a change this can still be the one before.
fn windows_copy() -> Option<String> {
    let mut path = [0u16; 520];
    unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            path.len() as u32,
            Some(path.as_mut_ptr().cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .ok()?;
    }
    let len = path.iter().position(|&c| c == 0)?;
    if len == 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&path[..len]))
}

/// The picture at `path` scaled down to at most 32×32 pixels.
fn pixels(path: &str) -> Option<Vec<Rgba>> {
    let path = HSTRING::from(path);
    // Already initialised on interface threads; harmless (S_FALSE) when it was.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let decoder =
            factory.CreateDecoderFromFilename(&path, None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).ok()?;
        let scale = (32.0 / w.max(h).max(1) as f32).min(1.0);
        let (sw, sh) = (((w as f32 * scale) as u32).max(1), ((h as f32 * scale) as u32).max(1));
        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler.Initialize(&frame, sw, sh, WICBitmapInterpolationModeFant).ok()?;
        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &scaler,
                &GUID_WICPixelFormat32bppBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;
        let mut bytes = vec![0u8; (sw * sh * 4) as usize];
        converter.CopyPixels(std::ptr::null(), sw * 4, &mut bytes).ok()?;
        Some(bytes.as_chunks::<4>().0.iter().map(|p| Rgba { r: p[2], g: p[1], b: p[0], a: p[3] }).collect())
    }
}
