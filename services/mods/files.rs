//! Where Mods live and what Mochi keeps about them: the Mods folder, what the user agreed to (`mods.toml`), and for each
//! Bit with a Mod its log and how it is doing, which Tune reads.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use mochi_core::json::{self, Json};
use mochi_core::mods::{self, Approvals, Manifest, Terms};
use mochi_windows::{fence, process};

use crate::store::{state_dir, write_atomically};

/// The most a log takes; what comes after is dropped until the Bit's Mod starts anew.
const MAX_LOG: usize = 256 * 1024;
/// What the name of every Mod's container starts with.
const CONTAINER: &str = "MochiShell.Mod.";

/// `%APPDATA%\MochiShell\mods`, created if missing.
pub(super) fn mods_dir() -> io::Result<PathBuf> {
    let base =
        std::env::var_os("APPDATA").ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "APPDATA is not set"))?;
    let dir = PathBuf::from(base).join("MochiShell").join("mods");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// The folder Mods are put in.
pub fn folder() -> io::Result<PathBuf> {
    mods_dir()
}

pub(super) fn approvals(state: &Path) -> PathBuf {
    state.join("mods.toml")
}

/// The container of the Mod `name`.
pub(super) fn container(name: &str) -> String {
    format!("{CONTAINER}{name}")
}

/// The Mods with a container, by the folders Windows keeps for them in `packages`: also Mods whose own folder is gone.
fn contained(packages: &Path) -> Vec<String> {
    let entries = fs::read_dir(packages).into_iter().flatten().flatten();
    let folders = entries.filter_map(|entry| entry.file_name().to_str().map(str::to_lowercase));
    let names = folders.filter_map(|folder| folder.strip_prefix(&CONTAINER.to_lowercase()).map(String::from));
    names.filter(|name| mods::valid_name(name)).collect()
}

pub(super) fn manifest(mods: &Path, name: &str) -> Result<Manifest, String> {
    if !mods::valid_name(name) {
        return Err(format!("\"{name}\" cannot name a Mod; use a-z, 0-9 and -"));
    }
    match fs::read_to_string(mods.join(name).join("mod.toml")) {
        Ok(text) => Manifest::parse(&text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Err(format!("There is no Mod \"{name}\" in {}", mods.display()))
        }
        Err(error) => Err(format!("mod.toml could not be read: {error}")),
    }
}

/// What the user agreed to. A file that cannot be read allows nothing.
pub(super) fn read_approvals(state: &Path) -> Approvals {
    fs::read_to_string(approvals(state)).map(|text| Approvals::parse(&text)).unwrap_or_default()
}

/// The Mod's terms while the user agrees to exactly them.
pub(super) fn terms(mods: &Path, state: &Path, name: &str) -> Option<Terms> {
    let terms = manifest(mods, name).ok()?.terms;
    read_approvals(state).allows(name, &terms).then_some(terms)
}

/// A Mod in the Mods folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    /// Or what is wrong with it.
    pub manifest: Result<Manifest, String>,
    /// What the user agreed to, which may no longer be what it asks for.
    pub agreed: Option<Terms>,
}

impl Found {
    pub fn allowed(&self) -> bool {
        self.manifest.as_ref().is_ok_and(|manifest| self.agreed.as_ref() == Some(&manifest.terms))
    }
}

/// Every Mod in the Mods folder, by name. Does not create the folder.
pub fn find() -> Vec<Found> {
    let Some(base) = std::env::var_os("APPDATA") else { return Vec::new() };
    let state = state_dir().map(|state| read_approvals(&state)).unwrap_or_default();
    find_in(&PathBuf::from(base).join("MochiShell").join("mods"), &state)
}

fn find_in(mods: &Path, approvals: &Approvals) -> Vec<Found> {
    let entries = fs::read_dir(mods).into_iter().flatten().flatten();
    let mut names: Vec<String> = entries
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let found = names.into_iter().map(|name| Found {
        manifest: manifest(mods, &name),
        agreed: approvals.of(&name).cloned(),
        name,
    });
    found.collect()
}

/// Lets a Mod do what `terms` says, exactly as the user saw them. A running shell starts it at once.
pub fn allow(name: &str, terms: &Terms) -> io::Result<()> {
    change(|approvals| approvals.allow(name, terms))
}

/// Switches a Mod off. A running shell stops it at once.
pub fn refuse(name: &str) -> io::Result<()> {
    change(|approvals| approvals.refuse(name))
}

fn change(edit: impl FnOnce(&mut Approvals)) -> io::Result<()> {
    let state = state_dir()?;
    let mut all = read_approvals(&state);
    edit(&mut all);
    write_atomically(&approvals(&state), all.to_text().as_bytes())
}

/// How the Mod of one Bit is doing in the running shell.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub bit: String,
    /// The Mod's name.
    pub name: String,
    /// `starting`, `running`, `waiting`, `missing`, `again` or `off`.
    pub status: String,
    pub why: String,
    /// Memory it uses, in bytes, while it runs.
    pub memory: Option<u64>,
}

/// The folder of logs and reports in Mochi's state folder.
fn reports_dir(state: &Path) -> PathBuf {
    state.join("mods")
}

/// The folder of the reports and logs, created if missing.
pub fn reports_folder() -> io::Result<PathBuf> {
    let dir = reports_dir(&state_dir()?);
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// A Bit's id as a file name: it can hold any character TOML can.
fn file_name(bit: &str) -> String {
    let mut out = String::new();
    for byte in bit.bytes() {
        if byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("_{byte:02x}"));
        }
    }
    out
}

/// The log of the Mod of one Bit.
pub fn log_file(bit: &str) -> io::Result<PathBuf> {
    Ok(reports_dir(&state_dir()?).join(format!("{}.log", file_name(bit))))
}

pub(super) fn write_report(state: &Path, bit: &str, name: &str, status: &str, why: &str, pid: Option<u32>) {
    let number = |n: u64| Json::Number(n.to_string());
    let process =
        |pid: u32| Json::Array(vec![number(pid.into()), number(process::start_time(pid).unwrap_or_default())]);
    let words = [("bit", bit), ("name", name), ("status", status), ("why", why)];
    let mut fields: Vec<(String, Json)> =
        words.map(|(key, text)| (key.to_string(), Json::String(text.to_string()))).into();
    // The shell's own process says whether a report outlived it.
    fields.push(("shell".into(), process(std::process::id())));
    fields.extend(pid.map(|pid| ("process".to_string(), process(pid))));
    let dir = reports_dir(state);
    let file = report_file(state, bit);
    let text = Json::Object(fields).to_string();
    let written = fs::create_dir_all(&dir).and_then(|()| write_atomically(&file, text.as_bytes()));
    if let Err(error) = written {
        eprintln!("mochi: cannot write {}: {error}", file.display());
    }
}

pub(super) fn forget_report(state: &Path, bit: &str) {
    let _ = fs::remove_file(report_file(state, bit));
}

fn report_file(state: &Path, bit: &str) -> PathBuf {
    reports_dir(state).join(format!("{}.json", file_name(bit)))
}

/// How the running shell's Mods are doing; none when it does not run.
pub fn reports() -> Vec<Report> {
    state_dir().map(|state| reports_in(&state)).unwrap_or_default()
}

pub(super) fn reports_in(state: &Path) -> Vec<Report> {
    let entries = fs::read_dir(reports_dir(state)).into_iter().flatten().flatten();
    let files = entries.map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|e| e == "json"));
    let mut out: Vec<Report> = files.filter_map(|path| read_report(&fs::read_to_string(path).ok()?)).collect();
    out.sort_by(|a, b| a.bit.cmp(&b.bit));
    out
}

fn read_report(text: &str) -> Option<Report> {
    let report = json::parse(text)?;
    let word = |key: &str| Some(report.get(key)?.as_str()?.to_string());
    let running = |key: &str| {
        // Start times are too large for a floating-point number.
        let [Json::Number(pid), Json::Number(started)] = report.get(key)?.items() else { return None };
        let pid = pid.parse().ok()?;
        process::is_running(pid, started.parse().ok()?).then_some(pid)
    };
    running("shell")?;
    let memory = running("process").and_then(|pid| process::usage_of_pid(pid).ok()).map(|usage| usage.private_bytes);
    Some(Report { bit: word("bit")?, name: word("name")?, status: word("status")?, why: word("why")?, memory })
}

/// Removes every Mod's container with its data folder, for uninstalling without a trace.
pub fn remove_containers() {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else { return };
    for name in contained(&PathBuf::from(local).join("Packages")) {
        if let Err(error) = fence::forget(&container(&name)) {
            eprintln!("mochi: cannot remove the data of the Mod {name}: {error}");
        }
    }
}

/// What a Mod writes to standard error, and what Mochi has to say about it.
pub(super) struct Log {
    file: Option<File>,
    left: usize,
}

impl Log {
    /// Starts the Bit's log over.
    pub fn open(state: &Path, bit: &str) -> Arc<Mutex<Self>> {
        let dir = reports_dir(state);
        let path = dir.join(format!("{}.log", file_name(bit)));
        let file = fs::create_dir_all(&dir).and_then(|()| File::create(&path));
        let file = file.inspect_err(|error| eprintln!("mochi: cannot write {}: {error}", path.display())).ok();
        Arc::new(Mutex::new(Self { file, left: MAX_LOG }))
    }

    pub fn write(&mut self, bytes: &[u8]) {
        let Some(file) = &mut self.file else { return };
        let bytes = &bytes[..bytes.len().min(self.left)];
        self.left -= bytes.len();
        let _ = file.write_all(bytes);
        if self.left == 0 {
            let _ = file.write_all(b"\n[mochi] The log is full.\n");
            self.file = None;
        }
    }

    /// A line of Mochi's own.
    pub fn note(&mut self, text: &str) {
        self.write(format!("[mochi] {text}\n").as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_mods_and_says_what_is_wrong_with_them() {
        let dir = std::env::temp_dir().join(format!("mochi-mods-found-{}", std::process::id()));
        for name in ["good", "broken", "Bad Name"] {
            fs::create_dir_all(dir.join(name)).unwrap();
        }
        fs::write(dir.join("good\\mod.toml"), "protocol = 1\ntitle = \"G\"\nprogram = \"g.exe\"\n").unwrap();
        fs::write(dir.join("broken\\mod.toml"), "protocol = 1\ntitle = \"B\"\n").unwrap();
        fs::write(dir.join("readme.txt"), "").unwrap();
        let mut approvals = Approvals::default();
        let found = find_in(&dir, &approvals);
        assert_eq!(found.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Bad Name", "broken", "good"]);
        assert!(found[0].manifest.is_err() && found[1].manifest.as_ref().unwrap_err().contains("program"));
        assert!(!found[2].allowed());
        approvals.allow("good", &found[2].manifest.as_ref().unwrap().terms);
        assert!(find_in(&dir, &approvals)[2].allowed());
        // It asks for more than was agreed to.
        fs::write(
            dir.join("good\\mod.toml"),
            "protocol = 1\ntitle = \"G\"\nprogram = \"g.exe\"\n[permissions]\ninternet = true\n",
        )
        .unwrap();
        let changed = &find_in(&dir, &approvals)[2];
        assert!(!changed.allowed() && changed.agreed.is_some());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_example_mods_can_be_switched_on() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(r"..\examples\mods");
        let found = find_in(&dir, &Approvals::default());
        assert_eq!(found.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["builds", "tally", "words"]);
        for example in found {
            let manifest = example.manifest.unwrap_or_else(|error| panic!("{}: {error}", example.name));
            assert!(!manifest.description.is_empty(), "{}", example.name);
        }
    }

    #[test]
    fn finds_the_data_of_mods_that_are_gone() {
        let packages = std::env::temp_dir().join(format!("mochi-mods-packages-{}", std::process::id()));
        for folder in ["mochishell.mod.tally", "MochiShell.Mod.my-2", "MochiShell.Identity_x", "mochishell.mod.", "a"] {
            fs::create_dir_all(packages.join(folder)).unwrap();
        }
        let mut found = contained(&packages);
        found.sort();
        assert_eq!(found, ["my-2", "tally"]);
        fs::remove_dir_all(&packages).unwrap();
        assert!(contained(&packages).is_empty());
    }

    #[test]
    fn reports_last_as_long_as_the_shell() {
        let state = std::env::temp_dir().join(format!("mochi-mods-report-{}", std::process::id()));
        write_report(&state, "My Bit/ä", "good", "off", "it said \"no\"\n", None);
        write_report(&state, "b", "good", "running", "", Some(std::process::id()));
        let found = reports_in(&state);
        assert_eq!((found[0].bit.as_str(), found[0].why.as_str()), ("My Bit/ä", "it said \"no\"\n"));
        assert!(found[0].memory.is_none() && found[1].memory.is_some_and(|bytes| bytes > 0), "{found:?}");
        forget_report(&state, "b");
        assert_eq!(reports_in(&state).len(), 1);
        // One left by a shell that is gone counts for nothing.
        let file = report_file(&state, "My Bit/ä");
        let text = fs::read_to_string(&file).unwrap();
        let (before, after) = text.split_once("\"shell\":[").unwrap();
        let (_, after) = after.split_once(']').unwrap();
        fs::write(&file, format!("{before}\"shell\":[4294967295,0]{after}")).unwrap();
        assert!(reports_in(&state).is_empty());
        fs::remove_dir_all(&state).unwrap();
    }
}
