//! The camera's picture, frame by frame. The camera runs exactly while a `Camera` lives, and other programs can use
//! it meanwhile.

use mochi_core::events::Picture;
use windows::Devices::Enumeration::{DeviceClass, DeviceInformation};
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, BitmapSize, SoftwareBitmap};
use windows::Media::Capture::Frames::{MediaFrameReader, MediaFrameReaderStartStatus, MediaFrameSourceKind};
use windows::Media::Capture::{
    MediaCapture, MediaCaptureInitializationSettings, MediaCaptureMemoryPreference, MediaCaptureSharingMode,
    StreamingCaptureMode,
};
use windows::Media::MediaProperties::MediaEncodingSubtypes;
use windows::Storage::Streams::{Buffer, DataReader};
use windows::Win32::Foundation::{E_ACCESSDENIED, E_FAIL};

/// Pixels of a frame's shorter side: enough for the mirror at 150%.
const SIDE: u32 = 480;

#[derive(Debug)]
pub enum CameraError {
    /// There is no camera, or none with the name asked for.
    Missing,
    /// Windows' privacy settings keep the camera from desktop apps.
    Denied,
    Failed(crate::Error),
}

impl From<crate::Error> for CameraError {
    fn from(error: crate::Error) -> Self {
        if error.code() == E_ACCESSDENIED { Self::Denied } else { Self::Failed(error) }
    }
}

pub struct Camera {
    capture: MediaCapture,
    reader: MediaFrameReader,
}

impl Camera {
    /// Starts the first camera, or the first with `name` in its name whatever its case. Takes a second or so: call
    /// it away from the interface thread.
    pub fn start(name: Option<&str>) -> Result<Self, CameraError> {
        let name = name.map(str::to_lowercase);
        let devices = DeviceInformation::FindAllAsyncDeviceClass(DeviceClass::VideoCapture)?.join()?;
        let device = devices
            .into_iter()
            .filter(|device| device.IsEnabled().unwrap_or(false))
            .find(|device| match &name {
                Some(name) => device.Name().is_ok_and(|own| own.to_string_lossy().to_lowercase().contains(name)),
                None => true,
            })
            .ok_or(CameraError::Missing)?;
        let settings = MediaCaptureInitializationSettings::new()?;
        settings.SetVideoDeviceId(&device.Id()?)?;
        settings.SetStreamingCaptureMode(StreamingCaptureMode::Video)?;
        settings.SetMemoryPreference(MediaCaptureMemoryPreference::Cpu)?;
        settings.SetSharingMode(MediaCaptureSharingMode::SharedReadOnly)?;
        let capture = MediaCapture::new()?;
        let reader = (|| {
            capture.InitializeWithSettingsAsync(&settings)?.join()?;
            reader(&capture)
        })();
        match reader {
            Ok(reader) => Ok(Self { capture, reader }),
            Err(error) => {
                let _ = capture.Close();
                Err(error.into())
            }
        }
    }

    /// The middle square of the newest frame, `mirrored` as in a mirror; None when there is none since the last call.
    pub fn frame(&self, mirrored: bool) -> crate::Result<Option<Picture>> {
        // Windows says "no new frame" with an empty reference, which arrives as an error with a success code.
        let frame = match self.reader.TryAcquireLatestFrame() {
            Ok(frame) => frame,
            Err(error) if error.code().is_ok() => return Ok(None),
            Err(error) => return Err(error),
        };
        let bitmap = frame.VideoMediaFrame().and_then(|video| video.SoftwareBitmap());
        let picture = match bitmap {
            Ok(bitmap) => picture(&bitmap, mirrored).map(Some),
            Err(error) if error.code().is_ok() => Ok(None),
            Err(error) => Err(error),
        };
        let _ = frame.Close();
        picture
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        if let Ok(stopping) = self.reader.StopAsync() {
            let _ = stopping.join();
        }
        let _ = self.reader.Close();
        let _ = self.capture.Close();
    }
}

/// A running reader of the camera's colour picture, scaled down by Windows.
fn reader(capture: &MediaCapture) -> crate::Result<MediaFrameReader> {
    let failed = |what: &str| crate::Error::new(E_FAIL, what);
    let source = capture
        .FrameSources()?
        .into_iter()
        .filter_map(|entry| entry.Value().ok())
        .find(|source| {
            source.Info().and_then(|info| info.SourceKind()).is_ok_and(|kind| kind == MediaFrameSourceKind::Color)
        })
        .ok_or_else(|| failed("the camera has no colour picture"))?;
    let format = source.CurrentFormat()?.VideoFormat()?;
    let (width, height) = scaled(format.Width()?, format.Height()?);
    let size = BitmapSize { Width: width, Height: height };
    let subtype = MediaEncodingSubtypes::Bgra8()?;
    let reader = capture.CreateFrameReaderWithSubtypeAndSizeAsync(&source, &subtype, size)?.join()?;
    if reader.StartAsync()?.join()? != MediaFrameReaderStartStatus::Success {
        let _ = reader.Close();
        return Err(failed("the camera did not start"));
    }
    Ok(reader)
}

/// The size a frame is made smaller to: `SIDE` for its shorter side, never larger than it is.
fn scaled(width: u32, height: u32) -> (u32, u32) {
    let short = width.min(height);
    if short <= SIDE {
        return (width, height);
    }
    // Whole, even sizes: scalers refuse odd ones.
    let fit = |side: u32| (side as u64 * u64::from(SIDE) / u64::from(short)) as u32 & !1;
    (fit(width), fit(height))
}

fn picture(bitmap: &SoftwareBitmap, mirrored: bool) -> crate::Result<Picture> {
    let bitmap = SoftwareBitmap::ConvertWithAlpha(bitmap, BitmapPixelFormat::Bgra8, BitmapAlphaMode::Ignore)?;
    let (width, height) = (bitmap.PixelWidth()? as usize, bitmap.PixelHeight()? as usize);
    let buffer = Buffer::Create((width * height * 4) as u32)?;
    bitmap.CopyToBuffer(&buffer)?;
    let mut bytes = vec![0; buffer.Length()? as usize];
    DataReader::FromBuffer(&buffer)?.ReadBytes(&mut bytes)?;
    if bytes.len() < width * height * 4 || width.min(height) == 0 {
        return Err(crate::Error::new(E_FAIL, "the camera gave half a picture"));
    }
    let (side, square) = middle(&bytes, width, height, mirrored);
    Ok(Picture::new(side as u32, square, None))
}

/// The middle square of `bytes` (four to a pixel, the top row first) and how wide it is, without transparency.
fn middle(bytes: &[u8], width: usize, height: usize, mirrored: bool) -> (usize, Vec<u8>) {
    let side = width.min(height);
    let (left, top) = ((width - side) / 2, (height - side) / 2);
    let mut out = Vec::with_capacity(side * side * 4);
    for row in bytes.chunks_exact(width * 4).skip(top).take(side) {
        let pixels = row[left * 4..(left + side) * 4].as_chunks::<4>().0.iter();
        let opaque = |p: &[u8; 4]| [p[0], p[1], p[2], 255];
        if mirrored {
            out.extend(pixels.rev().flat_map(opaque));
        } else {
            out.extend(pixels.flat_map(opaque));
        }
    }
    (side, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_middle_and_turns_it_round_for_a_mirror() {
        // One row of four pixels over another; the outer two of each fall away.
        let bytes: Vec<u8> = (0..8u8).flat_map(|n| [n, n, n, 0]).collect();
        let shades = |(side, square): (usize, Vec<u8>)| {
            assert_eq!((side, square.len()), (2, 16));
            assert!(square.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
            square.as_chunks::<4>().0.iter().map(|p| p[0]).collect::<Vec<_>>()
        };
        assert_eq!(shades(middle(&bytes, 4, 2, false)), [1, 2, 5, 6]);
        assert_eq!(shades(middle(&bytes, 4, 2, true)), [2, 1, 6, 5]);
        assert_eq!(shades(middle(&bytes, 2, 4, false)), [2, 3, 4, 5], "a camera held upright");
    }

    #[test]
    fn frames_are_only_made_smaller() {
        assert_eq!(scaled(1920, 1080), (852, 480));
        assert_eq!(scaled(1080, 1920), (480, 852));
        assert_eq!(scaled(640, 480), (640, 480));
        assert_eq!(scaled(320, 240), (320, 240));
    }

    #[test]
    fn reads_a_frame_as_windows_hands_it_out() {
        let bytes: Vec<u8> = (0..4u8).flat_map(|n| [n, 10 + n, 20 + n, 255]).collect();
        let writer = windows::Storage::Streams::DataWriter::new().unwrap();
        writer.WriteBytes(&bytes).unwrap();
        let buffer = writer.DetachBuffer().unwrap();
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, 2, 2).unwrap();
        let read = picture(&bitmap, false).unwrap();
        assert_eq!((read.side(), read.pixels()), (2, &bytes[..]));
    }

    #[test]
    fn a_camera_that_is_not_there_is_missing() {
        let found = Camera::start(Some("no camera is called this"));
        assert!(matches!(found, Err(CameraError::Missing)), "{:?}", found.err());
    }
}
