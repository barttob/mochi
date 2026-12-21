//! Dragging into and out of Mochi's windows, and files on the clipboard, with OLE and the shell.

use std::cell::{Cell, RefCell};
use std::mem::{ManuallyDrop, offset_of, size_of};
use std::path::Path;
use std::sync::LazyLock;

use mochi_core::drag::{Carried, Effect};
use mochi_glaze::Theme;
use mochi_ui::{DrawOp, Font, RectF, glyph};
use windows::Win32::Foundation::{
    COLORREF, E_INVALIDARG, ERROR_FILE_NOT_FOUND, GlobalFree, HGLOBAL, HWND, POINT, POINTL, RPC_E_CHANGED_MODE, S_OK,
    SIZE,
};
use windows::Win32::Graphics::Gdi::{BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, DeleteObject};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, DVASPECT_CONTENT, FORMATETC, IDataObject, IStream, STGMEDIUM, STGMEDIUM_0,
    STREAM_SEEK_SET, TYMED_HGLOBAL, TYMED_ISTREAM,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE,
    DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, OleFlushClipboard, OleGetClipboard, OleInitialize, OleSetClipboard,
    OleUninitialize, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, CFSTR_FILECONTENTS, CFSTR_FILEDESCRIPTORW, CFSTR_INETURLW, CFSTR_PREFERREDDROPEFFECT,
    CLSID_DragDropHelper, DragQueryFileW, FD_ATTRIBUTES, FD_FILESIZE, FILEDESCRIPTORW, FILEGROUPDESCRIPTORW, HDROP,
    IDragSourceHelper, IDropTargetHelper, ILFree, SHCreateDataObject, SHCreateShellItemArrayFromIDLists, SHDRAGIMAGE,
    SHDoDragDrop, SHParseDisplayName,
};
use windows::core::{Error, HRESULT, HSTRING, PCWSTR, Ref, w};
use windows_core::implement;

use crate::window::Window;

/// Data dropped or pasted at once is read up to this many bytes; what would pass it is skipped.
const MAX_DATA: usize = 256 << 20;
/// Streams are read this many bytes at a time.
const STREAM_CHUNK: usize = 1 << 16;

/// What a window registered as a drop target hears while something is dragged over it.
#[derive(Debug, PartialEq, Eq)]
pub enum DropEvent {
    /// Something that can be dropped entered the window.
    Enter,
    /// It moved over the window.
    Over,
    /// It left without being dropped.
    Leave,
    /// It was dropped; what it carried, as read from its source.
    Drop(Vec<Carried>),
}

/// A window that takes drops while this lives.
pub struct DropTarget {
    window: Window,
}

impl DropTarget {
    /// Makes `window` take drops. `on_event` runs on the window's thread; for `Enter` and `Over` it returns whether
    /// to take the drop (the pointer then shows "copy"). Drops are only ever offered as a copy or a link, never as
    /// a move, so a source never deletes what it dragged in.
    pub fn register(window: &Window, on_event: impl FnMut(DropEvent) -> bool + 'static) -> crate::Result<Self> {
        ole_for_thread()?;
        // SAFETY: creates an in-process COM object; failure only means no drag image.
        let helper = unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }.ok();
        let target: IDropTarget = Target {
            hwnd: window.hwnd(),
            handler: RefCell::new(Box::new(on_event)),
            helper,
            readable: Cell::new(false),
        }
        .into();
        // SAFETY: the window belongs to this thread, which has OLE; OLE keeps its own reference to `target`.
        unsafe { RegisterDragDrop(window.hwnd(), &target) }?;
        Ok(Self { window: *window })
    }
}

impl Drop for DropTarget {
    fn drop(&mut self) {
        // SAFETY: registered in `register`; fails harmlessly when the window is already gone.
        let _ = unsafe { RevokeDragDrop(self.window.hwnd()) };
    }
}

/// Drags `items` out of `window` until the pointer is released, and returns what the drop did. Files (all of
/// `items` `Carried::File`) are offered to be moved when `moves`, else copied; one text or link is offered as a
/// copy. Call it with the left button down, on the window's thread, holding no borrows: it runs a message loop
/// until the drop.
pub fn drag_out(window: &Window, items: &[Carried], moves: bool) -> crate::Result<Effect> {
    ole_for_thread()?;
    let (data, files) = data_object(items)?;
    // The preview is optional; even a failure to draw it must not prevent a drop.
    let _ = drag_image(&data, items, window.dpi());
    let offered = if files && moves { DROPEFFECT_MOVE } else { DROPEFFECT_COPY };
    // SAFETY: OLE is initialised on this thread, which owns the window; the shell supplies the drop source.
    let done = unsafe { SHDoDragDrop(Some(window.hwnd()), &data, None, offered) }?;
    Ok(effect_of(done))
}

/// Give the shell a preview to move with the pointer throughout its modal drag loop.
fn drag_image(data: &IDataObject, items: &[Carried], dpi: u32) -> crate::Result<()> {
    // SAFETY: this thread has OLE; the helper runs in-process.
    let helper: IDragSourceHelper = unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }?;
    let (icon, label) = match items {
        [Carried::File(path)] => {
            let name = Path::new(path).file_name().and_then(|name| name.to_str()).unwrap_or(path);
            (glyph::FILE, name.to_owned())
        }
        [Carried::Link(url)] => (glyph::LINK, url.chars().take(128).collect()),
        [Carried::Text(text)] => {
            let line = text.trim_start().chars().take(128).take_while(|c| !c.is_control()).collect();
            (glyph::TEXT, line)
        }
        // `data_object` accepts multiple items only for files.
        _ => (glyph::COPY, format!("{} files", items.len())),
    };
    let theme = Theme::default();
    let bounds = RectF::new(0.0, 0.0, 208.0, 36.0);
    let ops = [
        DrawOp::Fill { rect: bounds, radius: theme.radius, colour: theme.palette.surface },
        DrawOp::Text {
            rect: RectF::new(0.0, 0.0, 36.0, bounds.h),
            text: icon.into(),
            font: Font { family: theme.icon_font, size: 16.0, bold: false },
            colour: theme.palette.accent,
            centre: true,
        },
        DrawOp::Text {
            rect: RectF::new(36.0, 0.0, bounds.w - 46.0, bounds.h),
            text: label,
            font: Font { family: theme.font, size: theme.font_size, bold: false },
            colour: theme.palette.text,
            centre: false,
        },
    ];
    let scale = dpi as f32 / 96.0;
    let px = |dip: f32| (dip * scale).round() as i32;
    let size = SIZE { cx: px(bounds.w), cy: px(bounds.h) };
    let (_, pixels) = crate::paint::render_bitmap(&ops, size.cx as u32, size.cy as u32, scale, None)?;
    // A top-down, 32-bit DIB has exactly WIC's row order and stride. The shell premultiplies alpha itself.
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size.cx,
            biHeight: -size.cy,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    // SAFETY: the header describes an uncompressed RGB bitmap; GDI allocates and owns the pixel storage.
    let bitmap = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) }?;
    let image = SHDRAGIMAGE {
        sizeDragImage: size,
        ptOffset: POINT { x: px(4.0), y: px(4.0) },
        hbmpDragImage: bitmap,
        crColorKey: COLORREF(u32::MAX),
    };
    let stride = size.cx as u32 * 4;
    // SAFETY: the fresh DIB has `size.cy` rows of `stride` bytes, exclusively writable until handed off.
    let buffer = unsafe { std::slice::from_raw_parts_mut(bits.cast(), stride as usize * size.cy as usize) };
    // SAFETY: copy the entire same-sized bitmap into the DIB, then give the helper the live bitmap and data.
    let result = unsafe { pixels.CopyPixels(std::ptr::null(), stride, buffer) }
        .and_then(|()| unsafe { helper.InitializeFromBitmap(&image, data) });
    if result.is_err() {
        // SAFETY: the shell takes ownership only on success.
        let _ = unsafe { DeleteObject(bitmap.into()) };
    }
    result
}

/// What is on the clipboard, read the way a drop is. Any thread.
pub fn read_clipboard() -> crate::Result<Vec<Carried>> {
    with_ole(|| {
        // SAFETY: OLE is initialised on this thread for the call.
        let data = unsafe { OleGetClipboard() }?;
        Ok(read(&data))
    })
}

/// Puts `items` on the clipboard: files as files (to paste in Explorer, as a cut when `moves`), or one text or
/// link as text. Any thread; the clipboard keeps the data after this returns.
pub fn write_clipboard(items: &[Carried], moves: bool) -> crate::Result<()> {
    with_ole(|| {
        let (data, files) = data_object(items)?;
        if files {
            let effect = if moves { DROPEFFECT_MOVE } else { DROPEFFECT_COPY };
            set_global(&data, FORMATS.preferred, &effect.0.to_le_bytes())?;
        }
        // SAFETY: OLE is initialised on this thread for the call.
        unsafe { OleSetClipboard(&data) }?;
        // SAFETY: as above; renders the data onto the clipboard so it outlives this thread's OLE.
        unsafe { OleFlushClipboard() }
    })
}

thread_local! {
    /// OLE was initialised on this thread for drags; it stays until the thread ends.
    static OLE: Cell<bool> = const { Cell::new(false) };
}

/// Initialises OLE on the calling (interface) thread once, for good.
fn ole_for_thread() -> crate::Result<()> {
    if !OLE.get() {
        // SAFETY: no reserved pointer; balanced by nothing on purpose, the thread keeps OLE until it ends.
        unsafe { OleInitialize(None) }?;
        OLE.set(true);
    }
    Ok(())
}

/// OLE on the calling thread while it lives.
struct Ole;

impl Ole {
    fn init() -> crate::Result<Self> {
        // SAFETY: no reserved pointer; S_FALSE (already initialised) is a success that `drop` balances too.
        unsafe { OleInitialize(None) }?;
        Ok(Self)
    }
}

impl Drop for Ole {
    fn drop(&mut self) {
        // SAFETY: balances the successful `OleInitialize` in `init`.
        unsafe { OleUninitialize() };
    }
}

/// Runs `work` with OLE: on the calling thread, or on a short-lived thread of its own when the caller is already
/// in the multithreaded apartment, where OLE cannot run.
fn with_ole<T: Send>(work: impl FnOnce() -> crate::Result<T> + Send) -> crate::Result<T> {
    match Ole::init() {
        Ok(_ole) => work(),
        Err(error) if error.code() == RPC_E_CHANGED_MODE => std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let _ole = Ole::init()?;
                    work()
                })
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        }),
        Err(error) => Err(error),
    }
}

/// Takes drops for one window.
#[implement(IDropTarget)]
struct Target {
    hwnd: HWND,
    handler: RefCell<Box<dyn FnMut(DropEvent) -> bool>>,
    /// Shows Windows' drag image over the window.
    helper: Option<IDropTargetHelper>,
    /// What is dragged over the window holds something `read` can read; the handler hears only of those.
    readable: Cell<bool>,
}

impl Target {
    /// The handler's answer; no drop while it is already running.
    fn call(&self, event: DropEvent) -> bool {
        self.handler.try_borrow_mut().is_ok_and(|mut handler| handler(event))
    }

    /// Answers OLE through `effect` (the source's allowed effects on the way in) and returns the answer.
    fn answer(effect: *mut DROPEFFECT, takes: bool) -> DROPEFFECT {
        if effect.is_null() {
            return DROPEFFECT_NONE;
        }
        // SAFETY: OLE passes a valid pointer to the allowed effects.
        let allowed = unsafe { *effect };
        let chosen = if takes { choose(allowed) } else { DROPEFFECT_NONE };
        // SAFETY: as above; OLE reads the chosen effect back from it.
        unsafe { *effect = chosen };
        chosen
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let readable = data.as_ref().is_some_and(readable);
        self.readable.set(readable);
        let chosen = Target::answer(effect, readable && self.call(DropEvent::Enter));
        if let (Some(helper), Some(data)) = (&self.helper, data.as_ref()) {
            // SAFETY: the window and data object are alive for the call.
            let _ = unsafe { helper.DragEnter(self.hwnd, data, &point(pt), chosen) };
        }
        Ok(())
    }

    fn DragOver(&self, _keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        let chosen = Target::answer(effect, self.readable.get() && self.call(DropEvent::Over));
        if let Some(helper) = &self.helper {
            // SAFETY: plain values; the helper was told of the drag in `DragEnter`.
            let _ = unsafe { helper.DragOver(&point(pt), chosen) };
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        if self.readable.take() {
            self.call(DropEvent::Leave);
        }
        if let Some(helper) = &self.helper {
            // SAFETY: the helper was told of the drag in `DragEnter`.
            let _ = unsafe { helper.DragLeave() };
        }
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let takes = self.readable.take() && {
            // The data object is only valid during this call, so it is read now.
            let items = data.as_ref().map(read).unwrap_or_default();
            let any = !items.is_empty();
            self.call(DropEvent::Drop(items)) && any
        };
        let chosen = Target::answer(effect, takes);
        if let (Some(helper), Some(data)) = (&self.helper, data.as_ref()) {
            // SAFETY: the data object is alive for the call.
            let _ = unsafe { helper.Drop(data, &point(pt), chosen) };
        }
        Ok(())
    }
}

fn point(pt: &POINTL) -> POINT {
    POINT { x: pt.x, y: pt.y }
}

/// A copy when the source allows it, else a link; never a move, so the source never deletes what was dropped.
fn choose(allowed: DROPEFFECT) -> DROPEFFECT {
    if allowed.0 & DROPEFFECT_COPY.0 != 0 {
        DROPEFFECT_COPY
    } else if allowed.0 & DROPEFFECT_LINK.0 != 0 {
        DROPEFFECT_LINK
    } else {
        DROPEFFECT_NONE
    }
}

fn effect_of(done: DROPEFFECT) -> Effect {
    if done.0 & DROPEFFECT_MOVE.0 != 0 {
        Effect::Move
    } else if done.0 & DROPEFFECT_COPY.0 != 0 {
        Effect::Copy
    } else if done.0 & DROPEFFECT_LINK.0 != 0 {
        Effect::Link
    } else {
        Effect::None
    }
}

/// The registered clipboard formats Mochi reads or writes.
struct Formats {
    descriptor: u16,
    contents: u16,
    url: u16,
    png: u16,
    preferred: u16,
}

static FORMATS: LazyLock<Formats> = LazyLock::new(|| {
    // SAFETY: every name is a static, NUL-terminated wide string.
    let register = |name: PCWSTR| unsafe { RegisterClipboardFormatW(name) } as u16;
    Formats {
        descriptor: register(CFSTR_FILEDESCRIPTORW),
        contents: register(CFSTR_FILECONTENTS),
        url: register(CFSTR_INETURLW),
        png: register(w!("PNG")),
        preferred: register(CFSTR_PREFERREDDROPEFFECT),
    }
});

fn format_etc(format: u16, tymed: i32, index: i32) -> FORMATETC {
    FORMATETC {
        cfFormat: format,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: index,
        tymed: tymed as u32,
    }
}

/// Whether `data` offers any format `read` reads.
fn readable(data: &IDataObject) -> bool {
    let f = &*FORMATS;
    [CF_HDROP.0, f.url, f.descriptor, f.png, CF_DIBV5.0, CF_DIB.0, CF_UNICODETEXT.0].into_iter().any(|format| {
        let wanted = format_etc(format, TYMED_HGLOBAL.0 | TYMED_ISTREAM.0, -1);
        // SAFETY: `wanted` is a valid FORMATETC for the call.
        (unsafe { data.QueryGetData(&wanted) }) == S_OK
    })
}

/// Data handed over by a data object; released on drop.
struct Medium(STGMEDIUM);

impl Medium {
    fn get(data: &IDataObject, format: u16, tymed: i32, index: i32) -> Option<Self> {
        let wanted = format_etc(format, tymed, index);
        // SAFETY: `wanted` is a valid FORMATETC for the call; the medium is released by `Medium`'s drop.
        unsafe { data.GetData(&wanted) }.ok().map(Self)
    }

    fn global(&self) -> Option<HGLOBAL> {
        if self.0.tymed != TYMED_HGLOBAL.0 as u32 {
            return None;
        }
        // SAFETY: `tymed` says the global field of the union is set.
        Some(unsafe { self.0.u.hGlobal })
    }

    fn stream(&self) -> Option<&IStream> {
        if self.0.tymed != TYMED_ISTREAM.0 as u32 {
            return None;
        }
        // SAFETY: `tymed` says the stream field of the union is set.
        unsafe { (*self.0.u.pstm).as_ref() }
    }

    /// Up to `limit` bytes of a global or stream medium (`declared` bytes at most, when its source said how many).
    fn bytes(&self, declared: Option<u64>, limit: usize) -> Option<Vec<u8>> {
        let limit = declared.map_or(limit, |declared| limit.min(usize::try_from(declared).unwrap_or(usize::MAX)));
        if let Some(global) = self.global() {
            return global_bytes(global, limit);
        }
        self.stream().map(|stream| stream_bytes(stream, declared, limit))
    }
}

impl Drop for Medium {
    fn drop(&mut self) {
        // SAFETY: the medium came from `GetData` and is released once.
        unsafe { ReleaseStgMedium(&mut self.0) };
    }
}

/// A copy of up to `limit` bytes of a global memory block.
fn global_bytes(global: HGLOBAL, limit: usize) -> Option<Vec<u8>> {
    // SAFETY: a global memory handle from a medium, alive until the medium is released.
    let size = unsafe { GlobalSize(global) };
    // SAFETY: as above.
    let pointer = unsafe { GlobalLock(global) };
    if pointer.is_null() {
        return None;
    }
    // SAFETY: the locked block holds `size` bytes.
    let bytes = unsafe { std::slice::from_raw_parts(pointer.cast::<u8>(), size.min(limit)) }.to_vec();
    // SAFETY: locked above; reports an "error" when the lock count reaches zero, which is fine.
    let _ = unsafe { GlobalUnlock(global) };
    Some(bytes)
}

/// Up to `limit` bytes of a stream, from its start.
fn stream_bytes(stream: &IStream, declared: Option<u64>, limit: usize) -> Vec<u8> {
    // Some sources hand over a stream left at its end; one that cannot seek is read from where it is.
    // SAFETY: no out pointer.
    let _ = unsafe { stream.Seek(0, STREAM_SEEK_SET, None) };
    let mut bytes = Vec::with_capacity(declared.map_or(0, |d| usize::try_from(d).unwrap_or(0).min(limit)));
    while bytes.len() < limit {
        let start = bytes.len();
        let want = STREAM_CHUNK.min(limit - start);
        bytes.resize(start + want, 0);
        let mut got = 0u32;
        // SAFETY: `bytes[start..]` holds `want` writable bytes.
        let result = unsafe { stream.Read(bytes[start..].as_mut_ptr().cast(), want as u32, Some(&mut got)) };
        bytes.truncate(start + (got as usize).min(want));
        if result.is_err() || got == 0 {
            break;
        }
    }
    bytes
}

/// UTF-16 text up to its first NUL.
fn wide(bytes: &[u8]) -> String {
    let units: Vec<u16> =
        bytes.as_chunks::<2>().0.iter().map(|&pair| u16::from_le_bytes(pair)).take_while(|&u| u != 0).collect();
    String::from_utf16_lossy(&units)
}

/// A global text format of `data`, if it has one that is not blank.
fn text_of(data: &IDataObject, format: u16) -> Option<String> {
    let bytes = Medium::get(data, format, TYMED_HGLOBAL.0, -1)?.bytes(None, MAX_DATA + 2)?;
    let text = wide(&bytes);
    if text.len() > MAX_DATA {
        eprintln!("mochi: dragdrop: skipped text over 256 MB");
        return None;
    }
    (!text.trim().is_empty()).then_some(text)
}

/// The first `read` rule a data object matches, in order: files on disk, a link, virtual files, a picture, text.
fn read(data: &IDataObject) -> Vec<Carried> {
    let f = &*FORMATS;
    let files = dropped_files(data);
    if !files.is_empty() {
        return files;
    }
    let virtuals = descriptors(data, f.descriptor);
    if virtuals.iter().all(|file| file.name.to_lowercase().ends_with(".url"))
        && let Some(url) = text_of(data, f.url)
    {
        return vec![Carried::Link(url.trim().to_owned())];
    }
    let contents = virtual_contents(data, f.contents, &virtuals);
    if !contents.is_empty() {
        return contents;
    }
    if let Some(picture) = picture(data, f.png) {
        return vec![picture];
    }
    text_of(data, CF_UNICODETEXT.0).map(|text| vec![classify(text)]).unwrap_or_default()
}

/// One web address (http or https, nothing else) is a link; anything else is text.
fn classify(text: String) -> Carried {
    let trimmed = text.trim();
    let lower = trimmed.get(..8).unwrap_or(trimmed).to_ascii_lowercase();
    let web = ["http://", "https://"].iter().any(|scheme| lower.starts_with(scheme) && trimmed.len() > scheme.len());
    if web && !trimmed.contains(char::is_whitespace) { Carried::Link(trimmed.to_owned()) } else { Carried::Text(text) }
}

/// Files and folders on disk (`CF_HDROP`).
fn dropped_files(data: &IDataObject) -> Vec<Carried> {
    let Some(medium) = Medium::get(data, CF_HDROP.0, TYMED_HGLOBAL.0, -1) else { return Vec::new() };
    let Some(global) = medium.global() else { return Vec::new() };
    let drop = HDROP(global.0);
    // SAFETY: the medium's global is an HDROP, alive until the medium is released.
    let count = unsafe { DragQueryFileW(drop, u32::MAX, None) };
    (0..count)
        .filter_map(|index| {
            // SAFETY: as above; asks for the length of path `index`.
            let len = unsafe { DragQueryFileW(drop, index, None) } as usize;
            let mut path = vec![0u16; len + 1];
            // SAFETY: as above; `path` holds the length plus a NUL.
            let copied = unsafe { DragQueryFileW(drop, index, Some(&mut path)) } as usize;
            (copied > 0).then(|| Carried::File(String::from_utf16_lossy(&path[..copied.min(len)])))
        })
        .collect()
}

/// A file that exists only as data, as its source describes it.
struct Virtual {
    name: String,
    size: Option<u64>,
    folder: bool,
}

/// The virtual files a data object describes (`FileGroupDescriptorW`).
fn descriptors(data: &IDataObject, format: u16) -> Vec<Virtual> {
    let Some(bytes) = Medium::get(data, format, TYMED_HGLOBAL.0, -1).and_then(|m| m.bytes(None, usize::MAX)) else {
        return Vec::new();
    };
    let Some(count) = bytes.get(..4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]) as usize) else {
        return Vec::new();
    };
    let first = offset_of!(FILEGROUPDESCRIPTORW, fgd);
    let size = size_of::<FILEDESCRIPTORW>();
    (0..count)
        .map_while(|index| {
            let start = first + index * size;
            let raw = bytes.get(start..start + size)?;
            // SAFETY: `raw` holds a whole FILEDESCRIPTORW; the read does not assume alignment.
            let file = unsafe { raw.as_ptr().cast::<FILEDESCRIPTORW>().read_unaligned() };
            // A copy: the descriptor is packed, so its fields cannot be borrowed.
            let name = file.cFileName;
            let end = name.iter().position(|&u| u == 0).unwrap_or(name.len());
            Some(Virtual {
                name: String::from_utf16_lossy(&name[..end]),
                size: (file.dwFlags & FD_FILESIZE.0 as u32 != 0)
                    .then(|| (u64::from(file.nFileSizeHigh) << 32) | u64::from(file.nFileSizeLow)),
                folder: file.dwFlags & FD_ATTRIBUTES.0 as u32 != 0
                    && file.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0,
            })
        })
        .collect()
}

/// The contents of the virtual files (`FileContents`), until they would pass `MAX_DATA` together.
fn virtual_contents(data: &IDataObject, format: u16, files: &[Virtual]) -> Vec<Carried> {
    let mut carried = Vec::new();
    let mut total = 0;
    let mut skipped = Vec::new();
    for (index, file) in files.iter().enumerate().filter(|(_, file)| !file.folder) {
        let room = MAX_DATA - total;
        if !skipped.is_empty() || file.size.is_some_and(|size| size > room as u64) {
            skipped.push(file.name.as_str());
            continue;
        }
        let Some(medium) = Medium::get(data, format, TYMED_HGLOBAL.0 | TYMED_ISTREAM.0, index as i32) else {
            eprintln!("mochi: dragdrop: cannot read {}", file.name);
            continue;
        };
        match medium.bytes(file.size, room + 1) {
            Some(bytes) if bytes.len() > room => skipped.push(file.name.as_str()),
            Some(bytes) => {
                total += bytes.len();
                carried.push(Carried::Data { name: file.name.clone(), bytes });
            }
            None => eprintln!("mochi: dragdrop: cannot read {}", file.name),
        }
    }
    if !skipped.is_empty() {
        eprintln!("mochi: dragdrop: skipped what would pass 256 MB: {}", skipped.join(", "));
    }
    carried
}

/// A picture: PNG as it is, else a device-independent bitmap as a .bmp file.
fn picture(data: &IDataObject, png: u16) -> Option<Carried> {
    let too_big = |bytes: &Vec<u8>| {
        let big = bytes.len() > MAX_DATA;
        if big {
            eprintln!("mochi: dragdrop: skipped a picture over 256 MB");
        }
        !big
    };
    if let Some(bytes) = Medium::get(data, png, TYMED_HGLOBAL.0 | TYMED_ISTREAM.0, -1)
        .and_then(|medium| medium.bytes(None, MAX_DATA + 1))
        .filter(|bytes| !bytes.is_empty())
    {
        return too_big(&bytes).then(|| Carried::Data { name: "Picture.png".into(), bytes });
    }
    let dib = [CF_DIBV5.0, CF_DIB.0]
        .into_iter()
        .find_map(|format| Medium::get(data, format, TYMED_HGLOBAL.0, -1)?.bytes(None, MAX_DATA + 1))?;
    too_big(&dib).then(|| bitmap_file(&dib)).flatten().map(|bytes| Carried::Data { name: "Picture.bmp".into(), bytes })
}

/// A .bmp file: a device-independent bitmap (header, colours, pixels) after a BITMAPFILEHEADER.
fn bitmap_file(dib: &[u8]) -> Option<Vec<u8>> {
    let u32_at = |at: usize| dib.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let header = u32_at(0)? as usize;
    let bit_count = dib.get(14..16).map(|b| u16::from_le_bytes([b[0], b[1]]))?;
    let compression = u32_at(16)?;
    let used = u32_at(32)? as usize;
    if header < 40 {
        return None;
    }
    // BITMAPINFOHEADER keeps BI_BITFIELDS (3) and BI_ALPHABITFIELDS (6) masks after itself; later headers inside.
    let masks = match (header, compression) {
        (40, 3) => 12,
        (40, 6) => 16,
        _ => 0,
    };
    let colours = if used > 0 {
        used
    } else if (1..=8).contains(&bit_count) {
        1 << bit_count
    } else {
        0
    };
    let pixels = header + masks + colours * 4;
    if pixels > dib.len() {
        return None;
    }
    let size = u32::try_from(14 + dib.len()).ok()?;
    let mut file = Vec::with_capacity(14 + dib.len());
    file.extend_from_slice(b"BM");
    file.extend_from_slice(&size.to_le_bytes());
    file.extend_from_slice(&[0; 4]);
    file.extend_from_slice(&(14 + pixels as u32).to_le_bytes());
    file.extend_from_slice(dib);
    Some(file)
}

/// PIDLs freed on drop.
struct Pidls(Vec<*mut ITEMIDLIST>);

impl Drop for Pidls {
    fn drop(&mut self) {
        for &pidl in &self.0 {
            // SAFETY: allocated by `SHParseDisplayName`, freed once.
            unsafe { ILFree(Some(pidl)) };
        }
    }
}

fn invalid(message: &str) -> Error {
    Error::new(E_INVALIDARG, message)
}

/// A data object carrying `items`, and whether they are files (all `Carried::File`, else one text or link).
fn data_object(items: &[Carried]) -> crate::Result<(IDataObject, bool)> {
    let paths: Option<Vec<&str>> = items
        .iter()
        .map(|item| match item {
            Carried::File(path) => Some(path.as_str()),
            _ => None,
        })
        .collect();
    match (items, paths) {
        ([], _) => Err(invalid("nothing to carry")),
        (_, Some(paths)) => Ok((files_object(&paths)?, true)),
        ([Carried::Text(text)], None) => Ok((text_object(text, None)?, false)),
        ([Carried::Link(link)], None) => Ok((text_object(link, Some(FORMATS.url))?, false)),
        _ => Err(invalid("only files, or one text or link, can be carried")),
    }
}

/// The shell's own data object for files, with every format Explorer offers for them.
fn files_object(paths: &[&str]) -> crate::Result<IDataObject> {
    let mut pidls = Pidls(Vec::with_capacity(paths.len()));
    for path in paths {
        let on_disk = Path::new(path);
        if !on_disk.is_absolute() || !on_disk.exists() {
            return Err(Error::new(HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0), format!("no file at {path}")));
        }
        let mut pidl = std::ptr::null_mut();
        // SAFETY: a NUL-terminated path and a valid out pointer; `pidls` frees the result.
        unsafe { SHParseDisplayName(&HSTRING::from(*path), None, &mut pidl, 0, None) }?;
        pidls.0.push(pidl);
    }
    let list: Vec<*const ITEMIDLIST> = pidls.0.iter().map(|&pidl| pidl.cast_const()).collect();
    // SAFETY: every PIDL is valid until `pidls` drops, after the array copies them.
    let array = unsafe { SHCreateShellItemArrayFromIDLists(&list) }?;
    // SAFETY: no bind context; asks the items for their data object.
    unsafe { array.BindToHandler(None, &BHID_DataObject) }
}

/// A data object with `text` as Unicode text, and also in `url` (the web address format) when given.
fn text_object(text: &str, url: Option<u16>) -> crate::Result<IDataObject> {
    // SAFETY: an empty shell data object; no folder, items or inner object.
    let data: IDataObject = unsafe { SHCreateDataObject(None, None, None) }?;
    let bytes: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    set_global(&data, CF_UNICODETEXT.0, &bytes)?;
    if let Some(url) = url {
        set_global(&data, url, &bytes)?;
    }
    Ok(data)
}

/// Gives `data` a copy of `bytes` in `format`, as global memory it then owns.
fn set_global(data: &IDataObject, format: u16, bytes: &[u8]) -> crate::Result<()> {
    // SAFETY: allocates a block of `bytes.len()` bytes; freed below unless the data object takes it.
    let global = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) }?;
    // SAFETY: the block was just allocated.
    let pointer = unsafe { GlobalLock(global) };
    if !pointer.is_null() {
        // SAFETY: the locked block holds at least `bytes.len()` bytes and does not overlap `bytes`.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), pointer.cast::<u8>(), bytes.len()) };
        // SAFETY: locked above.
        let _ = unsafe { GlobalUnlock(global) };
    }
    let medium = STGMEDIUM {
        tymed: TYMED_HGLOBAL.0 as u32,
        u: STGMEDIUM_0 { hGlobal: global },
        pUnkForRelease: ManuallyDrop::new(None),
    };
    let wanted = format_etc(format, TYMED_HGLOBAL.0, -1);
    let result = if pointer.is_null() {
        Err(Error::from_thread())
    } else {
        // SAFETY: valid FORMATETC and medium; with `release` the data object owns the block when this succeeds.
        unsafe { data.SetData(&wanted, &medium, true) }
    };
    if result.is_err() {
        // SAFETY: the block was allocated above and nothing took it.
        let _ = unsafe { GlobalFree(Some(global)) };
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_back_files_text_and_links() {
        let dir = std::env::temp_dir().join(format!("mochi-dragdrop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let paths = ["one.txt", "two words.txt"].map(|name| {
            let path = dir.join(name);
            std::fs::write(&path, name).unwrap();
            Carried::File(path.to_string_lossy().into_owned())
        });
        let result = with_ole(|| {
            let mut read_back = Vec::new();
            for items in [
                paths.to_vec(),
                vec![Carried::Text("two\nlines".into())],
                vec![Carried::Link("https://example.com/a?b=c".into())],
            ] {
                let (data, _) = data_object(&items)?;
                drag_image(&data, &items, 144)?;
                read_back.push((read(&data), items));
            }
            Ok(read_back)
        });
        for (read_back, items) in result.unwrap() {
            assert_eq!(read_back.len(), items.len());
            for (actual, expected) in read_back.iter().zip(&items) {
                match (actual, expected) {
                    // Explorer can expand an 8.3 alias in the temp directory path.
                    (Carried::File(actual), Carried::File(expected)) => {
                        assert_eq!(std::fs::canonicalize(actual).unwrap(), std::fs::canonicalize(expected).unwrap());
                    }
                    _ => assert_eq!(actual, expected),
                }
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reads_virtual_files_and_pictures() {
        let result = with_ole(|| {
            // SAFETY: an empty shell data object.
            let data: IDataObject = unsafe { SHCreateDataObject(None, None, None) }?;
            let size = size_of::<FILEDESCRIPTORW>();
            let first = offset_of!(FILEGROUPDESCRIPTORW, fgd);
            let mut group = vec![0u8; first + size];
            group[..4].copy_from_slice(&1u32.to_le_bytes());
            let at = |field: usize| first + field;
            group[at(offset_of!(FILEDESCRIPTORW, dwFlags))..][..4]
                .copy_from_slice(&(FD_FILESIZE.0 as u32).to_le_bytes());
            group[at(offset_of!(FILEDESCRIPTORW, nFileSizeLow))..][..4].copy_from_slice(&3u32.to_le_bytes());
            let name: Vec<u8> = "photo.png".encode_utf16().flat_map(u16::to_le_bytes).collect();
            group[at(offset_of!(FILEDESCRIPTORW, cFileName))..][..name.len()].copy_from_slice(&name);
            set_global(&data, FORMATS.png, b"png")?;
            let picture = read(&data);
            set_global(&data, FORMATS.descriptor, &group)?;
            // The block is bigger than the declared size; only the declared bytes are read.
            set_global(&data, FORMATS.contents, b"abcdef")?;
            Ok((picture, read(&data)))
        });
        let (picture, file) = result.unwrap();
        assert_eq!(picture, [Carried::Data { name: "Picture.png".into(), bytes: b"png".to_vec() }]);
        assert_eq!(file, [Carried::Data { name: "photo.png".into(), bytes: b"abc".to_vec() }]);
    }

    #[test]
    fn refuses_what_cannot_be_carried() {
        let result = with_ole(|| {
            Ok([
                vec![],
                vec![Carried::Text("a".into()), Carried::Text("b".into())],
                vec![Carried::File("C:\\no\\such\\mochi\\file".into())],
                vec![Carried::Data { name: "a".into(), bytes: vec![1] }],
            ]
            .map(|items| data_object(&items).is_err()))
        });
        assert_eq!(result.unwrap(), [true; 4]);
    }

    #[test]
    fn one_web_address_is_a_link() {
        assert_eq!(classify(" https://a.b/c ".into()), Carried::Link("https://a.b/c".into()));
        assert_eq!(classify("HTTP://a.b".into()), Carried::Link("HTTP://a.b".into()));
        assert_eq!(classify("https://a.b c".into()), Carried::Text("https://a.b c".into()));
        assert_eq!(classify("https://".into()), Carried::Text("https://".into()));
        assert_eq!(classify("ftp://a.b".into()), Carried::Text("ftp://a.b".into()));
    }

    #[test]
    fn bitmaps_get_a_file_header() {
        // A 1x1, 8-bit BITMAPINFOHEADER bitmap with two colours used, then one padded row of pixels.
        let mut dib = vec![0u8; 40];
        dib[0] = 40;
        dib[14] = 8;
        dib[32] = 2;
        dib.extend_from_slice(&[0; 8]);
        dib.extend_from_slice(&[1, 0, 0, 0]);
        let file = bitmap_file(&dib).unwrap();
        assert_eq!(&file[..2], b"BM");
        assert_eq!(u32::from_le_bytes(file[2..6].try_into().unwrap()) as usize, file.len());
        assert_eq!(u32::from_le_bytes(file[10..14].try_into().unwrap()), 14 + 40 + 8);
        assert!(bitmap_file(&dib[..40]).is_none());
    }
}
