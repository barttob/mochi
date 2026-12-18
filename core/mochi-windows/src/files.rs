//! Finding files by name, through Everything's window messages when it runs or through the Windows Search index.

use std::cell::{Cell, RefCell};
use std::sync::Once;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Search::{
    DB_S_ENDOFROWSET, DBACCESSOR_ROWDATA, DBBINDING, DBMEMOWNER_CLIENTOWNED, DBPARAMIO_NOTPARAM, DBPART_LENGTH,
    DBPART_STATUS, DBPART_VALUE, DBSTATUS_S_OK, DBTYPE_WSTR, HACCESSOR, IAccessor, ICommandText, IDBCreateCommand,
    IDBCreateSession, IDBInitialize, IDataInitialize, IRowset, MSDAINITIALIZE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW, HWND_MESSAGE, MSG,
    MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostQuitMessage, QS_ALLINPUT,
    RegisterClassExW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_COPYDATA, WM_QUIT,
    WNDCLASSEXW,
};
use windows::core::{GUID, HSTRING, IUnknown, Interface, PCWSTR, w};

use crate::com::Com;

/// A file or folder a search found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundFile {
    /// The full path.
    pub path: String,
    pub folder: bool,
}

/// Everything's hidden window: 1.4's class, then 1.5 alpha's.
const EVERYTHING_CLASSES: [PCWSTR; 2] =
    [w!("EVERYTHING_TASKBAR_NOTIFICATION"), w!("EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)")];
/// `EVERYTHING_IPC_COPYDATA_QUERY2W`: a query with a UTF-16 search.
const QUERY2W: usize = 18;
/// `EVERYTHING_IPC_QUERY2_REQUEST_NAME | _PATH`.
const REQUEST_NAME_AND_PATH: u32 = 0x1 | 0x2;
/// `EVERYTHING_IPC_SORT_NAME_ASCENDING`.
const SORT_BY_NAME: u32 = 1;
/// `EVERYTHING_IPC_FOLDER | EVERYTHING_IPC_DRIVE`: an item flag for folders and drive roots.
const ITEM_FOLDER: u32 = 0x1 | 0x2;
const REPLY_CLASS: PCWSTR = w!("MochiEverythingReply");

/// True while Everything runs, so `search_everything` can ask it.
pub fn everything_running() -> bool {
    everything_window().is_some()
}

fn everything_window() -> Option<HWND> {
    EVERYTHING_CLASSES.into_iter().find_map(|class| unsafe { FindWindowW(class, PCWSTR::null()) }.ok())
}

thread_local! {
    /// The reply id this thread waits for, and the reply once it comes.
    static AWAITED: Cell<usize> = const { Cell::new(0) };
    static REPLY: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
}

/// Up to `max` files and folders whose names match `query` (Everything's own search syntax), sorted by name, asked
/// of the running Everything through its window messages. Pumps the calling thread's messages until the answer
/// comes, at most `timeout`. Fails when Everything does not run, refuses or does not answer in time.
pub fn search_everything(query: &str, max: usize, timeout: Duration) -> crate::Result<Vec<FoundFile>> {
    let everything = everything_window().ok_or_else(|| crate::Error::new(E_FAIL, "Everything is not running"))?;
    ask_everything(everything, query, max, timeout)
}

/// Sends the query to the Everything window `everything` and waits for its answer.
fn ask_everything(everything: HWND, query: &str, max: usize, timeout: Duration) -> crate::Result<Vec<FoundFile>> {
    if max == 0 {
        return Ok(Vec::new());
    }
    let deadline = Instant::now() + timeout;
    let window = ReplyWindow::new()?;
    // Each query gets its own reply id, so a late answer to an earlier one is not taken for this one's.
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let reply_id = 0x4D4F_0000 | (NEXT.fetch_add(1, Ordering::Relaxed) & 0xFFFF);
    AWAITED.set(reply_id as usize);
    REPLY.set(None);

    // EVERYTHING_IPC_QUERY2: seven DWORDs (the reply window's handle fits 32 bits), then the null-terminated search.
    let header = [
        window.0.0 as usize as u32,
        reply_id,
        0, // search flags: matching case, whole words, paths and regular expressions all off
        0, // offset
        u32::try_from(max).unwrap_or(u32::MAX),
        REQUEST_NAME_AND_PATH,
        SORT_BY_NAME,
    ];
    let mut data: Vec<u8> = header.iter().flat_map(|word| word.to_le_bytes()).collect();
    data.extend(query.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    let copy = COPYDATASTRUCT { dwData: QUERY2W, cbData: data.len() as u32, lpData: data.as_mut_ptr().cast() };
    let mut accepted = 0usize;
    let wait = deadline.saturating_duration_since(Instant::now()).as_millis().clamp(1, u128::from(u32::MAX)) as u32;
    // SAFETY: `copy` and `data` outlive the call; Everything copies the data before it returns.
    let sent = unsafe {
        SendMessageTimeoutW(
            everything,
            WM_COPYDATA,
            WPARAM(window.0.0 as usize),
            LPARAM(&raw const copy as isize),
            SMTO_ABORTIFHUNG,
            wait,
            Some(&mut accepted),
        )
    };
    if sent.0 == 0 || accepted == 0 {
        AWAITED.set(0);
        return Err(crate::Error::new(E_FAIL, "Everything did not take the query"));
    }
    let reply = pump_until_reply(deadline);
    AWAITED.set(0);
    let reply = reply?;
    let mut found = parse_list(&reply).ok_or_else(|| crate::Error::new(E_FAIL, "Everything's answer is malformed"))?;
    found.truncate(max);
    Ok(found)
}

/// Runs this thread's messages until the awaited reply arrives or the deadline passes.
fn pump_until_reply(deadline: Instant) -> crate::Result<Vec<u8>> {
    let mut msg = MSG::default();
    loop {
        if let Some(reply) = REPLY.take() {
            return Ok(reply);
        }
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_QUIT {
                // Leaves the quit for the thread's own loop.
                unsafe { PostQuitMessage(msg.wParam.0 as i32) };
                return Err(crate::Error::new(E_FAIL, "the thread is quitting"));
            }
            unsafe { DispatchMessageW(&msg) };
        }
        if let Some(reply) = REPLY.take() {
            return Ok(reply);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(crate::Error::new(E_FAIL, "Everything did not answer in time"));
        }
        let ms = left.as_millis().clamp(1, u128::from(u32::MAX - 1)) as u32;
        unsafe { MsgWaitForMultipleObjectsEx(None, ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
    }
}

/// A message-only window on the calling thread that receives Everything's answer; destroyed on drop.
struct ReplyWindow(HWND);

impl ReplyWindow {
    fn new() -> crate::Result<Self> {
        static ONCE: Once = Once::new();
        // SAFETY: takes no pointers; None asks for this executable's module.
        let instance = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
        ONCE.call_once(|| {
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(reply_proc),
                hInstance: instance.into(),
                lpszClassName: REPLY_CLASS,
                ..Default::default()
            };
            // SAFETY: `class` is fully initialised and its strings are static.
            unsafe { RegisterClassExW(&class) };
        });
        // SAFETY: the class is registered above and the strings are static; HWND_MESSAGE makes it message-only.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                REPLY_CLASS,
                w!("Mochi Everything reply"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(instance.into()),
                None,
            )
        }?;
        Ok(Self(hwnd))
    }
}

impl Drop for ReplyWindow {
    fn drop(&mut self) {
        // SAFETY: the window was created on this thread by `new`.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

unsafe extern "system" fn reply_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_COPYDATA && lparam.0 != 0 {
        // SAFETY: for WM_COPYDATA, lparam points at a COPYDATASTRUCT valid for the duration of the call.
        let copy = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
        let awaited = AWAITED.get();
        if awaited != 0 && copy.dwData == awaited {
            let bytes = if copy.lpData.is_null() || copy.cbData == 0 {
                Vec::new()
            } else {
                // SAFETY: the sender's `cbData` bytes at `lpData` are mapped into this process during the call.
                unsafe { std::slice::from_raw_parts(copy.lpData.cast::<u8>(), copy.cbData as usize) }.to_vec()
            };
            REPLY.set(Some(bytes));
            return LRESULT(1);
        }
        return LRESULT(0);
    }
    // SAFETY: passes the message on unchanged.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// What one `EVERYTHING_IPC_QUERY2_REQUEST_*` flag adds to each item's data, by bit.
#[derive(Clone, Copy)]
enum Field {
    /// A DWORD length in characters, the UTF-16 text, and its null.
    Text,
    /// A fixed number of bytes.
    Bytes(usize),
}

/// Fields from bit 0 up: name, path, full path, extension, size, created, modified, accessed, attributes, file
/// list name, run count, run date, recently changed date, highlighted name, path and full path.
const FIELDS: [Field; 16] = {
    use Field::{Bytes, Text};
    [
        Text,
        Text,
        Text,
        Text,
        Bytes(8),
        Bytes(8),
        Bytes(8),
        Bytes(8),
        Bytes(4),
        Text,
        Bytes(4),
        Bytes(8),
        Bytes(8),
        Text,
        Text,
        Text,
    ]
};

/// Reads an `EVERYTHING_IPC_LIST2` answer; None when anything in it points outside it or is not understood.
fn parse_list(data: &[u8]) -> Option<Vec<FoundFile>> {
    let word = |at: usize| -> Option<u32> {
        let bytes = data.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    };
    // A text field at `at`: the text and where the next field starts.
    let text = |at: usize| -> Option<(String, usize)> {
        let length = word(at)? as usize;
        let start = at.checked_add(4)?;
        let end = start.checked_add(length.checked_mul(2)?)?;
        // The null after the text belongs to the field.
        let next = end.checked_add(2)?;
        let bytes = &data.get(start..next)?[..end - start];
        let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|&pair| u16::from_le_bytes(pair)).collect();
        Some((String::from_utf16_lossy(&units), next))
    };
    let count = word(4)? as usize;
    let request = word(12)?;
    if request >> FIELDS.len() != 0 {
        return None;
    }
    let items_end = count.checked_mul(8)?.checked_add(20)?;
    if items_end > data.len() {
        return None;
    }
    let mut found = Vec::with_capacity(count);
    for item in 0..count {
        let flags = word(20 + item * 8)?;
        let mut at = word(24 + item * 8)? as usize;
        let (mut name, mut path, mut full) = (None, None, None);
        for (bit, field) in FIELDS.iter().enumerate() {
            if request & (1 << bit) == 0 {
                continue;
            }
            match field {
                Field::Text => {
                    let (value, next) = text(at)?;
                    match bit {
                        0 => name = Some(value),
                        1 => path = Some(value),
                        2 => full = Some(value),
                        _ => {}
                    }
                    at = next;
                }
                Field::Bytes(size) => {
                    let next = at.checked_add(*size)?;
                    data.get(at..next)?;
                    at = next;
                }
            }
        }
        let path = match (full, path, name) {
            (Some(full), _, _) => full,
            (None, Some(path), Some(name)) if !path.is_empty() => format!("{}\\{name}", path.trim_end_matches('\\')),
            (None, _, Some(name)) => name,
            (None, _, None) => return None,
        };
        found.push(FoundFile { path, folder: flags & ITEM_FOLDER != 0 });
    }
    Some(found)
}

/// `DBGUID_DEFAULT`: the provider's own SQL dialect.
const DBGUID_DEFAULT: GUID = GUID::from_u128(0xc8b521fb_5cf3_11ce_ade5_00aa0044773d);
const INDEX_CONNECTION: PCWSTR = w!("Provider=Search.CollatorDSO;Extended Properties=\"Application=Windows\";");
/// Longest path read, in UTF-16 units; longer ones are left out.
const PATH_UNITS: usize = 2048;
const TYPE_UNITS: usize = 64;
/// Rows fetched from the index at a time.
const BATCH: usize = 64;

/// Up to `max` indexed files and folders whose names contain every word of `query` (no wildcards), best first,
/// from the Windows Search index (files only, no mail). Fails when Windows Search is off or refuses.
pub fn search_index(query: &str, max: usize) -> crate::Result<Vec<FoundFile>> {
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() || max == 0 {
        return Ok(Vec::new());
    }
    let sql = HSTRING::from(index_sql(&words, max));
    let _com = Com::init();
    let init: IDataInitialize = unsafe { CoCreateInstance(&MSDAINITIALIZE, None, CLSCTX_INPROC_SERVER) }?;
    let mut source: Option<IUnknown> = None;
    unsafe { init.GetDataSource(None, CLSCTX_INPROC_SERVER.0, INDEX_CONNECTION, &IDBInitialize::IID, &mut source) }?;
    let source: IDBInitialize = source.ok_or_else(|| crate::Error::from(E_FAIL))?.cast()?;
    unsafe { source.Initialize() }?;
    let session = unsafe { source.cast::<IDBCreateSession>()?.CreateSession(None, &IDBCreateCommand::IID) }?;
    let command = unsafe { session.cast::<IDBCreateCommand>()?.CreateCommand(None, &ICommandText::IID) }?;
    let command: ICommandText = command.cast()?;
    unsafe { command.SetCommandText(&DBGUID_DEFAULT, &sql) }?;
    let mut rows: Option<IUnknown> = None;
    unsafe { command.Execute(None, &IRowset::IID, None, None, Some(&raw mut rows)) }?;
    let rows: IRowset = rows.ok_or_else(|| crate::Error::from(E_FAIL))?.cast()?;
    let found = read_rows(&rows, max);
    let _ = unsafe { source.Uninitialize() };
    found
}

/// The index's query: every word in the file name, files on disk only, best ranked first.
fn index_sql(words: &[&str], max: usize) -> String {
    let mut sql =
        format!("SELECT TOP {max} System.ItemPathDisplay, System.ItemType FROM SystemIndex WHERE SCOPE='file:'");
    for word in words {
        sql.push_str(&format!(" AND System.FileName LIKE '%{}%'", like_escaped(word)));
    }
    sql.push_str(" ORDER BY System.Search.Rank DESC");
    sql
}

/// A word for inside a quoted LIKE pattern: quotes doubled, and the pattern characters `%`, `_` and `[` taken
/// literally.
fn like_escaped(word: &str) -> String {
    let mut escaped = String::with_capacity(word.len());
    for c in word.chars() {
        match c {
            '\'' => escaped.push_str("''"),
            '%' | '_' | '[' => {
                escaped.push('[');
                escaped.push(c);
                escaped.push(']');
            }
            _ => escaped.push(c),
        }
    }
    escaped
}

/// One bound column: what the provider writes for a DBTYPE_WSTR value.
#[repr(C)]
struct Column<const UNITS: usize> {
    status: u32,
    /// Bytes, without the null.
    length: usize,
    value: [u16; UNITS],
}

impl<const UNITS: usize> Column<UNITS> {
    /// The text when the provider wrote all of it.
    fn text(&self) -> Option<String> {
        if self.status != DBSTATUS_S_OK.0 as u32 {
            return None;
        }
        let units = (self.length / 2).min(UNITS);
        let end = self.value[..units].iter().position(|&unit| unit == 0).unwrap_or(units);
        Some(String::from_utf16_lossy(&self.value[..end]))
    }

    fn binding(ordinal: usize, offset: usize) -> DBBINDING {
        DBBINDING {
            iOrdinal: ordinal,
            obValue: offset + std::mem::offset_of!(Self, value),
            obLength: offset + std::mem::offset_of!(Self, length),
            obStatus: offset + std::mem::offset_of!(Self, status),
            dwPart: (DBPART_VALUE.0 | DBPART_LENGTH.0 | DBPART_STATUS.0) as u32,
            dwMemOwner: DBMEMOWNER_CLIENTOWNED.0 as u32,
            eParamIO: DBPARAMIO_NOTPARAM.0 as u32,
            cbMaxLen: UNITS * 2,
            wType: DBTYPE_WSTR.0 as u16,
            ..Default::default()
        }
    }
}

/// One row as the accessor writes it.
#[repr(C)]
struct Row {
    path: Column<PATH_UNITS>,
    kind: Column<TYPE_UNITS>,
}

/// Reads up to `max` rows of path and item type.
fn read_rows(rows: &IRowset, max: usize) -> crate::Result<Vec<FoundFile>> {
    let accessors: IAccessor = rows.cast()?;
    let bindings = [
        Column::<PATH_UNITS>::binding(1, std::mem::offset_of!(Row, path)),
        Column::<TYPE_UNITS>::binding(2, std::mem::offset_of!(Row, kind)),
    ];
    let mut accessor = HACCESSOR::default();
    unsafe {
        accessors.CreateAccessor(
            DBACCESSOR_ROWDATA.0 as u32,
            bindings.len(),
            bindings.as_ptr(),
            size_of::<Row>(),
            &mut accessor,
            None,
        )
    }?;
    let mut found = Vec::new();
    // Boxed: a row is several kilobytes.
    let mut row: Box<Row> = Box::new(Row {
        path: Column { status: 0, length: 0, value: [0; PATH_UNITS] },
        kind: Column { status: 0, length: 0, value: [0; TYPE_UNITS] },
    });
    let read = loop {
        let mut handles = [0usize; BATCH];
        let mut obtained = 0usize;
        let mut pointer = handles.as_mut_ptr();
        // Called through the table: the binding's slice parameter cannot pass a buffer of row handles.
        // SAFETY: `pointer` points at room for BATCH row handles, as many as asked for.
        let result = unsafe {
            (Interface::vtable(rows).GetNextRows)(
                Interface::as_raw(rows),
                0,
                0,
                BATCH as isize,
                &mut obtained,
                &mut pointer,
            )
        };
        if let Err(error) = result.ok() {
            break Err(error);
        }
        let obtained = obtained.min(BATCH);
        for &handle in &handles[..obtained] {
            if unsafe { rows.GetData(handle, accessor, (&raw mut *row).cast()) }.is_err() {
                continue;
            }
            if found.len() < max
                && let Some(path) = row.path.text().filter(|path| !path.is_empty())
            {
                let folder = row.kind.text().is_some_and(|kind| kind.eq_ignore_ascii_case("Directory"));
                found.push(FoundFile { path, folder });
            }
        }
        if obtained > 0 {
            let _ = unsafe {
                rows.ReleaseRows(
                    obtained,
                    handles.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
        }
        if result == DB_S_ENDOFROWSET || obtained == 0 || found.len() >= max {
            break Ok(());
        }
    };
    let _ = unsafe { accessors.ReleaseAccessor(accessor, None) };
    read.map(|()| found)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An EVERYTHING_IPC_LIST2 with `items` of (flags, name, path), name and path requested.
    fn list(items: &[(u32, &str, &str)]) -> Vec<u8> {
        let words = |values: &[u32]| values.iter().flat_map(|value| value.to_le_bytes()).collect::<Vec<u8>>();
        let mut data = words(&[items.len() as u32 + 10, items.len() as u32, 0, REQUEST_NAME_AND_PATH, SORT_BY_NAME]);
        let mut texts = Vec::new();
        let mut offsets = Vec::new();
        let start = 20 + items.len() * 8;
        for (_, name, path) in items {
            offsets.push((start + texts.len()) as u32);
            for text in [name, path] {
                let units: Vec<u16> = text.encode_utf16().collect();
                texts.extend((units.len() as u32).to_le_bytes());
                texts.extend(units.iter().chain(&[0]).flat_map(|unit| unit.to_le_bytes()));
            }
        }
        for ((flags, _, _), offset) in items.iter().zip(offsets) {
            data.extend(words(&[*flags, offset]));
        }
        data.extend(texts);
        data
    }

    #[test]
    fn reads_everythings_answer() {
        let data =
            list(&[(0, "notes.txt", r"C:\Users\Me"), (1, "Projects", r"D:\"), (2, "C:", ""), (0, "ünï ✓.md", r"E:\x")]);
        let found = parse_list(&data).unwrap();
        let expected =
            [(r"C:\Users\Me\notes.txt", false), (r"D:\Projects", true), ("C:", true), (r"E:\x\ünï ✓.md", false)];
        assert_eq!(found.len(), expected.len());
        for (file, (path, folder)) in found.iter().zip(expected) {
            assert_eq!((file.path.as_str(), file.folder), (path, folder));
        }
        assert_eq!(parse_list(&list(&[])).unwrap(), []);
    }

    #[test]
    fn refuses_answers_pointing_outside() {
        let data = list(&[(0, "notes.txt", r"C:\Users\Me")]);
        // Cut anywhere, the answer is refused rather than read past its end.
        for len in 0..data.len() {
            assert!(parse_list(&data[..len]).is_none(), "cut at {len}");
        }
        let mut huge_count = data.clone();
        huge_count[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse_list(&huge_count).is_none());
        let mut far_offset = data.clone();
        far_offset[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse_list(&far_offset).is_none());
        let mut long_text = data.clone();
        let at = u32::from_le_bytes(data[24..28].try_into().unwrap()) as usize;
        long_text[at..at + 4].copy_from_slice(&0x7FFF_FFFFu32.to_le_bytes());
        assert!(parse_list(&long_text).is_none());
        let mut unknown_field = data;
        unknown_field[12..16].copy_from_slice(&0x1_0003u32.to_le_bytes());
        assert!(parse_list(&unknown_field).is_none());
    }

    #[test]
    fn skips_fields_it_did_not_ask_for() {
        // Name, size (8 bytes) and attributes (4 bytes).
        let mut data: Vec<u8> = [1u32, 1, 0, 0x1 | 0x10 | 0x100, 1].iter().flat_map(|w| w.to_le_bytes()).collect();
        data.extend(0u32.to_le_bytes());
        data.extend(28u32.to_le_bytes());
        data.extend(2u32.to_le_bytes());
        data.extend([b'a', 0, b'b', 0, 0, 0]);
        data.extend([0; 12]);
        assert_eq!(parse_list(&data).unwrap(), [FoundFile { path: "ab".into(), folder: false }]);
        assert!(parse_list(&data[..data.len() - 1]).is_none());
    }

    /// A stand-in for Everything on a thread of its own: it answers each query a moment later with the query's text
    /// as one file's name and `C:\Found` as its folder, says nothing to `silent`, and refuses `refused`.
    struct FakeEverything {
        hwnd: isize,
        thread: u32,
        join: Option<std::thread::JoinHandle<()>>,
    }

    thread_local! {
        /// The reply window, reply id and search text of a query not answered yet.
        static PENDING: RefCell<Option<(isize, u32, String)>> = const { RefCell::new(None) };
    }

    const ANSWER: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;

    impl FakeEverything {
        fn start() -> Self {
            use windows::Win32::System::Threading::GetCurrentThreadId;
            use windows::Win32::UI::WindowsAndMessaging::GetMessageW;
            let (tx, rx) = std::sync::mpsc::channel();
            let join = std::thread::spawn(move || {
                let class = WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(fake_proc),
                    lpszClassName: w!("MochiFakeEverything"),
                    ..Default::default()
                };
                unsafe { RegisterClassExW(&class) };
                let hwnd = unsafe {
                    CreateWindowExW(
                        WINDOW_EX_STYLE(0),
                        w!("MochiFakeEverything"),
                        w!(""),
                        WINDOW_STYLE(0),
                        0,
                        0,
                        0,
                        0,
                        Some(HWND_MESSAGE),
                        None,
                        None,
                        None,
                    )
                }
                .unwrap();
                tx.send((hwnd.0 as isize, unsafe { GetCurrentThreadId() })).unwrap();
                let mut msg = MSG::default();
                while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
                    unsafe { DispatchMessageW(&msg) };
                }
                let _ = unsafe { DestroyWindow(hwnd) };
            });
            let (hwnd, thread) = rx.recv().unwrap();
            Self { hwnd, thread, join: Some(join) }
        }

        fn ask(&self, query: &str, max: usize, timeout: Duration) -> crate::Result<Vec<FoundFile>> {
            ask_everything(HWND(self.hwnd as _), query, max, timeout)
        }
    }

    impl Drop for FakeEverything {
        fn drop(&mut self) {
            use windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW;
            let _ = unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
            self.join.take().unwrap().join().unwrap();
        }
    }

    unsafe extern "system" fn fake_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SendMessageW};
        if msg == WM_COPYDATA {
            // SAFETY: WM_COPYDATA's lparam points at a COPYDATASTRUCT and its data for the duration of the call.
            let copy = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
            let data = unsafe { std::slice::from_raw_parts(copy.lpData.cast::<u8>(), copy.cbData as usize) };
            let word = |at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
            assert_eq!(copy.dwData, QUERY2W);
            assert_eq!((word(8), word(12), word(20), word(24)), (0, 0, REQUEST_NAME_AND_PATH, SORT_BY_NAME));
            let units: Vec<u16> = data[28..].as_chunks::<2>().0.iter().map(|&pair| u16::from_le_bytes(pair)).collect();
            assert_eq!(units.last(), Some(&0));
            let query = String::from_utf16_lossy(&units[..units.len() - 1]);
            if query == "refused" {
                return LRESULT(0);
            }
            if query != "silent" {
                PENDING.set(Some((word(0) as isize, word(4), query)));
                let _ = unsafe { PostMessageW(Some(hwnd), ANSWER, WPARAM(0), LPARAM(0)) };
            }
            return LRESULT(1);
        }
        if msg == ANSWER
            && let Some((reply, id, query)) = PENDING.take()
        {
            // A stale answer first, which must be ignored.
            let mut stale = list(&[(0, "stale", r"C:\Old")]);
            let copy = COPYDATASTRUCT {
                dwData: id as usize + 1,
                cbData: stale.len() as u32,
                lpData: stale.as_mut_ptr().cast(),
            };
            unsafe {
                SendMessageW(
                    HWND(reply as _),
                    WM_COPYDATA,
                    Some(WPARAM(hwnd.0 as usize)),
                    Some(LPARAM(&raw const copy as isize)),
                )
            };
            let mut answer = list(&[(0, &query, r"C:\Found"), (1, "Folder", r"C:\Found")]);
            let copy =
                COPYDATASTRUCT { dwData: id as usize, cbData: answer.len() as u32, lpData: answer.as_mut_ptr().cast() };
            unsafe {
                SendMessageW(
                    HWND(reply as _),
                    WM_COPYDATA,
                    Some(WPARAM(hwnd.0 as usize)),
                    Some(LPARAM(&raw const copy as isize)),
                )
            };
            return LRESULT(0);
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    #[test]
    fn asks_everything_through_window_messages() {
        let everything = FakeEverything::start();
        let found = everything.ask("ünï ✓.txt", 10, Duration::from_secs(5)).unwrap();
        let expected = [
            FoundFile { path: r"C:\Found\ünï ✓.txt".into(), folder: false },
            FoundFile { path: r"C:\Found\Folder".into(), folder: true },
        ];
        assert_eq!(found, expected);
        assert_eq!(everything.ask("again", 1, Duration::from_secs(5)).unwrap().len(), 1, "at most `max`");
        assert!(everything.ask("refused", 10, Duration::from_secs(5)).is_err());
        let start = Instant::now();
        assert!(everything.ask("silent", 10, Duration::from_millis(200)).is_err());
        assert!(start.elapsed() < Duration::from_secs(2));
        assert_eq!(everything.ask("anything", 0, Duration::from_secs(5)).unwrap(), []);
    }

    #[test]
    fn escapes_index_queries() {
        assert_eq!(like_escaped("it's"), "it''s");
        assert_eq!(like_escaped("100%_[x]"), "100[%][_][[]x]");
        assert_eq!(like_escaped("ünï ✓"), "ünï ✓");
        assert_eq!(
            index_sql(&["report", "o'neil"], 20),
            "SELECT TOP 20 System.ItemPathDisplay, System.ItemType FROM SystemIndex WHERE SCOPE='file:' \
             AND System.FileName LIKE '%report%' AND System.FileName LIKE '%o''neil%' ORDER BY System.Search.Rank DESC"
        );
    }

    #[test]
    fn searches_what_is_available() {
        // Tolerant: this PC may run neither Everything nor Windows Search.
        if everything_running() {
            let found = search_everything("windows", 5, Duration::from_secs(5)).unwrap();
            assert!(found.len() <= 5);
        } else {
            assert!(search_everything("windows", 5, Duration::from_secs(1)).is_err());
        }
        if let Ok(found) = search_index("notepad", 5) {
            assert!(found.len() <= 5);
            assert!(found.iter().all(|file| std::path::Path::new(&file.path).is_absolute()), "{found:?}");
        }
    }
}
