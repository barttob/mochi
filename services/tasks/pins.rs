//! `tasks.txt`: the apps kept on the taskbar, one `key<tab>launch target<tab>name` line each, in the order shown.
//! When it does not exist yet, Windows' own taskbar pins are taken over once.

use std::io;
use std::path::Path;

use mochi_windows::tasks::PinnedLink;

use super::board::Pin;
use crate::store;

/// The pins in `text`; lines without a key or a target are skipped.
pub(crate) fn parse(text: &str) -> Vec<Pin> {
    let mut pins: Vec<Pin> = Vec::new();
    for line in text.lines() {
        let mut fields = line.trim_end_matches('\r').splitn(3, '\t');
        let (Some(key), Some(target)) = (fields.next(), fields.next()) else { continue };
        let (key, target) = (key.trim(), target.trim());
        if key.is_empty() || target.is_empty() || pins.iter().any(|pin| pin.key == key) {
            continue;
        }
        let name = fields.next().unwrap_or_default().trim().to_string();
        pins.push(Pin { key: key.into(), target: target.into(), name, exe: None });
    }
    pins
}

/// Tabs and line breaks in a field would end it early.
fn field(text: &str) -> String {
    text.replace(['\t', '\r', '\n'], " ").trim().to_string()
}

pub(crate) fn format(pins: &[Pin]) -> String {
    pins.iter().map(|pin| format!("{}\t{}\t{}\n", field(&pin.key), field(&pin.target), field(&pin.name))).collect()
}

/// Pins for Windows' own taskbar shortcuts, in their order; each starts through its shortcut.
pub(crate) fn from_links(links: Vec<PinnedLink>) -> Vec<Pin> {
    let mut pins: Vec<Pin> = Vec::new();
    for link in links {
        let key = link.key();
        if pins.iter().any(|pin| pin.key == key) {
            continue;
        }
        let exe = (!link.target.is_empty()).then(|| link.target.to_lowercase());
        pins.push(Pin { key, target: link.link.to_string_lossy().into_owned(), name: link.name, exe });
    }
    pins
}

/// The pins at `path`; when there is no file yet, `import`'s pins, written there at once so they are imported
/// only once.
pub(crate) fn load(path: &Path, import: impl FnOnce() -> Vec<Pin>) -> io::Result<Vec<Pin>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(parse(&text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let pins = import();
            save(path, &pins)?;
            Ok(pins)
        }
        Err(error) => Err(error),
    }
}

pub(crate) fn save(path: &Path, pins: &[Pin]) -> io::Result<()> {
    store::write_atomically(path, format(pins).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn pin(key: &str, target: &str, name: &str) -> Pin {
        Pin { key: key.into(), target: target.into(), name: name.into(), exe: None }
    }

    #[test]
    fn tasks_pins_read_what_they_write() {
        let dir = std::env::temp_dir().join(format!("mochi-tasks-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tasks.txt");
        let imported = vec![pin("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", "shell:AppsFolder\\x", "Calc")];
        let first = load(&path, || imported.clone()).unwrap();
        assert_eq!(first, imported);
        assert!(path.is_file(), "the import is written at once");
        let again = load(&path, || panic!("imported only once")).unwrap();
        assert_eq!(again, imported);

        let pins = vec![
            pin(r"c:\program files\app\app.exe", r"C:\Program Files\App\App.exe", "App\twith tab"),
            pin("Chrome", r"C:\Users\me\Pinned\Google Chrome.lnk", "Google Chrome"),
        ];
        save(&path, &pins).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text,
            "c:\\program files\\app\\app.exe\tC:\\Program Files\\App\\App.exe\tApp with tab\n\
             Chrome\tC:\\Users\\me\\Pinned\\Google Chrome.lnk\tGoogle Chrome\n"
        );
        let read = load(&path, Vec::new).unwrap();
        assert_eq!(
            read.iter().map(|p| (&p.key[..], &p.name[..])).collect::<Vec<_>>(),
            [(r"c:\program files\app\app.exe", "App with tab"), ("Chrome", "Google Chrome")]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn tasks_pins_skip_broken_lines() {
        let pins = parse("garbage\n\tno key\tx\nkey only\t\nA\tC:\\a.exe\r\nA\tC:\\again.exe\tdup\nB\tb.lnk\tB name\n");
        assert_eq!(pins, [pin("A", r"C:\a.exe", ""), pin("B", "b.lnk", "B name")]);
    }

    #[test]
    fn tasks_pins_import_windows_shortcuts() {
        let link = |name: &str, aumid: Option<&str>, target: &str| PinnedLink {
            link: PathBuf::from(format!(r"C:\Pinned\{name}.lnk")),
            name: name.into(),
            aumid: aumid.map(String::from),
            target: target.into(),
        };
        let pins = from_links(vec![
            link("File Explorer", Some("Microsoft.Windows.Explorer"), r"C:\Windows\explorer.exe"),
            link("Zen", None, r"C:\Program Files\Zen Browser\zen.exe"),
            link("Zen copy", None, r"C:\Program Files\Zen Browser\zen.exe"),
            link("Folder", None, ""),
        ]);
        let read: Vec<_> = pins.iter().map(|p| (&p.key[..], &p.target[..], &p.name[..], p.exe.as_deref())).collect();
        assert_eq!(
            read,
            [
                (
                    "Microsoft.Windows.Explorer",
                    r"C:\Pinned\File Explorer.lnk",
                    "File Explorer",
                    Some(r"c:\windows\explorer.exe")
                ),
                (
                    r"c:\program files\zen browser\zen.exe",
                    r"C:\Pinned\Zen.lnk",
                    "Zen",
                    Some(r"c:\program files\zen browser\zen.exe")
                ),
                (r"c:\pinned\folder.lnk", r"C:\Pinned\Folder.lnk", "Folder", None),
            ]
        );
    }
}
