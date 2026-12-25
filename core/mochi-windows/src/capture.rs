//! Pictures of the screen: copying its pixels, putting them on the clipboard, and Windows' own snipping tool.

use std::path::PathBuf;

use mochi_core::geometry::Rect;
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, HWND};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, HBITMAP, HDC, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::UI::Shell::{FOLDERID_Pictures, FOLDERID_Screenshots};

use crate::toplevel::WindowId;
use crate::{apps, keyboard, monitors, placement};

/// Pixels copied from the screen, three bytes each (blue, green, red), the top row first.
pub struct Shot {
    width: u32,
    height: u32,
    bytes: Vec<u8>,
}

/// Everything on the screen under the pointer.
pub fn screen() -> crate::Result<Shot> {
    let monitor = monitors::at_cursor().ok_or_else(|| crate::Error::new(E_FAIL, "there is no screen"))?;
    area(monitor.rect)
}

/// The part of the screen window `id` covers, with whatever lies over it.
pub fn window(id: WindowId) -> crate::Result<Shot> {
    let frame = placement::frame(id).ok_or_else(|| crate::Error::new(E_FAIL, "the window is gone"))?;
    let desktop = monitors::all().iter().map(|m| m.rect).reduce(around).unwrap_or_default();
    area(shared(frame, desktop))
}

/// Where Windows keeps screenshots.
pub fn folder() -> Option<PathBuf> {
    // The Screenshots folder does not exist before the first one is saved.
    apps::known_folder(&FOLDERID_Screenshots)
        .or_else(|| Some(apps::known_folder(&FOLDERID_Pictures)?.join("Screenshots")))
}

/// Opens Windows' snipping tool to choose a part of the screen (Win+Shift+S).
pub fn snip() {
    keyboard::win_shift(u16::from(b'S'));
}

/// Opens Windows' snipping tool to record a part of the screen (Win+Shift+R).
pub fn record() {
    keyboard::win_shift(u16::from(b'R'));
}

impl Shot {
    /// A white picture.
    #[cfg(test)]
    pub(crate) fn plain(width: u32, height: u32) -> Self {
        Self { width, height, bytes: vec![255; (width * height * 3) as usize] }
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The picture `times` as wide and tall, smoothly enlarged, with its size: four bytes a pixel, the last opaque.
    pub(crate) fn bgra(&self, times: u32) -> (u32, u32, Vec<u8>) {
        let (width, height) = (self.width * times, self.height * times);
        // The place in the picture that pixel `at` of the larger one shows, and how far on to the next it is, of 256.
        let from = |at: u32, most: u32| {
            let place = ((2 * at + 1) * 128 / times).saturating_sub(128).min((most - 1) * 256);
            (place / 256, (place / 256 + 1).min(most - 1), place % 256)
        };
        let columns: Vec<_> = (0..width).map(|x| from(x, self.width)).collect();
        let byte = |x: u32, y: u32, i: usize| u32::from(self.bytes[((y * self.width + x) * 3) as usize + i]);
        let mut out = Vec::with_capacity(width as usize * height as usize * 4);
        for (top, bottom, down) in (0..height).map(|y| from(y, self.height)) {
            for &(left, right, across) in &columns {
                for i in 0..3 {
                    let row = |y| byte(left, y, i) * (256 - across) + byte(right, y, i) * across;
                    out.push(((row(top) * (256 - down) + row(bottom) * down) >> 16) as u8);
                }
                out.push(255);
            }
        }
        (width, height, out)
    }

    pub fn png(&self) -> crate::Result<Vec<u8>> {
        crate::pictures::png(self.width, self.height, &self.bytes)
    }

    /// Puts the picture on the clipboard.
    pub fn copy(&self) -> crate::Result<()> {
        crate::clipboard::put_picture(&self.dib())
    }

    /// The picture as `CF_DIB` wants it: a header, then rows from the bottom up, each a multiple of four bytes long.
    fn dib(&self) -> Vec<u8> {
        let row = self.width as usize * 3;
        let padded = row.next_multiple_of(4);
        let mut out = Vec::with_capacity(HEADER + padded * self.height as usize);
        out.extend((HEADER as u32).to_le_bytes());
        out.extend(self.width.to_le_bytes());
        out.extend(self.height.to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(24u16.to_le_bytes());
        out.extend(BI_RGB.0.to_le_bytes());
        // The size, resolution and palette fields may all be 0 for plain pixels.
        out.resize(HEADER, 0);
        for line in self.bytes.chunks_exact(row).rev() {
            out.extend_from_slice(line);
            out.resize(out.len() + padded - row, 0);
        }
        out
    }
}

/// The size of a `BITMAPINFOHEADER`.
const HEADER: usize = 40;

/// The smallest rectangle with both in it.
fn around(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
}

/// The part both have; without width or height when there is none.
fn shared(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    Rect::new(x, y, (a.right().min(b.right()) - x).max(0), (a.bottom().min(b.bottom()) - y).max(0))
}

/// The screen's device context, given back on drop.
struct Screen(HDC);

impl Drop for Screen {
    fn drop(&mut self) {
        unsafe { ReleaseDC(None::<HWND>, self.0) };
    }
}

struct Memory(HDC);

impl Drop for Memory {
    fn drop(&mut self) {
        let _ = unsafe { DeleteDC(self.0) };
    }
}

struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

/// Copies `rect` (pixels, of any screens) as it looks now.
pub fn area(rect: Rect) -> crate::Result<Shot> {
    if rect.width <= 0 || rect.height <= 0 {
        return Err(crate::Error::new(E_INVALIDARG, "nothing of it is on a screen"));
    }
    let screen = Screen(unsafe { GetDC(None) });
    let bitmap = Bitmap(unsafe { CreateCompatibleBitmap(screen.0, rect.width, rect.height) });
    let memory = Memory(unsafe { CreateCompatibleDC(Some(screen.0)) });
    if screen.0.is_invalid() || bitmap.0.is_invalid() || memory.0.is_invalid() {
        return Err(crate::Error::new(E_FAIL, "Windows has no room for a picture of the screen"));
    }
    let before = unsafe { SelectObject(memory.0, bitmap.0.into()) };
    let copied = unsafe {
        BitBlt(memory.0, 0, 0, rect.width, rect.height, Some(screen.0), rect.x, rect.y, SRCCOPY | CAPTUREBLT)
    };
    // GetDIBits wants the bitmap out of every device context.
    unsafe { SelectObject(memory.0, before) };
    copied?;
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: rect.width,
            // Below zero: the top row first.
            biHeight: -rect.height,
            biPlanes: 1,
            biBitCount: 24,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let row = rect.width as usize * 3;
    let padded = row.next_multiple_of(4);
    let mut bytes = vec![0u8; padded * rect.height as usize];
    // SAFETY: `bytes` holds `height` rows of 24-bit pixels, each padded to four bytes, as `info` describes.
    let lines = unsafe {
        GetDIBits(memory.0, bitmap.0, 0, rect.height as u32, Some(bytes.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS)
    };
    if lines != rect.height {
        return Err(crate::Error::new(E_FAIL, "Windows did not give the picture of the screen"));
    }
    if padded != row {
        for line in 1..rect.height as usize {
            bytes.copy_within(line * padded..line * padded + row, line * row);
        }
        bytes.truncate(row * rect.height as usize);
    }
    Ok(Shot { width: rect.width as u32, height: rect.height as u32, bytes })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two pixels by two: red, green, then blue, white.
    fn shot() -> Shot {
        let bytes = [[0, 0, 255], [0, 255, 0], [255, 0, 0], [255, 255, 255]].concat();
        Shot { width: 2, height: 2, bytes }
    }

    #[test]
    fn pictures_for_the_clipboard_start_at_the_bottom_with_padded_rows() {
        let dib = shot().dib();
        assert_eq!(dib.len(), HEADER + 2 * 8);
        assert_eq!(dib[HEADER..], [255, 0, 0, 255, 255, 255, 0, 0, 0, 0, 255, 0, 255, 0, 0, 0]);
    }

    #[test]
    fn png_files_keep_the_colours() {
        let picture = crate::pictures::square(&shot().png().unwrap(), 2).unwrap();
        let expected = [[0, 0, 255, 255], [0, 255, 0, 255], [255, 0, 0, 255], [255; 4]].concat();
        assert_eq!(picture.pixels(), expected);
    }

    #[test]
    fn enlarging_keeps_the_corners_and_mixes_between() {
        let (width, height, same) = shot().bgra(1);
        assert_eq!((width, height), (2, 2));
        assert_eq!(same, [[0, 0, 255, 255], [0, 255, 0, 255], [255, 0, 0, 255], [255; 4]].concat());
        let (width, height, twice) = shot().bgra(2);
        assert_eq!((width, height, twice.len()), (4, 4, 64));
        assert_eq!(twice[..4], [0, 0, 255, 255]);
        assert_eq!(twice[60..], [255; 4]);
        assert_eq!(twice[4..8], [0, 63, 191, 255], "a quarter of the way from red to green");
    }

    #[test]
    fn windows_partly_off_the_screens_are_cut() {
        let desktop = around(Rect::new(0, 0, 100, 100), Rect::new(-50, 20, 50, 200));
        assert_eq!(desktop, Rect::new(-50, 0, 150, 220));
        assert_eq!(shared(Rect::new(80, -10, 100, 50), desktop), Rect::new(80, 0, 20, 40));
        assert_eq!(shared(Rect::new(500, 0, 10, 10), desktop).width, 0);
    }

    #[test]
    fn copies_an_odd_width_from_the_screen() {
        // Build machines may have no screen to copy.
        if let Some(monitor) = monitors::all().first() {
            let shot = area(Rect::new(monitor.rect.x, monitor.rect.y, 33, 7)).unwrap();
            assert_eq!((shot.width, shot.height, shot.bytes.len()), (33, 7, 33 * 7 * 3));
        }
        assert!(area(Rect::default()).is_err());
    }
}
