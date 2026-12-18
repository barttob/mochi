//! Installed browsers' profiles, bookmarks and history, read from their own files for Pop.
//!
//! Chromium browsers (Chrome, Edge, Brave, Vivaldi, Chromium, Opera) keep profiles in `Local State`, bookmarks in a
//! `Bookmarks` JSON file and history in a `History` SQLite file; Firefox lists profiles in `profiles.ini` and keeps
//! both in `places.sqlite`. Whatever cannot be read is skipped quietly.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use mochi_core::json::{self, Json};

use super::sqlite::{Database, Value};

/// A browser profile Pop can open.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Profile {
    /// "Chrome", "Edge", "Brave", "Vivaldi", "Chromium", "Opera" or "Firefox".
    pub browser: &'static str,
    /// The name the browser shows for it.
    pub name: String,
    /// Its folder.
    pub dir: PathBuf,
    /// The program and arguments that open the browser in this profile, when the program is known.
    pub launch: Option<(String, Vec<String>)>,
}

/// A bookmark or a page from history.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Page {
    pub url: String,
    pub title: String,
    /// The bookmark's folder path, like "Bookmarks bar/Dev"; None for history.
    pub folder: Option<String>,
    pub visits: u32,
    /// The last visit in Unix seconds; 0 when unknown.
    pub last: i64,
    /// The index of its profile in `Library::profiles`.
    pub profile: usize,
}

/// Every profile found, with their bookmarks and their most visited pages.
#[derive(Debug, Default)]
pub(crate) struct Library {
    pub profiles: Vec<Profile>,
    pub bookmarks: Vec<Page>,
    pub history: Vec<Page>,
}

/// Chromium browsers under %LOCALAPPDATA%: name, folder holding `User Data` and `Application`, program file, and
/// whether App Paths knows the program by that file name (Chromium's `chrome.exe` would find Chrome instead).
const CHROMIUM: [(&str, &str, &str, bool); 5] = [
    ("Chrome", "Google/Chrome", "chrome.exe", true),
    ("Edge", "Microsoft/Edge", "msedge.exe", true),
    ("Brave", "BraveSoftware/Brave-Browser", "brave.exe", true),
    ("Vivaldi", "Vivaldi", "vivaldi.exe", true),
    ("Chromium", "Chromium", "chrome.exe", false),
];

/// Address prefixes that are browser internals, bookmarklets or inline data rather than pages to open.
const SKIPPED: [&str; 12] = [
    "chrome:",
    "chrome-extension:",
    "edge:",
    "brave:",
    "vivaldi:",
    "opera:",
    "about:",
    "place:",
    "javascript:",
    "data:",
    "moz-extension:",
    "view-source:",
];

/// Deepest bookmark folder followed.
const MAX_DEPTH: usize = 64;
/// Seconds from 1601-01-01 (Chromium's clock) to 1970-01-01.
const FROM_1601: i64 = 11_644_473_600;

/// Reads every browser's profiles, bookmarks and best `history_per_profile` history pages. `local` and `roaming`
/// are %LOCALAPPDATA% and %APPDATA%; `exe_of("chrome.exe")` gives a program's path from App Paths.
pub(crate) fn read(
    local: &Path,
    roaming: &Path,
    exe_of: &dyn Fn(&str) -> Option<String>,
    history_per_profile: usize,
) -> Library {
    let mut library = Library::default();
    for (browser, folder, exe, registered) in CHROMIUM {
        let base = under(local, folder);
        let program =
            registered.then(|| exe_of(exe)).flatten().or_else(|| existing(base.join("Application").join(exe)));
        let user_data = base.join("User Data");
        for (dir, name) in chromium_profiles(&user_data) {
            let launch = program.clone().map(|program| (program, vec![format!("--profile-directory={dir}")]));
            let profile = Profile { browser, name, dir: user_data.join(dir), launch };
            add_chromium(&mut library, profile, history_per_profile);
        }
    }
    let opera = under(roaming, "Opera Software/Opera Stable");
    if opera.is_dir() {
        // Newer versions keep the profile in a Default folder, older ones in Opera Stable itself.
        let inner = opera.join("Default");
        let dir = if inner.join("History").is_file() || inner.join("Bookmarks").is_file() { inner } else { opera };
        let program = exe_of("opera.exe").or_else(|| existing(under(local, "Programs/Opera/opera.exe")));
        let launch = program.map(|program| (program, Vec::new()));
        add_chromium(
            &mut library,
            Profile { browser: "Opera", name: "Default".into(), dir, launch },
            history_per_profile,
        );
    }
    firefox(&mut library, &under(roaming, "Mozilla/Firefox"), exe_of("firefox.exe"), history_per_profile);
    library
}

/// `root` joined with a relative path written with forward slashes.
fn under(root: &Path, relative: &str) -> PathBuf {
    relative.split('/').filter(|part| !part.is_empty()).fold(root.to_path_buf(), |path, part| path.join(part))
}

fn existing(path: PathBuf) -> Option<String> {
    path.is_file().then(|| path.to_string_lossy().into_owned())
}

/// Whether `url` is a page worth offering.
fn wanted(url: &str) -> bool {
    !url.is_empty()
        && !SKIPPED
            .iter()
            .any(|prefix| url.as_bytes().get(..prefix.len()).is_some_and(|p| p.eq_ignore_ascii_case(prefix.as_bytes())))
}

/// Unix seconds from Chromium's microseconds since 1601; 0 for none.
fn from_chromium(micros: i64) -> i64 {
    (micros / 1_000_000 - FROM_1601).max(0)
}

/// Unix seconds from Firefox's microseconds since 1970; 0 for none.
fn from_firefox(micros: i64) -> i64 {
    (micros / 1_000_000).max(0)
}

fn text(value: Value) -> String {
    match value {
        Value::Text(text) => text,
        _ => String::new(),
    }
}

fn number(value: &Value) -> i64 {
    value.as_i64().unwrap_or(0)
}

fn visits(value: &Value) -> u32 {
    u32::try_from(number(value).max(0)).unwrap_or(u32::MAX)
}

/// The `limit` most visited pages, the most recent first among equals.
fn best(mut pages: Vec<Page>, limit: usize) -> Vec<Page> {
    let order = |a: &Page, b: &Page| b.visits.cmp(&a.visits).then(b.last.cmp(&a.last)).then_with(|| a.url.cmp(&b.url));
    if pages.len() > limit {
        if limit == 0 {
            return Vec::new();
        }
        pages.select_nth_unstable_by(limit - 1, order);
        pages.truncate(limit);
    }
    pages.sort_unstable_by(order);
    pages
}

fn json_file(path: &Path) -> Option<Json> {
    let text = fs::read_to_string(path).ok()?;
    json::parse(text.trim_start_matches('\u{feff}'))
}

/// The profile folders named in `Local State` that exist, with the names the browser shows.
fn chromium_profiles(user_data: &Path) -> Vec<(String, String)> {
    let Some(Json::Object(cache)) =
        json_file(&user_data.join("Local State")).as_ref().and_then(|s| s.get("profile")?.get("info_cache")).cloned()
    else {
        return Vec::new();
    };
    cache
        .into_iter()
        .filter(|(dir, _)| !dir.is_empty() && user_data.join(dir).is_dir())
        .map(|(dir, info)| {
            let name = info.get("name").and_then(Json::as_str).filter(|n| !n.is_empty()).unwrap_or(&dir).to_string();
            (dir, name)
        })
        .collect()
}

/// Adds a Chromium profile with its bookmarks (visits taken from history) and its best history.
fn add_chromium(library: &mut Library, profile: Profile, limit: usize) {
    let index = library.profiles.len();
    let mut bookmarks = Vec::new();
    if let Some(file) = json_file(&profile.dir.join("Bookmarks"))
        && let Some(roots) = file.get("roots")
    {
        for (key, fallback) in
            [("bookmark_bar", "Bookmarks bar"), ("other", "Other bookmarks"), ("synced", "Mobile bookmarks")]
        {
            if let Some(root) = roots.get(key) {
                let name = root.get("name").and_then(Json::as_str).filter(|n| !n.is_empty()).unwrap_or(fallback);
                chromium_folder(root, name, index, 0, &mut bookmarks);
            }
        }
    }
    let history = chromium_history(&profile.dir.join("History"), index).unwrap_or_default();
    if !bookmarks.is_empty() {
        let by_url: HashMap<&str, &Page> = history.iter().map(|page| (page.url.as_str(), page)).collect();
        for bookmark in &mut bookmarks {
            if let Some(page) = by_url.get(bookmark.url.as_str()) {
                bookmark.visits = page.visits;
                bookmark.last = bookmark.last.max(page.last);
            }
        }
    }
    library.profiles.push(profile);
    library.bookmarks.extend(bookmarks);
    library.history.extend(best(history, limit));
}

/// The bookmarks in a Bookmarks JSON folder and its subfolders, in the browser's order.
fn chromium_folder(folder: &Json, path: &str, profile: usize, depth: usize, pages: &mut Vec<Page>) {
    let Some(Json::Array(children)) = folder.get("children") else { return };
    for child in children {
        let name = child.get("name").and_then(Json::as_str).unwrap_or_default();
        match child.get("type").and_then(Json::as_str) {
            Some("url") => {
                let Some(url) = child.get("url").and_then(Json::as_str).filter(|url| wanted(url)) else { continue };
                let used = match child.get("date_last_used") {
                    Some(Json::String(n) | Json::Number(n)) => n.parse().map_or(0, from_chromium),
                    _ => 0,
                };
                pages.push(Page {
                    url: url.to_string(),
                    title: name.to_string(),
                    folder: Some(path.to_string()),
                    visits: 0,
                    last: used,
                    profile,
                });
            }
            Some("folder") if depth < MAX_DEPTH => {
                chromium_folder(child, &format!("{path}/{name}"), profile, depth + 1, pages)
            }
            _ => {}
        }
    }
}

/// Every shown page in a History file, unsorted.
fn chromium_history(path: &Path, profile: usize) -> Result<Vec<Page>, String> {
    let rows = Database::read(path)?.rows("urls", &["url", "title", "visit_count", "last_visit_time", "hidden"])?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let [url, title, count, last, hidden] = <[Value; 5]>::try_from(row).ok()?;
            let url = text(url);
            (number(&hidden) == 0 && wanted(&url)).then(|| Page {
                url,
                title: text(title),
                folder: None,
                visits: visits(&count),
                last: from_chromium(number(&last)),
                profile,
            })
        })
        .collect())
}

/// Firefox's profiles from `profiles.ini` in `base`, each with its bookmarks and best history.
fn firefox(library: &mut Library, base: &Path, program: Option<String>, limit: usize) {
    let Ok(ini) = fs::read_to_string(base.join("profiles.ini")) else { return };
    for (name, path, relative) in ini_profiles(ini.trim_start_matches('\u{feff}')) {
        let dir = if relative { under(base, &path) } else { PathBuf::from(&path) };
        if !dir.is_dir() {
            continue;
        }
        let index = library.profiles.len();
        let launch = program.clone().map(|program| (program, vec!["-P".to_string(), name.clone()]));
        library.profiles.push(Profile { browser: "Firefox", name, dir, launch });
        if let Ok((bookmarks, history)) = places(&library.profiles[index].dir.join("places.sqlite"), index) {
            library.bookmarks.extend(bookmarks);
            library.history.extend(best(history, limit));
        }
    }
}

/// The name, path and whether the path is relative of each `[Profile…]` section of a `profiles.ini`.
fn ini_profiles(ini: &str) -> Vec<(String, String, bool)> {
    let mut profiles = Vec::new();
    let mut current: Option<(Option<String>, Option<String>, bool)> = None;
    let mut finish = |current: Option<(Option<String>, Option<String>, bool)>| {
        if let Some((Some(name), Some(path), relative)) = current {
            profiles.push((name, path, relative));
        }
    };
    for line in ini.lines().map(str::trim) {
        if let Some(section) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            finish(current.take());
            let is_profile = section.get(..7).is_some_and(|s| s.eq_ignore_ascii_case("profile"));
            current = is_profile.then_some((None, None, false));
        } else if let Some((key, value)) = line.split_once('=')
            && let Some((name, path, relative)) = current.as_mut()
        {
            match key.trim() {
                "Name" => *name = Some(value.trim().to_string()),
                "Path" => *path = Some(value.trim().to_string()),
                "IsRelative" => *relative = value.trim() == "1",
                _ => {}
            }
        }
    }
    finish(current);
    profiles
}

/// A row of moz_places.
struct Place {
    url: String,
    title: String,
    visits: u32,
    hidden: bool,
    last: i64,
}

/// A row of moz_bookmarks.
struct Mark {
    kind: i64,
    place: i64,
    title: String,
    guid: String,
}

/// The bookmarks (in tree order) and every shown visited page of a places.sqlite.
fn places(path: &Path, profile: usize) -> Result<(Vec<Page>, Vec<Page>), String> {
    let database = Database::read(path)?;
    let mut places = HashMap::new();
    for row in database.rows("moz_places", &["id", "url", "title", "visit_count", "hidden", "last_visit_date"])? {
        let Ok([id, url, title, count, hidden, last]) = <[Value; 6]>::try_from(row) else { continue };
        let place = Place {
            url: text(url),
            title: text(title),
            visits: visits(&count),
            hidden: number(&hidden) != 0,
            last: from_firefox(number(&last)),
        };
        places.insert(number(&id), place);
    }
    let mut marks = HashMap::new();
    let mut children: HashMap<i64, Vec<(i64, i64)>> = HashMap::new();
    let mut root = None;
    for row in database.rows("moz_bookmarks", &["id", "type", "fk", "parent", "position", "title", "guid"])? {
        let Ok([id, kind, place, parent, position, title, guid]) = <[Value; 7]>::try_from(row) else { continue };
        let (id, parent) = (number(&id), number(&parent));
        let mark = Mark { kind: number(&kind), place: number(&place), title: text(title), guid: text(guid) };
        if mark.guid == "root________" || (root.is_none() && parent == 0 && mark.kind == 2) {
            root = Some(id);
        }
        children.entry(parent).or_default().push((number(&position), id));
        marks.insert(id, mark);
    }
    for list in children.values_mut() {
        list.sort_unstable();
    }
    let mut bookmarks = Vec::new();
    if let Some(root) = root {
        let mut tree = Tree { places: &places, marks: &marks, children: &children, seen: HashSet::new(), profile };
        tree.seen.insert(root);
        for &(_, id) in children.get(&root).map_or(&[][..], Vec::as_slice) {
            let Some(mark) = marks.get(&id).filter(|mark| mark.kind == 2) else { continue };
            let name = match mark.guid.as_str() {
                "menu________" => "Bookmarks Menu",
                "toolbar_____" => "Bookmarks Toolbar",
                "unfiled_____" => "Other Bookmarks",
                "mobile______" => "Mobile Bookmarks",
                // Tags are labels on bookmarks kept elsewhere, not bookmarks of their own.
                "tags________" => continue,
                _ => mark.title.as_str(),
            };
            if tree.seen.insert(id) {
                tree.folder(id, name, 0, &mut bookmarks);
            }
        }
    }
    let history = places
        .into_values()
        .filter(|place| place.visits > 0 && !place.hidden && wanted(&place.url))
        .map(|place| Page {
            url: place.url,
            title: place.title,
            folder: None,
            visits: place.visits,
            last: place.last,
            profile,
        })
        .collect();
    Ok((bookmarks, history))
}

/// Firefox's bookmark tree while it is walked.
struct Tree<'a> {
    places: &'a HashMap<i64, Place>,
    marks: &'a HashMap<i64, Mark>,
    children: &'a HashMap<i64, Vec<(i64, i64)>>,
    /// Bookmarks already reached, so a damaged tree with a loop ends.
    seen: HashSet<i64>,
    profile: usize,
}

impl Tree<'_> {
    fn folder(&mut self, folder: i64, path: &str, depth: usize, pages: &mut Vec<Page>) {
        let Some(children) = self.children.get(&folder) else { return };
        for &(_, id) in children {
            if !self.seen.insert(id) {
                continue;
            }
            let Some(mark) = self.marks.get(&id) else { continue };
            match mark.kind {
                1 => {
                    let Some(place) = self.places.get(&mark.place).filter(|place| wanted(&place.url)) else { continue };
                    let title = if mark.title.is_empty() { &place.title } else { &mark.title };
                    pages.push(Page {
                        url: place.url.clone(),
                        title: title.clone(),
                        folder: Some(path.to_string()),
                        visits: place.visits,
                        last: place.last,
                        profile: self.profile,
                    });
                }
                2 if depth < MAX_DEPTH => self.folder(id, &format!("{path}/{}", mark.title), depth + 1, pages),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh temporary folder, removed when dropped.
    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("mochi-pop-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        /// Writes `contents` at `relative` (forward slashes), creating its folders.
        fn write(&self, relative: &str, contents: &[u8]) -> PathBuf {
            let path = under(&self.0, relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, contents).unwrap();
            path
        }

        fn fixture(&self, name: &str, relative: &str) {
            let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("pop/fixtures").join(name);
            self.write(relative, &fs::read(source).unwrap());
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const CHROME_BOOKMARKS: &str = r#"{
        "checksum": "0",
        "roots": {
            "bookmark_bar": { "name": "Bookmarks bar", "type": "folder", "children": [
                { "type": "url", "name": "Mochi", "url": "https://mochi.example/", "date_last_used": "0" },
                { "type": "folder", "name": "Dev", "children": [
                    { "type": "url", "name": "Rust", "url": "https://doc.rust-lang.org/",
                      "date_last_used": "13340000000000000" },
                    { "type": "url", "name": "Settings", "url": "chrome://settings/" },
                    { "type": "folder", "name": "Deep", "children": [
                        { "type": "url", "name": "Deep link", "url": "https://deep.example/" }
                    ] }
                ] }
            ] },
            "other": { "name": "Other bookmarks", "type": "folder", "children": [
                { "type": "url", "name": "Bookmarklet", "url": "JavaScript:void(0)" },
                { "type": "url", "name": "Other", "url": "https://other.example/" }
            ] },
            "synced": { "name": "", "type": "folder", "children": [
                { "type": "url", "name": "Phone", "url": "https://phone.example/" }
            ] }
        },
        "version": 1
    }"#;

    /// A %LOCALAPPDATA% and %APPDATA% with Chrome (two profiles), a broken Edge, Chromium, Opera and Firefox.
    fn tree(temp: &Temp) -> (PathBuf, PathBuf) {
        let local = temp.0.join("Local");
        let roaming = temp.0.join("Roaming");
        temp.write(
            "Local/Google/Chrome/User Data/Local State",
            br#"{"profile":{"info_cache":{"Default":{"name":"Person 1"},"Profile 1":{"name":"Work"},
                "Profile 9":{"name":"Gone"}}}}"#,
        );
        temp.write("Local/Google/Chrome/User Data/Default/Bookmarks", CHROME_BOOKMARKS.as_bytes());
        temp.fixture("chrome-history.sqlite", "Local/Google/Chrome/User Data/Default/History");
        temp.write("Local/Google/Chrome/User Data/Profile 1/Bookmarks", b"not json");
        temp.write("Local/Google/Chrome/User Data/Profile 1/History", b"not a database either");
        temp.write("Local/Microsoft/Edge/User Data/Local State", b"{\"profile\":");
        temp.write("Local/Microsoft/Edge/User Data/Default/Bookmarks", CHROME_BOOKMARKS.as_bytes());
        temp.write("Local/Chromium/Application/chrome.exe", b"");
        temp.write(
            "Local/Chromium/User Data/Local State",
            "\u{feff}{\"profile\":{\"info_cache\":{\"Default\":{}}}}".as_bytes(),
        );
        fs::create_dir_all(local.join("Chromium/User Data/Default")).unwrap();
        temp.write(
            "Roaming/Opera Software/Opera Stable/Bookmarks",
            br#"{"roots":{"bookmark_bar":{"name":"Bookmarks bar","children":[
                {"type":"url","name":"Opera page","url":"https://opera.example/"}]}}}"#,
        );
        let elsewhere = temp.0.join("Elsewhere profile");
        fs::create_dir_all(&elsewhere).unwrap();
        let ini = format!(
            "[Install308046B0AF4A39CB]\r\nDefault=Profiles/abc.default-release\r\n\r\n\
             [Profile1]\r\nName=default\r\nIsRelative=1\r\nPath=Profiles/xyz.default\r\n\r\n\
             [Profile0]\r\nName=default-release\r\nIsRelative=1\r\nPath=Profiles/abc.default-release\r\nDefault=1\r\n\r\n\
             [Profile2]\r\nName=Elsewhere\r\nIsRelative=0\r\nPath={}\r\n\r\n\
             [Profile3]\r\nName=Missing\r\nIsRelative=1\r\nPath=Profiles/missing\r\n\r\n\
             [General]\r\nStartWithLastProfile=1\r\nVersion=2\r\n",
            elsewhere.display()
        );
        temp.write("Roaming/Mozilla/Firefox/profiles.ini", ini.as_bytes());
        fs::create_dir_all(roaming.join("Mozilla/Firefox/Profiles/xyz.default")).unwrap();
        temp.fixture("firefox-places.sqlite", "Roaming/Mozilla/Firefox/Profiles/abc.default-release/places.sqlite");
        temp.fixture(
            "firefox-places.sqlite-wal",
            "Roaming/Mozilla/Firefox/Profiles/abc.default-release/places.sqlite-wal",
        );
        (local, roaming)
    }

    fn exe_of(name: &str) -> Option<String> {
        match name {
            "chrome.exe" => Some("C:\\Chrome\\chrome.exe".into()),
            "firefox.exe" => Some("C:\\Firefox\\firefox.exe".into()),
            _ => None,
        }
    }

    fn summary(pages: &[Page], profile: usize) -> Vec<(&str, &str, Option<&str>, u32, i64)> {
        pages
            .iter()
            .filter(|page| page.profile == profile)
            .map(|page| (page.url.as_str(), page.title.as_str(), page.folder.as_deref(), page.visits, page.last))
            .collect()
    }

    #[test]
    fn finds_profiles_with_their_launch_commands() {
        let temp = Temp::new("profiles");
        let (local, roaming) = tree(&temp);
        let library = read(&local, &roaming, &exe_of, 5);
        let profiles: Vec<_> =
            library.profiles.iter().map(|p| (p.browser, p.name.as_str(), p.dir.clone(), p.launch.clone())).collect();
        let args = |args: &[&str]| args.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        let chrome =
            |dir: &str| Some(("C:\\Chrome\\chrome.exe".to_string(), args(&[&format!("--profile-directory={dir}")])));
        let firefox = |name: &str| Some(("C:\\Firefox\\firefox.exe".to_string(), args(&["-P", name])));
        let chromium = local.join("Chromium").join("Application").join("chrome.exe").to_string_lossy().into_owned();
        assert_eq!(
            profiles,
            [
                ("Chrome", "Person 1", local.join("Google/Chrome/User Data/Default"), chrome("Default")),
                ("Chrome", "Work", local.join("Google/Chrome/User Data/Profile 1"), chrome("Profile 1")),
                (
                    "Chromium",
                    "Default",
                    local.join("Chromium/User Data/Default"),
                    Some((chromium, args(&["--profile-directory=Default"])))
                ),
                ("Opera", "Default", roaming.join("Opera Software/Opera Stable"), None),
                ("Firefox", "default", roaming.join("Mozilla/Firefox/Profiles/xyz.default"), firefox("default")),
                (
                    "Firefox",
                    "default-release",
                    roaming.join("Mozilla/Firefox/Profiles/abc.default-release"),
                    firefox("default-release")
                ),
                ("Firefox", "Elsewhere", temp.0.join("Elsewhere profile"), firefox("Elsewhere")),
            ]
        );
    }

    #[test]
    fn reads_chromium_bookmarks_with_folders_and_history_visits() {
        let temp = Temp::new("chromium");
        let (local, roaming) = tree(&temp);
        let library = read(&local, &roaming, &exe_of, 5);
        assert_eq!(
            summary(&library.bookmarks, 0),
            [
                ("https://mochi.example/", "Mochi", Some("Bookmarks bar"), 1000, 1_700_000_001),
                ("https://doc.rust-lang.org/", "Rust", Some("Bookmarks bar/Dev"), 0, 13_340_000_000 - FROM_1601),
                ("https://deep.example/", "Deep link", Some("Bookmarks bar/Dev/Deep"), 0, 0),
                ("https://other.example/", "Other", Some("Other bookmarks"), 0, 0),
                ("https://phone.example/", "Phone", Some("Mobile bookmarks"), 0, 0),
            ]
        );
        assert_eq!(
            summary(&library.bookmarks, 3),
            [("https://opera.example/", "Opera page", Some("Bookmarks bar"), 0, 0)]
        );
        assert_eq!(library.bookmarks.iter().filter(|page| page.profile == 1).count(), 0);
    }

    #[test]
    fn keeps_the_most_visited_history_skipping_hidden_and_internal_pages() {
        let temp = Temp::new("history");
        let (local, roaming) = tree(&temp);
        let library = read(&local, &roaming, &exe_of, 5);
        assert_eq!(
            summary(&library.history, 0),
            [
                ("https://mochi.example/", "Mochi \u{2014} \u{9905} \u{1f361}", None, 1000, 1_700_000_001),
                ("https://newer.example/", "Newer tie", None, 500, 1_700_005_000),
                ("https://older.example/", "Older tie", None, 500, 1_700_000_008),
                ("https://site89.example/page/2999", "Page 2999", None, 49, 1_700_002_999),
                ("https://site39.example/page/2949", "Page 2949", None, 49, 1_700_002_949),
            ]
        );
        assert!(library.history.iter().all(|page| page.profile == 0 || page.profile == 5));
        assert_eq!(read(&local, &roaming, &exe_of, 0).history, []);
    }

    #[test]
    fn reads_firefox_bookmarks_and_history_including_the_log() {
        let temp = Temp::new("firefox");
        let (local, roaming) = tree(&temp);
        let library = read(&local, &roaming, &exe_of, 3);
        assert_eq!(
            summary(&library.bookmarks, 5),
            [
                ("https://mochi.example/", "Mochi on the toolbar", Some("Bookmarks Toolbar"), 31, 1_700_000_001),
                ("https://doc.rust-lang.org/", "Rust docs", Some("Bookmarks Toolbar/Dev"), 20, 1_700_000_002),
                ("https://deep.example/", "Deep page", Some("Bookmarks Toolbar/Dev/Deep"), 0, 0),
                ("https://wal101.example/", "Added in WAL", Some("Bookmarks Toolbar/Dev"), 2, 1_700_000_101),
                ("https://unfiled.example/", "Unfiled one", Some("Other Bookmarks"), 1, 1_700_000_005),
            ]
        );
        assert_eq!(
            summary(&library.history, 5),
            [
                ("https://mochi.example/", "Mochi (updated in WAL)", None, 31, 1_700_000_001),
                ("https://doc.rust-lang.org/", "Rust Documentation", None, 20, 1_700_000_002),
                ("https://ff97.example/", "Firefox page 97", None, 6, 1_700_000_097),
            ]
        );
    }

    #[test]
    fn reads_nothing_from_empty_folders() {
        let temp = Temp::new("empty");
        let library = read(&temp.0.join("Local"), &temp.0.join("Roaming"), &exe_of, 5);
        assert!(library.profiles.is_empty() && library.bookmarks.is_empty() && library.history.is_empty());
    }

    #[test]
    fn skips_internal_addresses() {
        for url in ["chrome://settings", "EDGE://flags", "about:blank", "place:sort=8", "javascript:x", "data:,", ""] {
            assert!(!wanted(url), "{url}");
        }
        for url in ["https://example.com/", "file:///C:/x.txt", "ftp://host/", "chromebook.example", "dätä:x"] {
            assert!(wanted(url), "{url}");
        }
    }

    #[test]
    fn reads_profiles_ini_sections() {
        let ini = "[General]\nName=not a profile\n[Profile0]\nName=a\nPath=C:\\a\n[profile1]\nIsRelative=1\nPath=b\nName=b\n[Profile2]\nName=no path\n";
        assert_eq!(ini_profiles(ini), [("a".into(), "C:\\a".into(), false), ("b".into(), "b".into(), true)]);
    }
}
