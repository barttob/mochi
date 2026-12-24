//! Pictures from other programs, such as a song's cover, decoded into small squares.

use mochi_core::events::Picture;
use mochi_glaze::{Rgba, dominant};
use windows::Win32::Foundation::{E_OUTOFMEMORY, E_POINTER};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat24bppBGR, GUID_WICPixelFormat32bppPBGRA,
    IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache, WICBitmapInterpolationModeFant,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand, WICRect,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, STREAM_SEEK_END, STREAM_SEEK_SET};
use windows::Win32::UI::Shell::SHCreateMemStream;

use crate::com::Com;

/// The middle square of an image file's bytes (any format Windows can decode), at most `side` pixels each way.
pub fn square(file: &[u8], side: u32) -> crate::Result<Picture> {
    let _com = Com::init();
    let wic: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let stream = unsafe { wic.CreateStream()? };
    // SAFETY: the stream reads `file`, which outlives every use of it below.
    unsafe { stream.InitializeFromMemory(file)? };
    let decoder = unsafe { wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)? };
    let frame = unsafe { decoder.GetFrame(0)? };
    let (mut width, mut height) = (0, 0);
    unsafe { frame.GetSize(&mut width, &mut height)? };
    let whole = width.min(height).max(1);
    let middle = WICRect {
        X: ((width - whole.min(width)) / 2) as i32,
        Y: ((height - whole.min(height)) / 2) as i32,
        Width: whole as i32,
        Height: whole as i32,
    };
    let clipper = unsafe { wic.CreateBitmapClipper()? };
    unsafe { clipper.Initialize(&frame, &middle)? };
    let side = side.min(whole);
    let scaler = unsafe { wic.CreateBitmapScaler()? };
    unsafe { scaler.Initialize(&clipper, side, side, WICBitmapInterpolationModeFant)? };
    let pixels = unsafe { wic.CreateFormatConverter()? };
    unsafe {
        pixels.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?
    };
    let mut bytes = vec![0; (side * side * 4) as usize];
    unsafe { pixels.CopyPixels(std::ptr::null(), side * 4, &mut bytes)? };
    // Every seventh pixel tells the colour as well as all of them do.
    let some: Vec<Rgba> = bytes.as_chunks::<4>().0.iter().step_by(7).map(|p| Rgba::rgb(p[2], p[1], p[0])).collect();
    let colour = lively(&some).map(|c| [c.r, c.g, c.b]);
    Ok(Picture::new(side, bytes, colour))
}

/// A PNG file of `width` × `height` pixels of three bytes (blue, green, red), the top row first.
pub(crate) fn png(width: u32, height: u32, bytes: &[u8]) -> crate::Result<Vec<u8>> {
    let _com = Com::init();
    let wic: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let stream = unsafe { SHCreateMemStream(None) }.ok_or_else(|| crate::Error::from(E_OUTOFMEMORY))?;
    let encoder = unsafe { wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())? };
    unsafe { encoder.Initialize(&stream, WICBitmapEncoderNoCache)? };
    let (mut frame, mut options) = (None, None);
    unsafe { encoder.CreateNewFrame(&mut frame, &mut options)? };
    let frame = frame.ok_or_else(|| crate::Error::from(E_POINTER))?;
    unsafe { frame.Initialize(options.as_ref())? };
    unsafe { frame.SetSize(width, height)? };
    let mut format = GUID_WICPixelFormat24bppBGR;
    unsafe { frame.SetPixelFormat(&mut format)? };
    unsafe { frame.WritePixels(height, width * 3, bytes)? };
    unsafe { frame.Commit()? };
    unsafe { encoder.Commit()? };
    let mut size = 0;
    unsafe { stream.Seek(0, STREAM_SEEK_END, Some(&mut size))? };
    unsafe { stream.Seek(0, STREAM_SEEK_SET, None)? };
    let mut file = vec![0; size as usize];
    let mut read = 0;
    // SAFETY: `file` has room for the `size` bytes asked for.
    unsafe { stream.Read(file.as_mut_ptr().cast(), size as u32, Some(&mut read)) }.ok()?;
    file.truncate(read as usize);
    Ok(file)
}

/// The colour that stands for a cover: that of its vivid parts where they are more than a detail, since most covers
/// are largely skin, paper or shadow.
fn lively(pixels: &[Rgba]) -> Option<Rgba> {
    let vivid = |c: &Rgba| c.r.max(c.g).max(c.b) - c.r.min(c.g).min(c.b) >= 90;
    let some: Vec<Rgba> = pixels.iter().copied().filter(vivid).collect();
    dominant(if some.len() * 25 >= pixels.len() { &some } else { pixels })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mochi_ui::{DrawOp, RectF};

    #[test]
    fn vivid_parts_speak_for_a_dull_cover_but_not_a_speck() {
        let (dull, yellow) = (Rgba::rgb(120, 100, 90), Rgba::rgb(240, 200, 30));
        let cover = |vivid: usize| [vec![yellow; vivid], vec![dull; 100 - vivid]].concat();
        assert_eq!(lively(&cover(10)), Some(yellow));
        assert_ne!(lively(&cover(2)), Some(yellow));
        assert_eq!(lively(&[]), None);
    }

    #[test]
    fn takes_the_middle_square_and_its_colour() {
        // A wide picture: red in the middle square, blue at both sides, as a video's cover with bars.
        let (red, blue) = (Rgba::rgb(200, 40, 40), Rgba::rgb(30, 40, 220));
        let ops = [
            DrawOp::Fill { rect: RectF::new(0.0, 0.0, 320.0, 180.0), radius: 0.0, colour: blue },
            DrawOp::Fill { rect: RectF::new(70.0, 0.0, 180.0, 180.0), radius: 0.0, colour: red },
        ];
        let path = std::env::temp_dir().join(format!("mochi-cover-{}.png", std::process::id()));
        crate::paint::render_png(&ops, 320.0, 180.0, 1.0, None, &path).unwrap();
        let file = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let picture = square(&file, 128).unwrap();
        assert_eq!((picture.side(), picture.pixels().len()), (128, 128 * 128 * 4));
        assert_eq!(picture.colour(), Some([red.r, red.g, red.b]));
        assert_eq!(square(&file, 1000).unwrap().side(), 180, "never enlarged");
        assert_eq!(picture, square(&file, 128).unwrap(), "the same cover is the same picture");
        assert!(square(b"not a picture", 128).is_err() && square(&[], 128).is_err());
    }
}
