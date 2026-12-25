//! Reading the text in a picture with the text recognition built into Windows. It runs on this PC.

use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Foundation::E_FAIL;

use crate::capture::Shot;
use crate::layouts;

/// Pictures up to this many pixels are read at twice their size: letters as small as a screen's are read better so.
const SMALL: u64 = 4_000_000;

/// The lines of text in the picture, from the top; empty when there is none. Takes from tens of milliseconds to a
/// second or so.
pub fn read(shot: &Shot) -> crate::Result<Vec<String>> {
    let engine = engine()?;
    let most = OcrEngine::MaxImageDimension()?;
    let (width, height) = shot.size();
    if width.max(height) > most {
        return Err(crate::Error::new(E_FAIL, "the area is too large"));
    }
    let twice = width.max(height) * 2 <= most && u64::from(width) * u64::from(height) <= SMALL;
    let (width, height, pixels) = shot.bgra(if twice { 2 } else { 1 });
    let writer = DataWriter::new()?;
    writer.WriteBytes(&pixels)?;
    let (buffer, format) = (writer.DetachBuffer()?, BitmapPixelFormat::Bgra8);
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&buffer, format, width as i32, height as i32)?;
    let result = engine.RecognizeAsync(&bitmap)?.join()?;
    result.Lines()?.into_iter().map(|line| Ok(line.Text()?.to_string_lossy())).collect()
}

/// Reads the language typed in, when Windows can; else the first of the user's languages it can.
fn engine() -> crate::Result<OcrEngine> {
    let typed = layouts::current_language()
        .and_then(|tag| Language::CreateLanguage(&tag).ok())
        .filter(|language| OcrEngine::IsLanguageSupported(language).unwrap_or(false))
        .and_then(|language| OcrEngine::TryCreateFromLanguage(&language).ok());
    // Windows answers with nothing when it knows none of them.
    typed.or_else(|| OcrEngine::TryCreateFromUserProfileLanguages().ok()).ok_or_else(|| {
        crate::Error::new(E_FAIL, "Windows has no text recognition for your languages; its language settings add it")
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_empty_part_of_the_screen_has_no_lines() {
        let blank = crate::capture::Shot::plain(120, 60);
        // Some Windows installations come without any text recognition.
        if super::engine().is_ok() {
            assert_eq!(super::read(&blank).unwrap(), Vec::<String>::new());
        }
    }
}
