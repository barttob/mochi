//! Jump lists: an app's own tasks and categories, and the files it opened recently, as Windows keeps them for the
//! taskbar.
//!
//! # Where they come from
//!
//! Windows keeps two files per AppID in `%APPDATA%\Microsoft\Windows\Recent` (`FOLDERID_Recent`):
//! `CustomDestinations\<id>.customDestinations-ms`, written whole by the app through `ICustomDestinationList`
//! (its categories and tasks), and `AutomaticDestinations\<id>.automaticDestinations-ms`, kept by the shell from
//! `SHAddToRecentDocs` (recent and frequent items, and what the user pinned). Reading the parts back:
//!
//! - Recent and Frequent: the documented `IApplicationDocumentLists` with the app's AppID, which orders them the way
//!   Windows' own jump list does.
//! - Tasks and custom categories: no documented reader exists (`ICustomDestinationList` only writes), so the custom
//!   file is parsed here (`parse_custom`).
//! - Pinned: no documented reader either; the automatic file's `DestList` stream marks pins (`pinned_streams`).
//!
//! Everything undocumented fails soft: a malformed or unknown part leaves its group out, never the whole list.
//!
//! # AppIDs and file names
//!
//! The AppID is the app's explicit AppUserModelID when it has one. Otherwise Windows derives it from the program's
//! path, with a machine-wide known folder written as its GUID (`{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\notepad.exe`,
//! the form `Get-StartApps` lists) or, under per-user folders, the plain path (`C:\Users\me\AppData\Roaming\Spotify\
//! Spotify.exe` on Windows 11). The file name is the AppID upper-cased, as UTF-16LE without a terminator, through a
//! CRC-64 with the reflected polynomial `0x92C64265D32139A4`, an all-ones start and no final XOR, written in
//! lower-case hex without leading zeros (Hexacorn's `appid_calc.pl`; matched the `Get-StartApps` ids of a Windows 11
//! PC). `identities` lists the possible AppIDs and the first one whose files exist wins.
//!
//! # `customDestinations-ms`
//!
//! Little-endian. Header: version `u32` (2), category count `u32`, reserved `u32`. Each category starts with a
//! type `u32`: 0 = named (`u16` character count, UTF-16 name, then entries), 1 = known category (`i32`
//! `KNOWNDESTCATEGORY`: 1 Frequent, 2 Recent; no entries), 2 = Tasks (entries). Entries: a count `u32`, then per
//! entry a CLSID (16 bytes, `CLSID_ShellLink` for every entry seen) and the object's `IPersistStream` data, which for a
//! shell link is the `.lnk` format (MS-SHLLINK); `link_size` walks its framing to find where the next entry starts.
//! Each category ends with the footer `0xBABFFBAB`. A file without known categories shows no Recent or Frequent; no
//! file at all means the default Recent.
//!
//! # `automaticDestinations-ms`
//!
//! An OLE compound file (read with the documented structured storage over an in-memory copy, so the shell's own writes
//! are never blocked). Streams named by an entry number in hex hold one `.lnk` each; `DestList` indexes them. DestList
//! header (32 bytes): version `u32` (3 and 4 on Windows 10, 6 on Windows 11; 1 on Windows 7, not read), entry count
//! `u32`, pinned count `u32`, then counters. Each entry (versions 3+): 130 fixed bytes (droid GUIDs and NetBIOS name
//! in the first 88; at 88 the entry number `u32`, 96 a frequency score `f32`, 100 last access `FILETIME`, 108 pin
//! position `i32` (-1 when not pinned), 116 access count `u32`, 128 path length `u16` in characters), the UTF-16 path,
//! and 4 reserved bytes.
//!
//! # Time
//!
//! Icons and names go through shell extensions, which can hang (a dead network share, a broken handler). [`read`]
//! does the work on its own thread and gives up after `TIME_LIMIT` (4 s); icons stop after `ICON_TIME` (1.5 s).

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use mochi_core::events::IconRef;
use windows::Win32::Foundation::{E_FAIL, PROPERTYKEY};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::System::Com::StructuredStorage::{
    CreateILockBytesOnHGlobal, IStorage, PropVariantClear, PropVariantToBSTR, PropVariantToBoolean,
    StgOpenStorageOnILockBytes,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IDataObject, IPersistStream, IStream, STATFLAG_NONAME,
    STATSTG, STGM_READ, STGM_SHARE_EXCLUSIVE, STREAM_SEEK_SET,
};
use windows::Win32::System::SystemServices::{SFGAO_FILESYSTEM, SFGAO_FOLDER, SFGAO_STREAM};
use windows::Win32::UI::Shell::Common::{IObjectArray, ITEMIDLIST};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    ADLT_FREQUENT, ADLT_RECENT, APPDOCLISTTYPE, ASSOC_FILTER_NONE, ApplicationDocumentLists, BHID_DataObject,
    CMF_DEFAULTONLY, CMINVOKECOMMANDINFO, FOLDERID_LocalAppData, FOLDERID_Profile, FOLDERID_ProgramFilesCommonX64,
    FOLDERID_ProgramFilesCommonX86, FOLDERID_ProgramFilesX64, FOLDERID_ProgramFilesX86, FOLDERID_Recent,
    FOLDERID_RoamingAppData, FOLDERID_System, FOLDERID_SystemX86, FOLDERID_UserProgramFiles, FOLDERID_Windows,
    IApplicationDocumentLists, IContextMenu, ILGetSize, IShellItem, IShellLinkW, KF_FLAG_DEFAULT, SEE_MASK_FLAG_NO_UI,
    SEE_MASK_INVOKEIDLIST, SEE_MASK_NOASYNC, SHAssocEnumHandlers, SHCreateItemFromIDList, SHCreateMemStream,
    SHELLEXECUTEINFOW, SHFILEINFOW, SHGFI_ICON, SHGFI_PIDL, SHGFI_SMALLICON, SHGetFileInfoW, SHGetIDListFromObject,
    SHGetKnownFolderPath, SHGetNameFromIDList, SHLoadIndirectString, SIGDN, SIGDN_DESKTOPABSOLUTEPARSING,
    SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY, ShellExecuteExW, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, GET_MENU_DEFAULT_ITEM_FLAGS, GetMenuDefaultItem, GetSystemMetrics, SM_CXSMICON,
    SW_SHOWNORMAL,
};
use windows::core::{GUID, HSTRING, IUnknown, Interface, PCSTR, PCWSTR, PWSTR};

use crate::com::Com;
use crate::icons;

/// How long [`read`] waits for the list before it gives up and returns none.
const TIME_LIMIT: Duration = Duration::from_secs(4);
/// How long icons are fetched; entries after that come without one.
const ICON_TIME: Duration = Duration::from_millis(1500);
/// Most Recent or Frequent items shown.
const MOST_RECENT: usize = 10;
/// Most entries in any other group.
const MOST_ENTRIES: usize = 20;
/// Larger files or streams are not jump lists anyone made by hand; they are skipped.
const MOST_BYTES: u64 = 8 << 20;
/// Ends every category of a custom destinations file.
const FOOTER: u32 = 0xBABF_FBAB;
/// `CLSID_ShellLink` as stored before each custom destination.
const SHELL_LINK_CLSID: [u8; 16] = [0x01, 0x14, 0x02, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
/// `KNOWNDESTCATEGORY`.
const FREQUENT: i32 = 1;
const RECENT: i32 = 2;
/// `PKEY_Title`, a link's name in a jump list.
const PKEY_TITLE: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xf29f85e0_4ff9_1068_ab91_08002b27b3d9), pid: 2 };
/// `PKEY_AppUserModel_IsDestListSeparator`, a line between tasks.
const PKEY_SEPARATOR: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 6 };
/// `CMIC_MASK_NOASYNC` and `CMIC_MASK_FLAG_NO_UI`, which share the `SEE_MASK_*` values.
const INVOKE_FLAGS: u32 = SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;

/// One entry of a jump list. Dropping it destroys its icon.
#[derive(Debug)]
pub struct JumpEntry {
    pub title: String,
    /// A copy Mochi owns (`IconRef::fresh`).
    pub icon: Option<IconRef>,
    launch: Launch,
}

/// What opening an entry does.
enum Launch {
    /// A shell link in the `.lnk` format: runs its target with its arguments and working folder.
    Link(Vec<u8>),
    /// An absolute item ID list, opened with `app` (the program's path).
    Item { idlist: Vec<u8>, app: String },
}

impl std::fmt::Debug for Launch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Link(bytes) => write!(f, "Link({} bytes)", bytes.len()),
            Self::Item { idlist, app } => write!(f, "Item({} bytes, {app})", idlist.len()),
        }
    }
}

impl JumpEntry {
    /// Opens the entry as Windows' jump list would: runs the app's task, or opens the file with the app.
    pub fn open(&self) -> crate::Result<()> {
        let _com = Com::init_single_threaded();
        crate::toplevel::hand_on_front();
        match &self.launch {
            Launch::Link(bytes) => run_link(bytes),
            Launch::Item { idlist, app } => open_item(idlist, app),
        }
    }
}

impl Drop for JumpEntry {
    fn drop(&mut self) {
        if let Some(icon) = self.icon.take() {
            crate::icons::destroy(icon);
        }
    }
}

/// A heading and its entries, e.g. `Tasks` or `Recent`.
#[derive(Debug)]
pub struct JumpGroup {
    pub name: String,
    pub entries: Vec<JumpEntry>,
}

/// The jump list Windows keeps for an app: its own categories and tasks, then its pinned and recent items. `aumid`
/// is the app's AppUserModelID when it has one, `exe` its executable's full path. Empty when the app has none.
/// Blocks on COM and file reads: call it off the interface thread.
pub fn read(aumid: Option<&str>, exe: &str) -> Vec<JumpGroup> {
    let Some(lists) = find_lists(aumid, exe) else {
        return Vec::new();
    };
    let exe = exe.to_owned();
    let (send, receive) = mpsc::channel();
    // A hung shell extension keeps the thread; its late result is dropped with the channel, icons and all.
    let spawned = std::thread::Builder::new().name("mochi-jumplist".into()).spawn(move || {
        let _ = send.send(read_lists(&lists, &exe));
    });
    if spawned.is_err() {
        return Vec::new();
    }
    receive.recv_timeout(TIME_LIMIT).unwrap_or_default()
}

/// An app's AppID and the files Windows keeps under it.
struct Lists {
    app_id: String,
    automatic: Option<PathBuf>,
    custom: Option<PathBuf>,
}

/// The first AppID the app may have whose files exist.
fn find_lists(aumid: Option<&str>, exe: &str) -> Option<Lists> {
    let recent = known_folder(&FOLDERID_Recent)?;
    let explicit = aumid.is_some_and(|aumid| !aumid.trim().is_empty());
    let (machine, user) = if explicit {
        (Vec::new(), Vec::new())
    } else {
        (
            folders(&[
                FOLDERID_ProgramFilesCommonX64,
                FOLDERID_ProgramFilesCommonX86,
                FOLDERID_ProgramFilesX64,
                FOLDERID_ProgramFilesX86,
                FOLDERID_System,
                FOLDERID_SystemX86,
                FOLDERID_Windows,
            ]),
            folders(&[FOLDERID_UserProgramFiles, FOLDERID_LocalAppData, FOLDERID_RoamingAppData, FOLDERID_Profile]),
        )
    };
    identities(aumid, exe, &machine, &user).into_iter().find_map(|app_id| {
        let stem = format!("{:x}", self::app_id(&app_id));
        let existing = |folder: &str, extension: &str| {
            let path = recent.join(folder).join(format!("{stem}.{extension}"));
            path.is_file().then_some(path)
        };
        let automatic = existing("AutomaticDestinations", "automaticDestinations-ms");
        let custom = existing("CustomDestinations", "customDestinations-ms");
        (automatic.is_some() || custom.is_some()).then_some(Lists { app_id, automatic, custom })
    })
}

/// Reads every group; runs on its own thread.
fn read_lists(lists: &Lists, exe: &str) -> Vec<JumpGroup> {
    let _com = Com::init_single_threaded();
    let mut builder = Builder::new(exe);
    let mut groups = Vec::new();

    let custom = lists.custom.as_deref().and_then(read_file);
    let categories = custom.as_deref().map(parse_custom).unwrap_or_default();
    let mut tasks = None;
    for category in &categories {
        let Some(data) = custom.as_deref() else { break };
        let name = match &category.heading {
            Heading::Named(name) => indirect(name.clone()),
            Heading::Tasks => "Tasks".to_owned(),
            Heading::Known(_) => continue,
        };
        let entries = category
            .links
            .iter()
            .filter_map(|range| builder.link(&data[range.clone()], false))
            .take(MOST_ENTRIES)
            .collect();
        let group = JumpGroup { name, entries };
        if category.heading == Heading::Tasks {
            tasks = Some(group);
        } else {
            groups.push(group);
        }
    }
    groups.extend(tasks);

    if let Some(automatic) = lists.automatic.as_deref() {
        let pinned = read_file(automatic).map(|file| builder.pinned(&file)).unwrap_or_default();
        // Room for the pinned items and unnamed ones the lists leave out.
        let wanted = (2 * MOST_RECENT + pinned.len()) as u32;
        groups.push(JumpGroup { name: "Pinned".to_owned(), entries: pinned });
        // Without a custom list Windows shows Recent; with one, only the known categories the app asked for.
        let known: Vec<i32> = match &custom {
            None => vec![RECENT],
            Some(_) => categories
                .iter()
                .filter_map(|category| match category.heading {
                    Heading::Known(id) => Some(id),
                    _ => None,
                })
                .collect(),
        };
        let mut shown = HashSet::new();
        for id in known {
            let (kind, name) = match id {
                FREQUENT => (ADLT_FREQUENT, "Frequent"),
                RECENT => (ADLT_RECENT, "Recent"),
                _ => continue,
            };
            if shown.insert(id) {
                let entries = builder.known(&lists.app_id, kind, wanted);
                groups.push(JumpGroup { name: name.to_owned(), entries });
            }
        }
    }
    groups.retain(|group| !group.entries.is_empty());
    groups
}

// ---------------------------------------------------------------------------------------------------------------------
// AppIDs (pure)

/// Upper case as the shell compares AppIDs: one character at a time, keeping characters whose upper case is longer.
fn upper(text: &str) -> String {
    text.chars()
        .map(|c| {
            let mut upper = c.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(single), None) => single,
                _ => c,
            }
        })
        .collect()
}

/// The 64-bit hash that names an AppID's files (see the module notes).
fn app_id(identity: &str) -> u64 {
    const POLY: u64 = 0x92C6_4265_D321_39A4;
    let mut crc = u64::MAX;
    for unit in upper(identity).encode_utf16() {
        for byte in unit.to_le_bytes() {
            crc ^= u64::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ POLY } else { crc >> 1 };
            }
        }
    }
    crc
}

/// `path` (upper case) with its longest leading folder of `folders` (`{GUID}` and upper-case path) written as the
/// GUID.
fn known_folder_form(path: &str, folders: &[(String, String)]) -> Option<String> {
    folders
        .iter()
        .filter_map(|(guid, folder)| {
            let rest = path.strip_prefix(folder.as_str())?;
            (rest.is_empty() || rest.starts_with('\\')).then_some((folder.len(), guid, rest))
        })
        .max_by_key(|&(length, ..)| length)
        .map(|(_, guid, rest)| format!("{guid}{rest}"))
}

/// The AppIDs an app may have, most likely first, in upper case: its explicit AUMID alone, or its program's path
/// with a machine-wide known folder, as written, then with a per-user known folder.
fn identities(aumid: Option<&str>, exe: &str, machine: &[(String, String)], user: &[(String, String)]) -> Vec<String> {
    if let Some(aumid) = aumid.map(str::trim).filter(|aumid| !aumid.is_empty()) {
        return vec![upper(aumid)];
    }
    let exe = upper(exe.trim());
    if exe.is_empty() {
        return Vec::new();
    }
    let mut list: Vec<String> = known_folder_form(&exe, machine).into_iter().collect();
    for form in [Some(exe.clone()), known_folder_form(&exe, user)].into_iter().flatten() {
        if !list.contains(&form) {
            list.push(form);
        }
    }
    list
}

/// `{GUID}` in the shell's spelling.
fn guid_text(guid: &GUID) -> String {
    format!("{{{guid:?}}}")
}

/// Each known folder's GUID and upper-case path, without a trailing backslash.
fn folders(ids: &[GUID]) -> Vec<(String, String)> {
    ids.iter()
        .filter_map(|id| {
            let path = known_folder(id)?;
            let path = upper(path.to_str()?.trim_end_matches('\\'));
            (!path.is_empty()).then(|| (guid_text(id), path))
        })
        .collect()
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
    let path = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok()?;
    Some(PathBuf::from(take_text(path)))
}

// ---------------------------------------------------------------------------------------------------------------------
// File formats (pure)

/// Little-endian reads from a byte slice that fail at its end.
struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let bytes = self.data.get(self.at..self.at.checked_add(count)?)?;
        self.at += count;
        Some(bytes)
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn i32(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
}

/// The heading of a custom destinations category.
#[derive(Debug, PartialEq)]
enum Heading {
    Named(String),
    /// A `KNOWNDESTCATEGORY`: Windows fills it from the automatic list.
    Known(i32),
    Tasks,
}

/// A category of a custom destinations file and where its links' data lies.
#[derive(Debug, PartialEq)]
struct Category {
    heading: Heading,
    links: Vec<Range<usize>>,
}

/// The categories of a custom destinations file, in its order; stops at the first one it cannot read.
fn parse_custom(data: &[u8]) -> Vec<Category> {
    let mut reader = Reader::new(data);
    let mut categories = Vec::new();
    let (Some(2), Some(count), Some(_)) = (reader.u32(), reader.u32(), reader.u32()) else {
        return categories;
    };
    for _ in 0..count {
        match read_category(&mut reader) {
            Some(category) => categories.push(category),
            None => break,
        }
    }
    categories
}

fn read_category(reader: &mut Reader) -> Option<Category> {
    let heading = match reader.u32()? {
        0 => {
            let length = usize::from(reader.u16()?);
            let units: Vec<u16> =
                reader.take(length * 2)?.as_chunks::<2>().0.iter().map(|&pair| u16::from_le_bytes(pair)).collect();
            Heading::Named(String::from_utf16_lossy(&units))
        }
        1 => {
            let id = reader.i32()?;
            return (reader.u32()? == FOOTER).then_some(Category { heading: Heading::Known(id), links: Vec::new() });
        }
        2 => Heading::Tasks,
        _ => return None,
    };
    let count = reader.u32()?;
    let mut links = Vec::new();
    for _ in 0..count {
        if reader.take(16)? != SHELL_LINK_CLSID {
            return None;
        }
        let start = reader.at;
        reader.take(link_size(&reader.data[start..])?)?;
        links.push(start..reader.at);
    }
    (reader.u32()? == FOOTER).then_some(Category { heading, links })
}

/// The length of the `.lnk` data (MS-SHLLINK) at the start of `data`: header, ID list, link info, strings, extra
/// blocks up to the terminal block.
fn link_size(data: &[u8]) -> Option<usize> {
    const HAS_ID_LIST: u32 = 0x01;
    const HAS_LINK_INFO: u32 = 0x02;
    const STRINGS: [u32; 5] = [0x04, 0x08, 0x10, 0x20, 0x40];
    const IS_UNICODE: u32 = 0x80;
    let mut reader = Reader::new(data);
    if reader.u32()? != 0x4C {
        return None;
    }
    reader.take(16)?;
    let flags = reader.u32()?;
    reader.take(0x4C - 24)?;
    if flags & HAS_ID_LIST != 0 {
        let size = usize::from(reader.u16()?);
        reader.take(size)?;
    }
    if flags & HAS_LINK_INFO != 0 {
        let size = reader.u32()? as usize;
        reader.take(size.checked_sub(4)?)?;
    }
    let unit = if flags & IS_UNICODE != 0 { 2 } else { 1 };
    for string in STRINGS {
        if flags & string != 0 {
            let count = usize::from(reader.u16()?);
            reader.take(count * unit)?;
        }
    }
    loop {
        let size = reader.u32()? as usize;
        if size < 4 {
            return Some(reader.at);
        }
        reader.take(size - 4)?;
    }
}

/// The entry numbers (stream names in hex) of the pinned entries of a `DestList` stream, in pin order.
fn pinned_streams(dest_list: &[u8]) -> Vec<u32> {
    let mut reader = Reader::new(dest_list);
    let (Some(version), Some(count)) = (reader.u32(), reader.u32()) else {
        return Vec::new();
    };
    if version < 3 || reader.take(24).is_none() {
        return Vec::new();
    }
    let mut pinned = Vec::new();
    for _ in 0..count {
        let Some(fixed) = reader.take(130) else { break };
        let field = |at: usize| u32::from_le_bytes([fixed[at], fixed[at + 1], fixed[at + 2], fixed[at + 3]]);
        let path = usize::from(u16::from_le_bytes([fixed[128], fixed[129]]));
        if reader.take(path * 2 + 4).is_none() {
            break;
        }
        if let Ok(position) = u32::try_from(field(108) as i32) {
            pinned.push((position, field(88)));
        }
    }
    pinned.sort_unstable();
    pinned.into_iter().map(|(_, entry)| entry).take(MOST_ENTRIES).collect()
}

// ---------------------------------------------------------------------------------------------------------------------
// Shell objects

/// Turns links and shell items into entries: titles, icons while there is time, and what opening them does.
struct Builder {
    app: String,
    icons_until: Instant,
    icon_size: i32,
    /// Targets already shown as pinned, which Recent and Frequent leave out.
    pinned: HashSet<String>,
}

impl Builder {
    fn new(app: &str) -> Self {
        let icon_size = unsafe { GetSystemMetrics(SM_CXSMICON) };
        Self {
            app: app.to_owned(),
            icons_until: Instant::now() + ICON_TIME,
            icon_size: if icon_size > 0 { icon_size } else { 16 },
            pinned: HashSet::new(),
        }
    }

    fn icons_left(&self) -> bool {
        Instant::now() < self.icons_until
    }

    /// An entry for a link's `.lnk` data. A pinned link without arguments is a pinned file, opened with the app.
    fn link(&mut self, bytes: &[u8], pinned: bool) -> Option<JumpEntry> {
        let link = load_link(bytes).ok()?;
        let store = link.cast::<IPropertyStore>().ok();
        if store.as_ref().is_some_and(|store| property_flag(store, &PKEY_SEPARATOR)) {
            return None;
        }
        let target = IdList::of_link(&link);
        let arguments = buffer_text(|buffer| unsafe { link.GetArguments(buffer) });
        let title = store
            .as_ref()
            .and_then(|store| property_text(store, &PKEY_TITLE))
            .map(indirect)
            .filter(|title| !title.is_empty())
            .or_else(|| target.as_ref().and_then(|target| target.name(SIGDN_NORMALDISPLAY)))?;
        let key = target.as_ref().and_then(|target| target.name(SIGDN_DESKTOPABSOLUTEPARSING));
        let key = format!("{}\n{arguments}", key.unwrap_or_default()).to_lowercase();
        if !pinned && self.pinned.contains(&key) {
            return None;
        }
        let launch = match target {
            Some(target) if pinned && arguments.is_empty() => {
                Launch::Item { idlist: target.bytes().to_vec(), app: self.app.clone() }
            }
            _ => Launch::Link(bytes.to_vec()),
        };
        if pinned {
            self.pinned.insert(key);
        }
        let icon = if self.icons_left() { link_icon(&link, self.icon_size) } else { None };
        Some(JumpEntry { title, icon, launch })
    }

    /// An entry for a shell item, opened with the app.
    fn item(&self, item: &IShellItem) -> Option<JumpEntry> {
        let target = IdList(unsafe { SHGetIDListFromObject(item) }.ok()?);
        let key = format!("{}\n", target.name(SIGDN_DESKTOPABSOLUTEPARSING).unwrap_or_default()).to_lowercase();
        if self.pinned.contains(&key) {
            return None;
        }
        let title = target.name(SIGDN_NORMALDISPLAY).filter(|title| !title.is_empty())?;
        let icon = if self.icons_left() { item_icon(target.0) } else { None };
        Some(JumpEntry { title, icon, launch: Launch::Item { idlist: target.bytes().to_vec(), app: self.app.clone() } })
    }

    /// The pinned entries of an automatic destinations file's bytes.
    fn pinned(&mut self, file: &[u8]) -> Vec<JumpEntry> {
        let Some(storage) = open_compound(file) else {
            return Vec::new();
        };
        let Some(dest_list) = stream_bytes(&storage, "DestList") else {
            return Vec::new();
        };
        pinned_streams(&dest_list)
            .into_iter()
            .filter_map(|entry| stream_bytes(&storage, &format!("{entry:x}")))
            .filter_map(|bytes| self.link(&bytes, true))
            .collect()
    }

    /// Recent or Frequent items through the documented `IApplicationDocumentLists`, without pinned ones.
    fn known(&mut self, app_id: &str, kind: APPDOCLISTTYPE, wanted: u32) -> Vec<JumpEntry> {
        let objects = (|| -> crate::Result<Vec<IUnknown>> {
            let lists: IApplicationDocumentLists =
                unsafe { CoCreateInstance(&ApplicationDocumentLists, None, CLSCTX_INPROC_SERVER) }?;
            unsafe { lists.SetAppID(&HSTRING::from(app_id)) }?;
            let array: IObjectArray = unsafe { lists.GetList(kind, wanted) }?;
            let count = unsafe { array.GetCount() }?;
            Ok((0..count).filter_map(|index| unsafe { array.GetAt::<IUnknown>(index) }.ok()).collect())
        })()
        .unwrap_or_default();
        let mut entries = Vec::new();
        for object in objects {
            let entry = match object.cast::<IShellLinkW>() {
                Ok(link) => save_link(&link).and_then(|bytes| self.link(&bytes, false)),
                Err(_) => object.cast::<IShellItem>().ok().and_then(|item| self.item(&item)),
            };
            entries.extend(entry);
            if entries.len() == MOST_RECENT {
                break;
            }
        }
        entries
    }
}

/// An absolute item ID list the shell allocated, freed on drop.
struct IdList(*mut ITEMIDLIST);

impl IdList {
    fn of_link(link: &IShellLinkW) -> Option<Self> {
        let list = unsafe { link.GetIDList() }.ok()?;
        (!list.is_null()).then_some(Self(list))
    }

    fn bytes(&self) -> &[u8] {
        let size = unsafe { ILGetSize(Some(self.0)) } as usize;
        // SAFETY: the list is valid and ILGetSize counts its bytes, the terminator included.
        unsafe { std::slice::from_raw_parts(self.0.cast::<u8>(), size) }
    }

    fn name(&self, kind: SIGDN) -> Option<String> {
        let name = unsafe { SHGetNameFromIDList(self.0, kind) }.ok()?;
        Some(take_text(name))
    }
}

impl Drop for IdList {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0.cast_const().cast())) };
    }
}

fn load_link(bytes: &[u8]) -> crate::Result<IShellLinkW> {
    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }?;
    let stream = unsafe { SHCreateMemStream(Some(bytes)) }.ok_or_else(|| crate::Error::from(E_FAIL))?;
    unsafe { link.cast::<IPersistStream>()?.Load(&stream) }?;
    Ok(link)
}

fn save_link(link: &IShellLinkW) -> Option<Vec<u8>> {
    let stream = unsafe { SHCreateMemStream(None) }?;
    unsafe { link.cast::<IPersistStream>().ok()?.Save(&stream, false) }.ok()?;
    read_stream(&stream)
}

/// A link's icon through its own `IExtractIconW`, which follows its icon location or its target.
fn link_icon(link: &IShellLinkW, size: i32) -> Option<IconRef> {
    icons::extract(&link.cast().ok()?, size)
}

/// A shell item's small icon.
fn item_icon(list: *const ITEMIDLIST) -> Option<IconRef> {
    let mut info = SHFILEINFOW::default();
    let found = unsafe {
        SHGetFileInfoW(
            PCWSTR(list.cast()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_PIDL | SHGFI_ICON | SHGFI_SMALLICON,
        )
    };
    (found != 0 && !info.hIcon.0.is_null()).then(|| IconRef::fresh(info.hIcon.0 as isize))
}

fn property_text(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    let mut value = unsafe { store.GetValue(key) }.ok()?;
    let text = unsafe { PropVariantToBSTR(&value) }.map(|text| text.to_string());
    // Clearing a value GetValue filled cannot fail.
    let _ = unsafe { PropVariantClear(&mut value) };
    text.ok().filter(|text| !text.is_empty())
}

fn property_flag(store: &IPropertyStore, key: &PROPERTYKEY) -> bool {
    let Ok(mut value) = (unsafe { store.GetValue(key) }) else {
        return false;
    };
    let flag = unsafe { PropVariantToBoolean(&value) }.is_ok_and(|flag| flag.as_bool());
    let _ = unsafe { PropVariantClear(&mut value) };
    flag
}

/// `text` itself, or the string it points to when it is an indirect string (`@shell32.dll,-21815`).
fn indirect(text: String) -> String {
    if !text.starts_with('@') {
        return text;
    }
    let mut buffer = [0u16; 512];
    match unsafe { SHLoadIndirectString(&HSTRING::from(&text), &mut buffer, None) } {
        Ok(()) => wide_text(&buffer),
        Err(_) => text,
    }
}

/// The text a shell call writes into a buffer, empty when it fails.
fn buffer_text(fill: impl FnOnce(&mut [u16]) -> crate::Result<()>) -> String {
    let mut buffer = [0u16; 1024];
    match fill(&mut buffer) {
        Ok(()) => wide_text(&buffer),
        Err(_) => String::new(),
    }
}

fn wide_text(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&unit| unit == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

/// A string the shell allocated, freed.
fn take_text(text: PWSTR) -> String {
    // SAFETY: the shell returned a valid null-terminated string, which this process owns until it frees it here.
    let owned = unsafe { text.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(text.0.cast_const().cast())) };
    owned
}

fn read_file(path: &Path) -> Option<Vec<u8>> {
    // std opens files sharing read, write and delete, so the shell can keep writing its lists.
    let length = std::fs::metadata(path).ok()?.len();
    (length <= MOST_BYTES).then(|| std::fs::read(path).ok()).flatten()
}

/// A compound file over a private in-memory copy of `bytes`.
fn open_compound(bytes: &[u8]) -> Option<IStorage> {
    let length = u32::try_from(bytes.len()).ok()?;
    let memory = unsafe { CreateILockBytesOnHGlobal(None, true) }.ok()?;
    unsafe { memory.WriteAt(0, bytes.as_ptr().cast(), length, None) }.ok()?;
    unsafe { StgOpenStorageOnILockBytes(&memory, None, STGM_READ | STGM_SHARE_EXCLUSIVE, None, None) }.ok()
}

fn stream_bytes(storage: &IStorage, name: &str) -> Option<Vec<u8>> {
    let stream = unsafe { storage.OpenStream(&HSTRING::from(name), None, STGM_READ | STGM_SHARE_EXCLUSIVE, 0) };
    read_stream(&stream.ok()?)
}

/// Everything in `stream`, from its start.
fn read_stream(stream: &IStream) -> Option<Vec<u8>> {
    let mut stat = STATSTG::default();
    unsafe { stream.Stat(&mut stat, STATFLAG_NONAME) }.ok()?;
    if stat.cbSize > MOST_BYTES {
        return None;
    }
    let mut bytes = vec![0u8; stat.cbSize as usize];
    unsafe { stream.Seek(0, STREAM_SEEK_SET, None) }.ok()?;
    let mut read = 0u32;
    unsafe { stream.Read(bytes.as_mut_ptr().cast(), bytes.len() as u32, Some(&mut read)) }.ok().ok()?;
    bytes.truncate(read as usize);
    Some(bytes)
}

// ---------------------------------------------------------------------------------------------------------------------
// Opening

/// Runs a link the way Explorer does: its own default command, which starts the target with the link's arguments,
/// working folder and window state.
fn run_link(bytes: &[u8]) -> crate::Result<()> {
    const FIRST: u32 = 1;
    let menu: IContextMenu = load_link(bytes)?.cast()?;
    let popup = unsafe { CreatePopupMenu() }?;
    let result = (|| {
        unsafe { menu.QueryContextMenu(popup, 0, FIRST, 0x7FFF, CMF_DEFAULTONLY) }.ok()?;
        let id = unsafe { GetMenuDefaultItem(popup, 0, GET_MENU_DEFAULT_ITEM_FLAGS(0)) };
        // A command offset goes where the verb's name would, as MAKEINTRESOURCE does.
        let verb = if id == u32::MAX || id < FIRST {
            PCSTR(c"open".as_ptr().cast())
        } else {
            PCSTR((id - FIRST) as usize as *const u8)
        };
        let info = CMINVOKECOMMANDINFO {
            cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
            fMask: INVOKE_FLAGS,
            lpVerb: verb,
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        unsafe { menu.InvokeCommand(&info) }
    })();
    let _ = unsafe { DestroyMenu(popup) };
    result
}

/// Opens an item with `app`: the file type's handler that is `app`, else `app` with the file's path, else (folders,
/// virtual items, packaged apps) the item's default command.
fn open_item(idlist: &[u8], app: &str) -> crate::Result<()> {
    let list = idlist.as_ptr().cast::<ITEMIDLIST>();
    let item: IShellItem = unsafe { SHCreateItemFromIDList(list) }?;
    let attributes = unsafe { item.GetAttributes(SFGAO_FILESYSTEM | SFGAO_FOLDER | SFGAO_STREAM) }.unwrap_or_default();
    let file = attributes.contains(SFGAO_FILESYSTEM)
        && (attributes.contains(SFGAO_STREAM) || !attributes.contains(SFGAO_FOLDER));
    if file && let Ok(path) = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.map(take_text) {
        if let Some(extension) = Path::new(&path).extension().and_then(|extension| extension.to_str())
            && let Some(result) = open_with_handler(&item, extension, app)
        {
            return result;
        }
        if Path::new(app).is_file() && !upper(app).contains(r"\WINDOWSAPPS\") {
            return shell_execute(Some(&HSTRING::from(app)), Some(&HSTRING::from(format!("\"{path}\""))), None);
        }
    }
    shell_execute(None, None, Some(list))
}

/// Opens `item` with the registered handler of `extension` that is `app`; None when no handler is.
fn open_with_handler(item: &IShellItem, extension: &str, app: &str) -> Option<crate::Result<()>> {
    let handlers = unsafe { SHAssocEnumHandlers(&HSTRING::from(format!(".{extension}")), ASSOC_FILTER_NONE) }.ok()?;
    for _ in 0..64 {
        let mut slot = [None];
        let mut fetched = 0u32;
        unsafe { handlers.Next(&mut slot, Some(&mut fetched)) }.ok()?;
        let handler = slot[0].take().filter(|_| fetched == 1)?;
        let Ok(name) = (unsafe { handler.GetName() }).map(take_text) else { continue };
        if upper(&name) == upper(app) {
            let run = || -> crate::Result<()> {
                let data: IDataObject = unsafe { item.BindToHandler(None, &BHID_DataObject) }?;
                unsafe { handler.Invoke(&data) }
            };
            return Some(run());
        }
    }
    None
}

fn shell_execute(
    file: Option<&HSTRING>,
    parameters: Option<&HSTRING>,
    list: Option<*const ITEMIDLIST>,
) -> crate::Result<()> {
    let pointer = |text: Option<&HSTRING>| text.map_or(PCWSTR::null(), |text| PCWSTR(text.as_ptr()));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: INVOKE_FLAGS | if list.is_some() { SEE_MASK_INVOKEIDLIST } else { 0 },
        lpFile: pointer(file),
        lpParameters: pointer(parameters),
        lpIDList: list.map_or(std::ptr::null_mut(), |list| list.cast_mut().cast()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }
}

#[cfg(test)]
mod tests {
    use std::mem::ManuallyDrop;

    use windows::Win32::System::Com::StructuredStorage::{
        PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0, StgCreateDocfileOnILockBytes,
    };
    use windows::Win32::System::Com::{STGC_DEFAULT, STGM_CREATE, STGM_READWRITE};
    use windows::Win32::System::Variant::VT_LPWSTR;
    use windows::Win32::UI::Shell::SHStrDupW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWMINNOACTIVE;

    use super::*;

    const SYSTEM: &str = "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}";

    #[test]
    fn app_ids_match_published_vectors() {
        // Hexacorn's appid_calc.pl and the forensic AppID lists: Notepad (64-bit), File Explorer, Chrome, Edge.
        assert_eq!(app_id(&format!(r"{SYSTEM}\notepad.exe")), 0x9b9c_dc69_c1c2_4e2b);
        assert_eq!(app_id("Microsoft.Windows.Explorer"), 0xf01b_4d95_cf55_d32a);
        assert_eq!(app_id("Chrome"), 0x5d69_6d52_1de2_38c3);
        assert_eq!(app_id("MSEdge"), 0xccba_5a59_86c7_7e43);
        assert_eq!(app_id("microsoft.windows.explorer"), app_id("MICROSOFT.WINDOWS.EXPLORER"));
        // File names drop leading zeros (Notepad's packaged AppID, seen on Windows 11).
        assert_eq!(format!("{:x}", app_id("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App")), "a61657a5e5dfbdc");
    }

    fn folder(guid: &str, path: &str) -> (String, String) {
        (guid.to_owned(), path.to_owned())
    }

    #[test]
    fn programs_are_named_by_known_folders_first() {
        let machine = [
            folder("{6D809377-6AF0-444B-8957-A3773F02200E}", r"C:\PROGRAM FILES"),
            folder("{6365D5A7-0F0D-45E5-87F6-0DA56B6A4F7D}", r"C:\PROGRAM FILES\COMMON FILES"),
            folder(SYSTEM, r"C:\WINDOWS\SYSTEM32"),
            folder("{F38BF404-1D43-42F2-9305-67DE0B28FC23}", r"C:\WINDOWS"),
        ];
        let user = [folder("{3EB685DB-65F9-4CF6-A03A-E3EF65729F3D}", r"C:\USERS\ME\APPDATA\ROAMING")];
        let notepad = identities(None, r"C:\Windows\System32\notepad.exe", &machine, &user);
        assert_eq!(notepad, [format!(r"{SYSTEM}\NOTEPAD.EXE"), r"C:\WINDOWS\SYSTEM32\NOTEPAD.EXE".to_owned()]);
        assert_eq!(app_id(&notepad[0]), 0x9b9c_dc69_c1c2_4e2b);
        assert_eq!(
            identities(None, r"C:\Program Files\Common Files\Tool\tool.exe", &machine, &user)[0],
            r"{6365D5A7-0F0D-45E5-87F6-0DA56B6A4F7D}\TOOL\TOOL.EXE"
        );
        // A folder only counts at a path boundary.
        assert_eq!(
            identities(None, r"C:\Program Files Extra\x.exe", &machine, &user),
            [r"C:\PROGRAM FILES EXTRA\X.EXE"]
        );
        // Per-user programs are named by their plain path first.
        assert_eq!(
            identities(None, r"C:\Users\me\AppData\Roaming\Spotify\Spotify.exe", &machine, &user),
            [
                r"C:\USERS\ME\APPDATA\ROAMING\SPOTIFY\SPOTIFY.EXE".to_owned(),
                r"{3EB685DB-65F9-4CF6-A03A-E3EF65729F3D}\SPOTIFY\SPOTIFY.EXE".to_owned()
            ]
        );
        // An explicit AppUserModelID is the only AppID.
        assert_eq!(identities(Some(" Chrome "), r"C:\Program Files\Google\chrome.exe", &machine, &user), ["CHROME"]);
        assert!(identities(None, " ", &machine, &user).is_empty());
        assert_eq!(guid_text(&FOLDERID_System), SYSTEM);
    }

    fn utf16(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    /// A small `.lnk` by hand: header, an empty ID list, a Unicode name and arguments, one extra block, the end.
    fn handmade_link() -> Vec<u8> {
        let mut data = 0x4Cu32.to_le_bytes().to_vec();
        data.extend(SHELL_LINK_CLSID);
        data.extend((0x01u32 | 0x04 | 0x20 | 0x80).to_le_bytes());
        data.resize(0x4C, 0);
        data.extend([2, 0, 0, 0]);
        for text in ["Name", "--flag"] {
            data.extend((text.len() as u16).to_le_bytes());
            data.extend(utf16(text));
        }
        data.extend(12u32.to_le_bytes());
        data.extend(0xA000_0009u32.to_le_bytes());
        data.extend([1, 2, 3, 4]);
        data.extend(0u32.to_le_bytes());
        data
    }

    #[test]
    fn measures_links() {
        let link = handmade_link();
        let mut padded = link.clone();
        padded.extend([0xAB; 7]);
        assert_eq!(link_size(&padded), Some(link.len()));
        assert_eq!(link_size(&link[..link.len() - 1]), None);
        assert_eq!(link_size(&[0; 0x60]), None);
    }

    /// A custom destinations file with `categories`, each a type and its body.
    fn custom_file(categories: &[(u32, Vec<u8>)]) -> Vec<u8> {
        let mut data = [2u32, categories.len() as u32, 0].iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<_>>();
        for (kind, body) in categories {
            data.extend(kind.to_le_bytes());
            data.extend(body);
            data.extend(FOOTER.to_le_bytes());
        }
        data
    }

    fn entries(links: &[&[u8]]) -> Vec<u8> {
        let mut data = (links.len() as u32).to_le_bytes().to_vec();
        for link in links {
            data.extend(SHELL_LINK_CLSID);
            data.extend(*link);
        }
        data
    }

    #[test]
    fn reads_custom_destinations() {
        let link = handmade_link();
        let mut named = 5u16.to_le_bytes().to_vec();
        named.extend(utf16("Saved"));
        named.extend(entries(&[&link, &link]));
        let file = custom_file(&[(2, entries(&[&link])), (0, named), (1, RECENT.to_le_bytes().to_vec())]);
        let categories = parse_custom(&file);
        let headings: Vec<_> = categories.iter().map(|category| &category.heading).collect();
        assert_eq!(headings, [&Heading::Tasks, &Heading::Named("Saved".into()), &Heading::Known(RECENT)]);
        assert_eq!(categories[1].links.len(), 2);
        for range in categories.iter().flat_map(|category| &category.links) {
            assert_eq!(&file[range.clone()], &link[..]);
        }
        // A damaged category ends the list there; what came before stays.
        let cut = categories[1].links[1].start + 10;
        assert_eq!(parse_custom(&file[..cut]).len(), 1);
        let mut stranger = file.clone();
        stranger[categories[1].links[0].start - 16] ^= 0xFF;
        assert_eq!(parse_custom(&stranger).len(), 1);
        assert!(parse_custom(&[1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]).is_empty());
        assert!(parse_custom(&custom_file(&[])).is_empty());
    }

    /// A DestList stream of `version` with `(entry number, pin position, path)` entries.
    fn dest_list(version: u32, entries: &[(u32, i32, &str)]) -> Vec<u8> {
        let mut data = [version, entries.len() as u32].iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<_>>();
        data.resize(32, 0);
        for &(number, pin, path) in entries {
            let mut fixed = [0u8; 130];
            fixed[88..92].copy_from_slice(&number.to_le_bytes());
            fixed[108..112].copy_from_slice(&pin.to_le_bytes());
            fixed[128..130].copy_from_slice(&(path.len() as u16).to_le_bytes());
            data.extend(fixed);
            data.extend(utf16(path));
            data.extend([0; 4]);
        }
        data
    }

    #[test]
    fn finds_pins_in_dest_lists() {
        let entries =
            [(1, -1, r"C:\a.txt"), (0x1b, 1, r"D:\b"), (2, 0, "knownfolder:{374DE290-123F-4565-9164-39C4925E467B}")];
        assert_eq!(pinned_streams(&dest_list(6, &entries)), [2, 0x1b]);
        assert_eq!(pinned_streams(&dest_list(4, &entries[..2])), [0x1b]);
        assert!(pinned_streams(&dest_list(1, &entries)).is_empty());
        let whole = dest_list(6, &entries);
        assert_eq!(pinned_streams(&whole[..whole.len() - 3]), [0x1b]);
        assert!(pinned_streams(&[6, 0]).is_empty());
    }

    fn cmd() -> String {
        known_folder(&FOLDERID_System).unwrap().join("cmd.exe").to_string_lossy().into_owned()
    }

    /// A real shell link's `.lnk` data, with a jump list title when given.
    fn shell_link(target: &str, arguments: &str, title: Option<&str>) -> Vec<u8> {
        let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.unwrap();
        unsafe { link.SetPath(&HSTRING::from(target)) }.unwrap();
        unsafe { link.SetArguments(&HSTRING::from(arguments)) }.unwrap();
        unsafe { link.SetShowCmd(SW_SHOWMINNOACTIVE) }.unwrap();
        if let Some(title) = title {
            // The link's store takes the value as InitPropVariantFromString makes it: text the caller allocated.
            let text = unsafe { SHStrDupW(&HSTRING::from(title)) }.unwrap();
            let mut value = PROPVARIANT {
                Anonymous: PROPVARIANT_0 {
                    Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                        vt: VT_LPWSTR,
                        Anonymous: PROPVARIANT_0_0_0 { pwszVal: text },
                        ..Default::default()
                    }),
                },
            };
            let store: IPropertyStore = link.cast().unwrap();
            unsafe { store.SetValue(&PKEY_TITLE, &value) }.unwrap();
            unsafe { store.Commit() }.unwrap();
            unsafe { PropVariantClear(&mut value) }.unwrap();
        }
        save_link(&link).unwrap()
    }

    #[test]
    fn reads_tasks_written_by_the_shell() {
        let _com = Com::init_single_threaded();
        let task = shell_link(&cmd(), "/c exit", Some("New window"));
        assert_eq!(link_size(&task), Some(task.len()));
        let file = custom_file(&[(2, entries(&[&task, &task]))]);
        let categories = parse_custom(&file);
        let mut builder = Builder::new(&cmd());
        let entry = builder.link(&file[categories[0].links[1].clone()], false).unwrap();
        assert_eq!(entry.title, "New window");
        assert!(entry.icon.is_some());
        assert!(matches!(&entry.launch, Launch::Link(bytes) if *bytes == task));
    }

    #[test]
    fn reads_pins_from_a_compound_file() {
        let _com = Com::init_single_threaded();
        let pinned = shell_link(&cmd(), "", None);
        let file = {
            let memory = unsafe { CreateILockBytesOnHGlobal(None, true) }.unwrap();
            let storage = unsafe {
                StgCreateDocfileOnILockBytes(&memory, STGM_CREATE | STGM_READWRITE | STGM_SHARE_EXCLUSIVE, 0)
            }
            .unwrap();
            let streams = [("DestList", dest_list(6, &[(1, -1, "x"), (0x1a, 0, "y")])), ("1a", pinned)];
            for (name, bytes) in streams {
                let stream = unsafe {
                    storage.CreateStream(
                        &HSTRING::from(name),
                        STGM_CREATE | STGM_READWRITE | STGM_SHARE_EXCLUSIVE,
                        0,
                        0,
                    )
                }
                .unwrap();
                unsafe { stream.Write(bytes.as_ptr().cast(), bytes.len() as u32, None) }.unwrap();
            }
            unsafe { storage.Commit(STGC_DEFAULT.0 as u32) }.unwrap();
            drop(storage);
            let mut stat = STATSTG::default();
            unsafe { memory.Stat(&mut stat, STATFLAG_NONAME.0 as u32) }.unwrap();
            let mut file = vec![0u8; stat.cbSize as usize];
            unsafe { memory.ReadAt(0, file.as_mut_ptr().cast(), file.len() as u32, None) }.unwrap();
            file
        };
        let entries = Builder::new(&cmd()).pinned(&file);
        assert_eq!(entries.len(), 1);
        assert!(entries[0].title.to_lowercase().starts_with("cmd"), "{}", entries[0].title);
        assert!(matches!(&entries[0].launch, Launch::Item { app, .. } if *app == cmd()));
        assert!(Builder::new(&cmd()).pinned(&file[..file.len() / 2]).is_empty());
        assert!(Builder::new(&cmd()).pinned(b"not a compound file").is_empty());
    }

    #[test]
    fn opening_a_task_runs_its_link() {
        let _com = Com::init_single_threaded();
        let marker = std::env::temp_dir().join(format!("mochi-jumplist-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&marker);
        let conhost = known_folder(&FOLDERID_System).unwrap().join("conhost.exe");
        let arguments = format!("--headless \"{}\" /c echo opened> \"{}\"", cmd(), marker.display());
        let entry = JumpEntry {
            title: "Task".into(),
            icon: None,
            launch: Launch::Link(shell_link(&conhost.to_string_lossy(), &arguments, Some("Task"))),
        };
        entry.open().unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !marker.is_file() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        let written = std::fs::read_to_string(&marker);
        let _ = std::fs::remove_file(&marker);
        assert_eq!(written.unwrap().trim(), "opened");
    }

    /// Opens a script written to the temp folder as a jump list item of `app`, and waits for what it writes.
    fn open_script_with(app: &str) -> std::io::Result<String> {
        let folder = std::env::temp_dir().join(format!("mochi-jumplist-item-{}", std::process::id()));
        std::fs::create_dir_all(&folder)?;
        let (script, marker) = (folder.join("item.cmd"), folder.join("marker.txt"));
        std::fs::write(&script, format!("@echo opened> \"{}\"\r\n", marker.display()))?;
        let item: IShellItem =
            unsafe { windows::Win32::UI::Shell::SHCreateItemFromParsingName(&HSTRING::from(script.as_os_str()), None) }
                .unwrap();
        let target = IdList(unsafe { SHGetIDListFromObject(&item) }.unwrap());
        let entry = JumpEntry {
            title: "item.cmd".into(),
            icon: None,
            launch: Launch::Item { idlist: target.bytes().to_vec(), app: app.to_owned() },
        };
        entry.open().unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !marker.is_file() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(Duration::from_millis(200));
        let written = std::fs::read_to_string(&marker);
        std::fs::remove_dir_all(&folder)?;
        written
    }

    #[test]
    #[ignore = "flashes a console window on the desktop"]
    fn opening_an_item_uses_the_app_or_its_default_command() {
        let _com = Com::init_single_threaded();
        // A program: it gets the file's path (conhost runs the script it is given).
        let conhost = known_folder(&FOLDERID_System).unwrap().join("conhost.exe");
        assert_eq!(open_script_with(&conhost.to_string_lossy()).unwrap().trim(), "opened");
        // No such program: the item's default command, which runs a script.
        assert_eq!(open_script_with(r"C:\Nowhere\made-up-app.exe").unwrap().trim(), "opened");
    }

    #[test]
    fn apps_without_lists_have_none_at_once() {
        let started = Instant::now();
        assert!(read(None, r"C:\Nowhere\Made Up\made-up-app.exe").is_empty());
        assert!(read(Some("Mochi.Made.Up.App"), r"C:\Nowhere\made-up-app.exe").is_empty());
        assert!(read(None, "").is_empty());
        assert!(started.elapsed() < Duration::from_millis(500), "{:?}", started.elapsed());
    }

    fn show(groups: &[JumpGroup]) -> String {
        groups
            .iter()
            .map(|group| {
                let titles: Vec<_> = group.entries.iter().map(|entry| entry.title.as_str()).collect();
                format!("{}: {}", group.name, titles.join(" | "))
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Lists of apps on this PC; run with `--ignored --nocapture` to see them.
    #[test]
    #[ignore = "depends on the apps and jump lists of this PC"]
    fn reads_live_jump_lists() {
        let windows = known_folder(&FOLDERID_Windows).unwrap();
        let explorer = read(Some("Microsoft.Windows.Explorer"), &windows.join("explorer.exe").to_string_lossy());
        println!("Explorer\n{}\n", show(&explorer));
        assert!(!explorer.is_empty());
        assert!(explorer.iter().flat_map(|group| &group.entries).all(|entry| !entry.title.is_empty()));
        let local = known_folder(&FOLDERID_LocalAppData).unwrap();
        let apps = [
            ("Microsoft.VisualStudioCode", local.join(r"Programs\Microsoft VS Code\Code.exe")),
            ("Chrome", PathBuf::from(r"C:\Program Files\Google\Chrome\Application\chrome.exe")),
            ("MSEdge", PathBuf::from(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe")),
        ];
        for (aumid, exe) in apps {
            let started = Instant::now();
            let groups = read(Some(aumid), &exe.to_string_lossy());
            println!("{aumid} ({:?})\n{}\n", started.elapsed(), show(&groups));
            assert!(groups.iter().any(|group| group.name == "Tasks"), "{aumid}");
        }
        // Programs without an AppUserModelID: a machine-wide known folder, a plain per-user path.
        let roaming = known_folder(&FOLDERID_RoamingAppData).unwrap();
        let programs = [
            (windows.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"), "Tasks"),
            (PathBuf::from(r"C:\Program Files\KeePassXC\KeePassXC.exe"), "Recent"),
            (roaming.join(r"Spotify\Spotify.exe"), "Recently Played"),
        ];
        for (exe, group) in programs {
            let groups = read(None, &exe.to_string_lossy());
            println!("{}\n{}\n", exe.display(), show(&groups));
            assert!(groups.iter().any(|found| found.name == group), "{}", exe.display());
        }
    }
}
