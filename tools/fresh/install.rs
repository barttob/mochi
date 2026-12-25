//! The per-user installer and uninstaller: no administrator rights, everything under the user's own folders and
//! HKEY_CURRENT_USER.

use std::fs;
use std::io::{self, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Duration;

use mochi_core::command::Invocation;
use mochi_core::config::TEMPLATE;
use mochi_core::poke::Request;
use mochi_windows::{process, registry, shortcut};

use crate::identity::{self, Outcome};
use crate::{DETACHED_PROCESS, VERSION};

const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\MochiShell";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "MochiShell";
const EXE: &str = "mochi.exe";
/// Where a running `mochi.exe` moves while an update replaces it.
const OLD_EXE: &str = "mochi.exe.old";
const SHELL_LINK: &str = "Mochi Shell.lnk";
const TUNE_LINK: &str = "Mochi Tune.lnk";
/// The only folder the uninstaller removes as a whole ends like this.
const DIR_ENDING: &str = r"\Programs\MochiShell";

const QUIT_TIMEOUT: Duration = Duration::from_secs(10);
/// A Windows process creation flag: no console window.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Where `install` puts things; tests aim it at a temp folder and a test registry key.
struct Places {
    /// The program folder, holding `mochi.exe`.
    dir: PathBuf,
    /// The Start menu Programs folder the shortcuts go in.
    programs: PathBuf,
    uninstall_key: String,
    run_key: String,
}

impl Places {
    fn real() -> Result<Self, String> {
        let programs = shortcut::programs_folder().map_err(|e| format!("cannot find the Start menu: {e}"))?;
        Ok(Self { dir: install_dir()?, programs, uninstall_key: UNINSTALL_KEY.into(), run_key: RUN_KEY.into() })
    }

    fn exe(&self) -> PathBuf {
        self.dir.join(EXE)
    }

    fn links(&self) -> [PathBuf; 2] {
        [self.programs.join(SHELL_LINK), self.programs.join(TUNE_LINK)]
    }
}

/// `%LOCALAPPDATA%\Programs\MochiShell`.
pub fn install_dir() -> Result<PathBuf, String> {
    let local = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is not set")?;
    Ok(PathBuf::from(local).join("Programs").join("MochiShell"))
}

/// The installed `mochi.exe`, when Mochi is installed.
pub fn installed_exe() -> Option<PathBuf> {
    install_dir().ok().map(|dir| dir.join(EXE)).filter(|exe| exe.is_file())
}

/// Whether this process runs from the installed copy.
pub fn running_installed() -> bool {
    match (std::env::current_exe(), installed_exe()) {
        (Ok(current), Some(installed)) => same_file(&current, &installed),
        _ => false,
    }
}

/// What `install` did.
#[derive(Debug)]
pub struct Installed {
    pub exe: PathBuf,
    /// Whether the identity package (which Pings needs to read notifications) is in place for the program folder;
    /// a failure here never fails the install.
    pub identity: Result<Outcome, String>,
}

/// Installs (or updates) from this running executable: quits a running shell, copies `mochi.exe`, adds the Start
/// menu shortcuts and the Apps entry, sets start at sign-in, writes a commented mochi.toml when there is none, and
/// registers this build's signed identity package for the program folder (an update keeps the one already there).
pub fn install(start_at_sign_in: bool) -> Result<Installed, String> {
    let places = Places::real()?;
    let current = std::env::current_exe().map_err(|e| format!("cannot find this program: {e}"))?;
    let copy = !same_file(&current, &places.exe());
    if quit_shell() && copy {
        wait_until_closed(&places.exe())?;
    }
    let exe = if copy { copy_exe(&current, &places.dir)? } else { places.exe() };
    register(&places, &exe, start_at_sign_in)?;
    let appdata = std::env::var_os("APPDATA").ok_or("APPDATA is not set")?;
    let config = PathBuf::from(appdata).join("MochiShell").join("mochi.toml");
    create_config(&config).map_err(|e| format!("cannot create {}: {e}", config.display()))?;
    Ok(Installed { exe, identity: identity::register_signed(&places.dir) })
}

/// Writes mochi.toml with every option described and switched off, unless there is one already.
pub fn create_config(path: &Path) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    match fs::File::create_new(path) {
        Ok(mut file) => file.write_all(TEMPLATE.as_bytes()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

/// Quits a running shell and removes everything `install` added, the identity package last; with `keep_data` false
/// also the settings (`%APPDATA%\MochiShell`) and state (`%LOCALAPPDATA%\MochiShell`). The program folder goes once
/// this process has ended.
pub fn uninstall(keep_data: bool) -> Result<(), String> {
    let places = Places::real()?;
    let exe = places.exe();
    // Mods run until the shell has ended, and a running program cannot be deleted. This process does not count, though
    // the Apps entry starts it from the installed copy.
    quit_shell();
    wait_until_closed(&exe)?;
    mochi_services::remove_claude_status_line(&exe);
    if !keep_data {
        mochi_services::mods::remove_containers();
        let appdata = std::env::var_os("APPDATA").ok_or("APPDATA is not set")?;
        let local = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is not set")?;
        for dir in data_dirs(Path::new(&appdata), Path::new(&local)) {
            remove_dir(&dir).map_err(|e| format!("cannot remove {}: {e}", dir.display()))?;
        }
    }
    // After everything that can fail because a file is in use, so that Windows' Apps list can try again.
    unregister(&places)?;
    if places.dir.exists() {
        remove_later(&places.dir)?;
    }
    // Last, and after the folder's removal has started: Windows may end the package's processes, this one included
    // when it runs from the program folder.
    identity::remove_for(&places.dir)
        .map(drop)
        .map_err(|e| format!("Mochi is removed, but its identity package is still registered: {e}"))
}

pub fn start_at_sign_in() -> bool {
    let value = registry::get_string(RUN_KEY, RUN_VALUE);
    match (value, installed_exe()) {
        (Some(value), Some(exe)) => runs(&value, &exe),
        _ => false,
    }
}

pub fn set_start_at_sign_in(on: bool) -> Result<(), String> {
    let exe = match installed_exe() {
        Some(exe) => exe,
        None if on => return Err("Mochi is not installed".into()),
        None => install_dir()?.join(EXE),
    };
    set_run(RUN_KEY, &exe, on)
}

/// Starts the installed shell, detached.
pub fn launch_shell() -> Result<(), String> {
    let exe = installed_exe().ok_or("Mochi is not installed")?;
    let mut command = Command::new(&exe);
    if let Some(dir) = exe.parent() {
        command.current_dir(dir);
    }
    command
        .creation_flags(DETACHED_PROCESS)
        .spawn()
        .map(drop)
        .map_err(|e| format!("cannot start {}: {e}", exe.display()))
}

/// Asks a running shell to quit; false when none answered.
pub(crate) fn quit_shell() -> bool {
    mochi_services::ask(&Request::Run(Invocation::new("mochi.quit"))).is_ok()
}

/// Waits until no other process runs `exe`: the shell, or Tune, which only the user closes.
pub(crate) fn wait_until_closed(exe: &Path) -> Result<(), String> {
    if process::wait_for_exit_of(exe, QUIT_TIMEOUT) {
        Ok(())
    } else {
        Err("Mochi is still running; close it and Tune, then try again".into())
    }
}

/// Removes a `mochi.exe.old` left in the install folder by an update made while Mochi ran; errors are ignored.
pub fn tidy() {
    if let Ok(dir) = install_dir() {
        tidy_in(&dir);
    }
}

fn tidy_in(dir: &Path) {
    let _ = fs::remove_file(dir.join(OLD_EXE));
}

/// Copies `from` to `dir\mochi.exe` through a temporary file, so a failed copy leaves the old one whole. A running
/// `mochi.exe` cannot be replaced but can be renamed: it moves aside to `mochi.exe.old`, which `tidy` removes later.
fn copy_exe(from: &Path, dir: &Path) -> Result<PathBuf, String> {
    tidy_in(dir);
    let to = dir.join(EXE);
    let old = dir.join(OLD_EXE);
    let temporary = dir.join("mochi.exe.new");
    let copy = || -> io::Result<()> {
        fs::create_dir_all(dir)?;
        fs::copy(from, &temporary)?;
        if fs::rename(&temporary, &to).is_ok() {
            return Ok(());
        }
        fs::rename(&to, &old)?;
        fs::rename(&temporary, &to).inspect_err(|_| {
            let _ = fs::rename(&old, &to);
        })
    };
    copy().map_err(|e| {
        let _ = fs::remove_file(&temporary);
        format!("cannot copy Mochi to {}: {e}", to.display())
    })?;
    Ok(to)
}

/// The Apps entry, the Start menu shortcuts and start at sign-in for `exe`.
fn register(places: &Places, exe: &Path, start_at_sign_in: bool) -> Result<(), String> {
    let size_kb = fs::metadata(exe).map_or(0, |m| m.len().div_ceil(1024));
    let (strings, dwords) = uninstall_entry(exe, &places.dir, u32::try_from(size_kb).unwrap_or(u32::MAX));
    let failed = |e: mochi_windows::Error| format!("cannot write the Apps entry: {e}");
    for (name, value) in &strings {
        registry::set_string(&places.uninstall_key, name, value).map_err(failed)?;
    }
    for (name, value) in dwords {
        registry::set_dword(&places.uninstall_key, name, value).map_err(failed)?;
    }
    fs::create_dir_all(&places.programs).map_err(|e| format!("cannot make {}: {e}", places.programs.display()))?;
    let [shell_link, tune_link] = places.links();
    for (link, arguments, description) in
        [(shell_link, "", "The Mochi desktop shell"), (tune_link, "tune", "Mochi's settings")]
    {
        shortcut::create(&link, exe, arguments, description)
            .map_err(|e| format!("cannot make the shortcut {}: {e}", link.display()))?;
    }
    set_run(&places.run_key, exe, start_at_sign_in)
}

/// Removes exactly what `register` added.
fn unregister(places: &Places) -> Result<(), String> {
    registry::delete_value(&places.run_key, RUN_VALUE).map_err(|e| format!("cannot remove start at sign-in: {e}"))?;
    registry::delete_tree(&places.uninstall_key).map_err(|e| format!("cannot remove the Apps entry: {e}"))?;
    for link in places.links() {
        match fs::remove_file(&link) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                return Err(format!("cannot remove {}: {e}", link.display()));
            }
            _ => {}
        }
    }
    Ok(())
}

fn set_run(run_key: &str, exe: &Path, on: bool) -> Result<(), String> {
    let result = if on {
        registry::set_string(run_key, RUN_VALUE, &quoted(exe))
    } else {
        registry::delete_value(run_key, RUN_VALUE)
    };
    result.map_err(|e| format!("cannot change start at sign-in: {e}"))
}

/// Registry values by name.
type Named<T, const N: usize> = [(&'static str, T); N];

/// The Apps entry's string and number values.
fn uninstall_entry(exe: &Path, dir: &Path, size_kb: u32) -> (Named<String, 7>, Named<u32, 3>) {
    let strings = [
        ("DisplayName", "Mochi Shell".to_string()),
        ("DisplayVersion", VERSION.to_string()),
        ("Publisher", "Mochi".to_string()),
        ("InstallLocation", dir.display().to_string()),
        ("DisplayIcon", exe.display().to_string()),
        ("UninstallString", format!("{} uninstall", quoted(exe))),
        ("URLInfoAbout", "https://github.com/barttob/mochi".to_string()),
    ];
    (strings, [("NoModify", 1), ("NoRepair", 1), ("EstimatedSize", size_kb)])
}

fn quoted(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

/// Whether a Run value starts `exe` (with or without quotes, any case).
fn runs(value: &str, exe: &Path) -> bool {
    let value = value.trim();
    let path = value.strip_prefix('"').and_then(|v| v.split_once('"')).map_or(value, |(path, _)| path);
    path.eq_ignore_ascii_case(&exe.display().to_string())
}

/// Whether two paths name the same file, by their full paths compared without case.
fn same_file(a: &Path, b: &Path) -> bool {
    let full = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf()).display().to_string().to_lowercase();
    full(a) == full(b)
}

/// The settings and state folders, and the colour scheme Tune gave Windows Terminal, which the uninstaller removes
/// unless asked to keep them.
fn data_dirs(appdata: &Path, local_appdata: &Path) -> [PathBuf; 3] {
    [
        appdata.join("MochiShell"),
        local_appdata.join("MochiShell"),
        local_appdata.join(r"Microsoft\Windows Terminal\Fragments\MochiShell"),
    ]
}

fn remove_dir(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// The `cmd` line that removes the program folder after about 2 s, trying once more a little later; only for a
/// folder ending in `\Programs\MochiShell`.
fn removal_line(dir: &Path) -> Result<String, String> {
    let text = dir.to_str().ok_or("the program folder's name is not plain text")?;
    let ends_right = text.len() > DIR_ENDING.len()
        && text.is_char_boundary(text.len() - DIR_ENDING.len())
        && text[text.len() - DIR_ENDING.len()..].eq_ignore_ascii_case(DIR_ENDING);
    if !dir.is_absolute() || !ends_right || text.contains(['"', '%', '\r', '\n']) {
        return Err(format!("will not remove {text}: it is not Mochi's program folder"));
    }
    let wait = |n| format!("ping -n {n} 127.0.0.1 >nul");
    Ok(format!("{} & rd /s /q \"{text}\" & if exist \"{text}\" ({} & rd /s /q \"{text}\")", wait(3), wait(6)))
}

/// Starts a hidden `cmd` that removes the program folder once this process has ended.
fn remove_later(dir: &Path) -> Result<Child, String> {
    let line = removal_line(dir)?;
    let system = std::env::var_os("SystemRoot").ok_or("SystemRoot is not set")?;
    Command::new(Path::new(&system).join("System32").join("cmd.exe"))
        .args(["/d", "/s", "/c"])
        .raw_arg(format!("\"{line}\""))
        .current_dir(std::env::temp_dir())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("cannot start removing {}: {e}", dir.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_KEY: &str = r"Software\MochiShellTest";

    fn temp_folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("mochi-fresh-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn describes_the_apps_entry() {
        let dir = Path::new(r"C:\Users\a\AppData\Local\Programs\MochiShell");
        let exe = dir.join(EXE);
        let (strings, dwords) = uninstall_entry(&exe, dir, 4321);
        let get = |name| strings.iter().find(|(n, _)| *n == name).map(|(_, v)| v.as_str());
        assert_eq!(get("DisplayName"), Some("Mochi Shell"));
        assert_eq!(get("DisplayVersion"), Some(VERSION));
        assert_eq!(get("InstallLocation"), Some(r"C:\Users\a\AppData\Local\Programs\MochiShell"));
        assert_eq!(
            get("UninstallString"),
            Some(r#""C:\Users\a\AppData\Local\Programs\MochiShell\mochi.exe" uninstall"#)
        );
        assert_eq!(dwords, [("NoModify", 1), ("NoRepair", 1), ("EstimatedSize", 4321)]);
        assert!(runs(&quoted(&exe), &exe));
        assert!(runs(r"C:\USERS\A\AppData\Local\Programs\MochiShell\mochi.exe", &exe));
        assert!(!runs(r#""C:\Other\mochi.exe""#, &exe));
        assert_eq!(
            data_dirs(Path::new(r"C:\A\Roaming"), Path::new(r"C:\A\Local")),
            [
                PathBuf::from(r"C:\A\Roaming\MochiShell"),
                PathBuf::from(r"C:\A\Local\MochiShell"),
                PathBuf::from(r"C:\A\Local\Microsoft\Windows Terminal\Fragments\MochiShell"),
            ]
        );
    }

    #[test]
    fn removes_only_the_program_folder() {
        for wrong in [r"C:\Users\a\AppData\Local\MochiShell", r"C:\Users\a\Documents", r"Programs\MochiShell", r"C:\"] {
            assert!(removal_line(Path::new(wrong)).is_err(), "{wrong}");
        }
        assert!(removal_line(Path::new(r"C:\Users\a%PATH%\Programs\MochiShell")).is_err());
        let line = removal_line(Path::new(r"C:\Users\a\AppData\Local\Programs\MochiShell")).unwrap();
        assert!(
            line.starts_with(
                "ping -n 3 127.0.0.1 >nul & rd /s /q \"C:\\Users\\a\\AppData\\Local\\Programs\\MochiShell\""
            )
        );
        let wrong = temp_folder("wrong");
        assert!(remove_later(&wrong).is_err());
        fs::remove_dir_all(&wrong).unwrap();

        let root = temp_folder("removal");
        let dir = root.join("Programs").join("MochiShell");
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("sub").join("file.txt"), "x").unwrap();
        fs::write(root.join("Programs").join("keep.txt"), "x").unwrap();
        assert!(remove_later(&dir).unwrap().wait().unwrap().success());
        assert!(!dir.exists());
        assert!(root.join("Programs").join("keep.txt").exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn replaces_a_running_exe() {
        let dir = temp_folder("running");
        let exe = dir.join(EXE);
        let system = std::env::var_os("SystemRoot").unwrap();
        fs::copy(Path::new(&system).join("System32").join("cmd.exe"), &exe).unwrap();
        let mut running = Command::new(&exe)
            .args(["/d", "/c", "ping -n 3 127.0.0.1 >nul"])
            .current_dir(&dir)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .unwrap();
        let source = dir.join("new.bin");
        fs::write(&source, b"new mochi").unwrap();

        assert_eq!(copy_exe(&source, &dir).unwrap(), exe);
        assert_eq!(fs::read(&exe).unwrap(), b"new mochi");
        assert!(dir.join(OLD_EXE).exists());
        assert!(!dir.join("mochi.exe.new").exists());

        assert!(running.wait().unwrap().success());
        tidy_in(&dir);
        assert!(!dir.join(OLD_EXE).exists());

        fs::write(dir.join(OLD_EXE), b"leftover").unwrap();
        copy_exe(&source, &dir).unwrap();
        assert!(!dir.join(OLD_EXE).exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn never_replaces_the_users_settings() {
        let root = temp_folder("config");
        let path = root.join("MochiShell").join("mochi.toml");
        create_config(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), TEMPLATE);
        fs::write(&path, "[flip]\n").unwrap();
        create_config(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "[flip]\n");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn installs_and_uninstalls_in_a_test_place() {
        let root = temp_folder("install");
        let places = Places {
            dir: root.join("Programs").join("MochiShell"),
            programs: root.join("Start"),
            uninstall_key: format!(r"{TEST_KEY}\Uninstall\MochiShell"),
            run_key: format!(r"{TEST_KEY}\Run"),
        };
        let source = root.join("MochiShellSetup.exe");
        fs::write(&source, vec![7u8; 3000]).unwrap();
        fs::create_dir_all(&places.programs).unwrap();
        fs::write(places.programs.join("Other.lnk"), "someone else's").unwrap();
        registry::set_string(&places.run_key, "Other", "other.exe").unwrap();
        registry::set_string(&format!(r"{TEST_KEY}\Uninstall\Other"), "DisplayName", "Other").unwrap();

        let exe = copy_exe(&source, &places.dir).unwrap();
        assert_eq!(exe, places.exe());
        assert_eq!(fs::read(&exe).unwrap(), vec![7u8; 3000]);
        assert!(same_file(&exe, &places.dir.join("MOCHI.EXE")));
        fs::write(&source, vec![8u8; 10]).unwrap();
        copy_exe(&source, &places.dir).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), vec![8u8; 10]);
        assert!(!places.dir.join("mochi.exe.new").exists());

        register(&places, &exe, true).unwrap();
        let get = |name| registry::get_string(&places.uninstall_key, name);
        assert_eq!(get("DisplayName").as_deref(), Some("Mochi Shell"));
        assert_eq!(get("UninstallString"), Some(format!("{} uninstall", quoted(&exe))));
        assert_eq!(registry::get_string(&places.run_key, RUN_VALUE), Some(quoted(&exe)));
        assert!(places.links().iter().all(|link| link.is_file()));

        register(&places, &exe, false).unwrap();
        assert_eq!(registry::get_string(&places.run_key, RUN_VALUE), None);
        set_run(&places.run_key, &exe, true).unwrap();
        assert!(runs(&registry::get_string(&places.run_key, RUN_VALUE).unwrap(), &exe));

        unregister(&places).unwrap();
        assert_eq!(get("DisplayName"), None);
        assert_eq!(registry::get_string(&places.run_key, RUN_VALUE), None);
        assert!(places.links().iter().all(|link| !link.exists()));
        assert_eq!(registry::get_string(&places.run_key, "Other").as_deref(), Some("other.exe"));
        assert_eq!(
            registry::get_string(&format!(r"{TEST_KEY}\Uninstall\Other"), "DisplayName").as_deref(),
            Some("Other")
        );
        assert!(places.programs.join("Other.lnk").exists());
        assert!(exe.exists(), "the program folder goes only after the process ends");
        unregister(&places).unwrap();

        registry::delete_tree(TEST_KEY).unwrap();
        fs::remove_dir_all(&root).unwrap();
    }
}
