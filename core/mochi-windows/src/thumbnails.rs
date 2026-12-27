//! Live window previews drawn by DWM itself, so Mochi never holds a copy of the pixels.

use mochi_core::geometry::Rect;
use mochi_ui::{DrawOp, RectF, grid};
use windows::Win32::Foundation::{FALSE, TRUE};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE, DWM_TNP_SOURCECLIENTAREAONLY,
    DWM_TNP_VISIBLE, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties,
};

use crate::toplevel::WindowId;
use crate::window::{Window, to_rect};

/// A live preview of `source` inside a window of ours. Removed on drop.
pub struct Thumbnail(isize);

impl Thumbnail {
    /// Registers a preview; it stays invisible until `show`.
    pub fn register(host: &Window, source: WindowId) -> crate::Result<Self> {
        unsafe { DwmRegisterThumbnail(host.hwnd(), source.hwnd()) }.map(Self)
    }

    /// Size of the source window in physical pixels.
    pub fn source_size(&self) -> crate::Result<(i32, i32)> {
        unsafe { DwmQueryThumbnailSourceSize(self.0) }.map(|size| (size.cx, size.cy))
    }

    /// Shows the part of the preview in `rect` that is also in `clip`, in the host's client coordinates.
    fn show_within(&self, rect: Rect, clip: Rect) -> crate::Result<()> {
        let (x, y) = (rect.x.max(clip.x), rect.y.max(clip.y));
        let part = Rect::new(x, y, rect.right().min(clip.right()) - x, rect.bottom().min(clip.bottom()) - y);
        if part == rect || part.width <= 0 || part.height <= 0 {
            return self.show(rect);
        }
        let (w, h) = self.source_size()?;
        let across = |at: i32| (i64::from(at - rect.x) * i64::from(w) / i64::from(rect.width.max(1))) as i32;
        let down = |at: i32| (i64::from(at - rect.y) * i64::from(h) / i64::from(rect.height.max(1))) as i32;
        let (left, top) = (across(part.x), down(part.y));
        let source = Rect::new(left, top, across(part.right()) - left, down(part.bottom()) - top);
        let properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_VISIBLE | DWM_TNP_SOURCECLIENTAREAONLY,
            rcDestination: to_rect(part),
            rcSource: to_rect(source),
            fVisible: TRUE,
            fSourceClientAreaOnly: FALSE,
            ..Default::default()
        };
        unsafe { DwmUpdateThumbnailProperties(self.0, &properties) }
    }

    /// Shows the preview in `rect`, in the host's client coordinates.
    pub fn show(&self, rect: Rect) -> crate::Result<()> {
        let properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_SOURCECLIENTAREAONLY,
            rcDestination: to_rect(rect),
            fVisible: TRUE,
            fSourceClientAreaOnly: FALSE,
            ..Default::default()
        };
        unsafe { DwmUpdateThumbnailProperties(self.0, &properties) }
    }
}

impl Drop for Thumbnail {
    fn drop(&mut self) {
        let _ = unsafe { DwmUnregisterThumbnail(self.0) };
    }
}

/// Live previews in one window, one per `DrawOp::Thumbnail` it draws. Drop it before the window it draws in.
#[derive(Default)]
pub struct Previews(Vec<(isize, Thumbnail)>);

impl Previews {
    /// Shows a preview in every thumbnail box of `ops` (DIPs from `host`'s top left, at `scale`), fitted to its
    /// window's shape and centred, keeping the previews already registered and removing the rest.
    pub fn sync(&mut self, host: &Window, ops: &[DrawOp], scale: f32) {
        let (width, height) = host.client_size();
        self.sync_within(host, ops, scale, Rect::new(0, 0, width, height));
    }

    /// `sync` for a look that takes only `panel` of its window (client pixels): `ops` count from the panel's top left,
    /// and nothing shows beside it.
    pub fn sync_within(&mut self, host: &Window, ops: &[DrawOp], scale: f32, panel: Rect) {
        let mut old = std::mem::take(&mut self.0);
        for op in ops {
            let DrawOp::Thumbnail { rect, window } = op else { continue };
            let cell = px(*rect, scale);
            let cell = Rect::new(cell.x + panel.x, cell.y + panel.y, cell.width, cell.height);
            if !cell.overlaps(&panel) {
                continue;
            }
            let thumbnail = match old.iter().position(|(w, _)| w == window) {
                Some(i) => old.swap_remove(i).1,
                None => match Thumbnail::register(host, WindowId::from_raw(*window)) {
                    Ok(thumbnail) => thumbnail,
                    // The window closed meanwhile; its box stays empty until the look changes.
                    Err(_) => continue,
                },
            };
            let (w, h) = thumbnail.source_size().unwrap_or((cell.width, cell.height));
            let place = grid::fit(w, h, cell);
            if place.overlaps(&panel) && thumbnail.show_within(place, panel).is_ok() {
                self.0.push((*window, thumbnail));
            }
        }
    }

    /// Removes every preview.
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// Physical pixels covered by a DIP rectangle.
fn px(r: RectF, scale: f32) -> Rect {
    let (x, y) = ((r.x * scale).round() as i32, (r.y * scale).round() as i32);
    Rect::new(x, y, (r.right() * scale).round() as i32 - x, (r.bottom() * scale).round() as i32 - y)
}
