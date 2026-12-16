//! Live window previews drawn by DWM itself, so Mochi never holds a copy of the pixels.

use mochi_core::geometry::Rect;
use windows::Win32::Foundation::{FALSE, TRUE};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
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
