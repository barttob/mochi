//! The apps Start's All apps list shows, desktop and Store, and a watch that says when that list may have changed.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::ApplicationModel::{PackageCatalog, PackageInstallingEventArgs, PackageUninstallingEventArgs};
use windows::Foundation::TypedEventHandler;
use windows::Win32::Foundation::{E_FAIL, PROPERTYKEY};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, FOLDERID_CommonPrograms, FOLDERID_Programs, IEnumShellItems, IShellItem,
    IShellItem2, KF_FLAG_DEFAULT, SHGetKnownFolderItem, SHGetKnownFolderPath, SIGDN, SIGDN_NORMALDISPLAY,
    SIGDN_PARENTRELATIVEPARSING,
};
use windows::core::{GUID, Interface, PWSTR, Ref};

use crate::com::Com;
use crate::filewatch::FileWatch;

/// `PKEY_Link_TargetParsingPath`: the program or file a shortcut points at.
const PKEY_LINK_TARGET_PARSING_PATH: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25), pid: 2 };
/// `PKEY_ItemPathDisplay`: an item's path as Explorer shows it.
const PKEY_ITEM_PATH_DISPLAY: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0xe3e0584c_b788_4a5a_bb20_7f5a44c9acdd), pid: 7 };
/// `PKEY_AppUserModel_HostEnvironment`: 1 for a Store app in its container, 0 or 2 for a program.
const PKEY_HOST_ENVIRONMENT: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 14 };
/// Installs and removals often come as several changes in a row; they count as one once this quiet.
const SETTLE: Duration = Duration::from_secs(1);

/// An app in Start's All apps list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartApp {
    /// The name Start shows.
    pub name: String,
    /// The app's name inside `shell:AppsFolder`: its AppUserModelID (Store apps and apps that set one, e.g.
    /// `Microsoft.WindowsCalculator_8wekyb3d8bbwe!App`), else a path-like id such as
    /// `{6D809377-6AF0-444B-8957-A3773F02200E}\App\app.exe`.
    pub id: String,
    /// The program or shortcut on disk, when there is one; None for Store apps.
    pub path: Option<String>,
    /// Whether it can run as administrator: every program can, a Store app in its container cannot.
    pub admin: bool,
}

impl StartApp {
    /// What starts the app: `shell:AppsFolder\<id>`.
    pub fn target(&self) -> String {
        format!(r"shell:AppsFolder\{}", self.id)
    }
}

/// Every app Start's All apps list shows, sorted by name; apps without a name are left out.
pub fn start_apps() -> Vec<StartApp> {
    let _com = Com::init_single_threaded();
    let Ok(folder) = (unsafe { SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) })
    else {
        return Vec::new();
    };
    let Ok(items) = (unsafe { folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) }) else {
        return Vec::new();
    };
    let mut apps = Vec::new();
    let mut seen = HashSet::new();
    loop {
        let mut batch: [Option<IShellItem>; 32] = Default::default();
        let mut fetched = 0;
        // S_FALSE (fewer than asked for) counts as success; no items at all means the end.
        if unsafe { items.Next(&mut batch, Some(&mut fetched)) }.is_err() || fetched == 0 {
            break;
        }
        for item in batch.iter().take(fetched as usize).flatten() {
            if let Some(app) = describe(item)
                && seen.insert((app.name.to_lowercase(), app.id.to_lowercase()))
            {
                apps.push(app);
            }
        }
    }
    apps.sort_by_cached_key(|app| (app.name.to_lowercase(), app.id.to_lowercase()));
    apps
}

/// One item of the apps folder; None without a name or id.
fn describe(item: &IShellItem) -> Option<StartApp> {
    let name = display_name(item, SIGDN_NORMALDISPLAY).filter(|name| !name.trim().is_empty())?;
    let id = display_name(item, SIGDN_PARENTRELATIVEPARSING).filter(|id| !id.is_empty())?;
    let details = item.cast::<IShellItem2>().ok();
    let host = details.as_ref().and_then(|item| unsafe { item.GetUInt32(&PKEY_HOST_ENVIRONMENT) }.ok());
    let path = details.and_then(|item| {
        [PKEY_LINK_TARGET_PARSING_PATH, PKEY_ITEM_PATH_DISPLAY]
            .iter()
            .find_map(|key| property(&item, key).filter(|path| Path::new(path).is_absolute()))
    });
    let path = path.or_else(|| id_path(&id));
    Some(StartApp { name, id, path, admin: host != Some(1) })
}

fn display_name(item: &IShellItem, form: SIGDN) -> Option<String> {
    take(unsafe { item.GetDisplayName(form) }.ok()?)
}

fn property(item: &IShellItem2, key: &PROPERTYKEY) -> Option<String> {
    take(unsafe { item.GetString(key) }.ok()?).filter(|text| !text.is_empty())
}

/// Copies a string the shell allocated, and frees it.
fn take(text: PWSTR) -> Option<String> {
    // SAFETY: on success the shell returns a valid null-terminated string, which this process then owns.
    let copy = unsafe { text.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(text.0.cast_const().cast())) };
    copy
}

/// The file a path-like id names, when it exists: the id itself, or one starting with a known folder's id such as
/// `{6D809377-6AF0-444B-8957-A3773F02200E}\App\app.exe` (Program Files).
fn id_path(id: &str) -> Option<String> {
    let path = match split_known_folder(id) {
        Some((folder, rest)) => known_folder(&folder)?.join(rest),
        None => PathBuf::from(id),
    };
    (path.is_absolute() && path.exists()).then(|| path.to_string_lossy().into_owned())
}

/// A known folder's id and the rest of a path that starts with it in braces.
fn split_known_folder(id: &str) -> Option<(GUID, &str)> {
    let rest = id.strip_prefix('{')?;
    let (guid, rest) = rest.split_once('}')?;
    let guid = GUID::try_from(guid).ok()?;
    Some((guid, rest.trim_start_matches('\\')))
}

pub(crate) fn known_folder(id: &GUID) -> Option<PathBuf> {
    take(unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok()?).map(PathBuf::from)
}

/// News for the watch's thread.
enum Poke {
    Changed,
    Stop,
}

/// Says when the apps list may have changed: something changed in the user's or everyone's Start menu programs, or
/// a Store package was installed or removed for this user. Dropping it stops everything and joins its threads.
pub struct AppsWatch {
    folders: Vec<FileWatch>,
    packages: Option<Packages>,
    poke: Sender<Poke>,
    thread: Option<JoinHandle<()>>,
}

/// The package catalog, followed while it lives.
struct Packages {
    catalog: PackageCatalog,
    installing: i64,
    uninstalling: i64,
}

impl AppsWatch {
    /// Calls `on_change` on a thread of its own once things have been quiet for a second after a change. The user's
    /// Start menu must be watchable; everyone's Start menu and the package catalog are followed when Windows allows.
    pub fn start(on_change: impl Fn() + Send + Sync + 'static) -> crate::Result<Self> {
        let (poke, poked) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("mochi-apps-watch".into())
            .spawn(move || settle(&poked, SETTLE, &on_change))
            .map_err(|e| crate::Error::new(E_FAIL, e.to_string()))?;
        let mut watch = Self { folders: Vec::new(), packages: None, poke, thread: Some(thread) };
        let user = known_folder(&FOLDERID_Programs).ok_or_else(|| crate::Error::new(E_FAIL, "no Start menu"))?;
        watch.folders.push(watch.folder(&user)?);
        if let Some(common) = known_folder(&FOLDERID_CommonPrograms)
            && let Ok(folder) = watch.folder(&common)
        {
            watch.folders.push(folder);
        }
        watch.packages = watch.packages().ok();
        Ok(watch)
    }

    fn folder(&self, path: &Path) -> crate::Result<FileWatch> {
        let poke = self.poke.clone();
        FileWatch::folder(path, move || {
            let _ = poke.send(Poke::Changed);
        })
    }

    /// Follows packages installed or removed for this user. The handlers only poke the watch's thread.
    fn packages(&self) -> crate::Result<Packages> {
        let catalog = PackageCatalog::OpenForCurrentUser()?;
        let poke = self.poke.clone();
        let installing =
            catalog.PackageInstalling(&TypedEventHandler::new(move |_, args: Ref<PackageInstallingEventArgs>| {
                if args.as_ref().is_some_and(|args| args.IsComplete().unwrap_or(false)) {
                    let _ = poke.send(Poke::Changed);
                }
                Ok(())
            }))?;
        let poke = self.poke.clone();
        let uninstalling =
            catalog.PackageUninstalling(&TypedEventHandler::new(move |_, args: Ref<PackageUninstallingEventArgs>| {
                if args.as_ref().is_some_and(|args| args.IsComplete().unwrap_or(false)) {
                    let _ = poke.send(Poke::Changed);
                }
                Ok(())
            }));
        match uninstalling {
            Ok(uninstalling) => Ok(Packages { catalog, installing, uninstalling }),
            Err(error) => {
                let _ = catalog.RemovePackageInstalling(installing);
                Err(error)
            }
        }
    }
}

impl Drop for AppsWatch {
    fn drop(&mut self) {
        if let Some(packages) = self.packages.take() {
            let _ = packages.catalog.RemovePackageInstalling(packages.installing);
            let _ = packages.catalog.RemovePackageUninstalling(packages.uninstalling);
        }
        self.folders.clear();
        // The thread may already have ended; either way it is told to stop.
        let _ = self.poke.send(Poke::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Calls `on_change` once each run of changes has been quiet for `quiet`, until told to stop.
fn settle(poked: &Receiver<Poke>, quiet: Duration, on_change: &dyn Fn()) {
    loop {
        match poked.recv() {
            Ok(Poke::Changed) => {}
            Ok(Poke::Stop) | Err(_) => return,
        }
        loop {
            match poked.recv_timeout(quiet) {
                Ok(Poke::Changed) => {}
                Ok(Poke::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => break,
            }
        }
        on_change();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn lists_start_apps() {
        let apps = start_apps();
        assert!(apps.len() > 5, "{apps:?}");
        assert!(apps.iter().all(|app| !app.name.trim().is_empty() && !app.id.is_empty()));
        let entries: HashSet<(String, String)> =
            apps.iter().map(|app| (app.name.to_lowercase(), app.id.to_lowercase())).collect();
        assert_eq!(entries.len(), apps.len(), "each entry once; two shortcuts to one program both stay");
        assert!(apps.windows(2).all(|pair| pair[0].name.to_lowercase() <= pair[1].name.to_lowercase()));
        assert!(apps.iter().any(|app| app.path.is_some()), "some apps are programs on disk");
        assert!(apps.iter().filter_map(|app| app.path.as_deref()).all(|path| Path::new(path).is_absolute()));
        assert!(apps.iter().filter(|app| app.path.is_some()).all(|app| app.admin), "every program can");
        let app = &apps[0];
        assert_eq!(app.target(), format!(r"shell:AppsFolder\{}", app.id));
    }

    #[test]
    fn reads_path_like_ids() {
        let (folder, rest) = split_known_folder(r"{6D809377-6AF0-444B-8957-A3773F02200E}\App\app.exe").unwrap();
        assert_eq!(folder, GUID::from_u128(0x6d809377_6af0_444b_8957_a3773f02200e));
        assert_eq!(rest, r"App\app.exe");
        assert_eq!(split_known_folder("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"), None);
        assert_eq!(split_known_folder("{not a guid}\\x"), None);
        let system = known_folder(&GUID::from_u128(0x1ac14e77_02e7_4e5d_b744_2eb1ae5198b7)).unwrap();
        let cmd = r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\cmd.exe";
        assert_eq!(id_path(cmd), Some(system.join("cmd.exe").to_string_lossy().into_owned()));
        assert_eq!(id_path("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"), None);
    }

    #[test]
    fn settles_runs_of_changes() {
        let (poke, poked) = mpsc::channel();
        let (tx, rx) = mpsc::channel();
        let thread =
            std::thread::spawn(move || settle(&poked, Duration::from_millis(100), &move || tx.send(()).unwrap()));
        for _ in 0..5 {
            poke.send(Poke::Changed).unwrap();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "a run of changes counts once");
        poke.send(Poke::Changed).unwrap();
        poke.send(Poke::Stop).unwrap();
        thread.join().unwrap();
        assert!(rx.try_recv().is_err(), "stopping drops a change still settling");
    }

    #[test]
    fn watch_starts_and_stops() {
        let watch = AppsWatch::start(|| {}).unwrap();
        assert!(!watch.folders.is_empty());
        let start = Instant::now();
        drop(watch);
        assert!(start.elapsed() < Duration::from_secs(2));
    }
}
