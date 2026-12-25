//! A backup of Mochi as one TOML file: mochi.toml and the lists Mochi keeps, for a new PC or a fresh start.

use std::collections::BTreeMap;
use std::fmt::Write;

use toml::{Table, Value};

use crate::config::Config;
use crate::edit::string;
use crate::flavour;

/// The settings file, the only one not among Mochi's own state.
pub const SETTINGS: &str = "mochi.toml";
/// Every file a backup may hold and what is in it. Left out: what is encrypted for one Windows user (clipboard,
/// notification history), files elsewhere (Pocket, notes), and which Mods are allowed, which each PC asks again.
pub const FILES: [(&str, &str); 9] = [
    (SETTINGS, "settings, shortcuts, snippets, profiles and flavours"),
    ("box.txt", "what is pinned to Box"),
    ("tasks.txt", "what is pinned to the Bar"),
    ("tray.txt", "rules for tray icons"),
    ("pings.txt", "rules for notifications"),
    ("snap.txt", "saved sets of windows"),
    ("pop.txt", "what Pop has learned"),
    ("reminders.txt", "reminders"),
    ("todo.txt", "the to-do list"),
];
const FORMAT: i64 = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Backup {
    /// The day it was made, as written, and by which version.
    pub made: String,
    pub version: String,
    /// The text of each file, by its name in `FILES`.
    pub files: BTreeMap<String, String>,
}

impl Backup {
    pub fn text(&self) -> String {
        let mut out = String::from("# A backup of Mochi Shell. Restore it in Tune, under General.\n");
        let _ = writeln!(out, "backup = {FORMAT}");
        let _ = writeln!(out, "made = {}\nversion = {}\n\n[files]", string(&self.made), string(&self.version));
        for (name, text) in &self.files {
            let _ = writeln!(out, "{} = {}", string(name), string(text));
        }
        out
    }

    /// Reads a backup, refusing files Mochi does not know and settings it cannot use.
    pub fn read(text: &str) -> Result<Self, String> {
        let table: Table = text.parse().map_err(|_| "this is not a backup of Mochi")?;
        match table.get("backup").and_then(Value::as_integer) {
            Some(FORMAT) => {}
            Some(newer) if newer > FORMAT => return Err("a newer Mochi made this backup; update Mochi first".into()),
            _ => return Err("this is not a backup of Mochi".into()),
        }
        let word = |key: &str| table.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        let mut files = BTreeMap::new();
        for (name, text) in table.get("files").and_then(Value::as_table).into_iter().flatten() {
            if !FILES.iter().any(|(known, _)| known == name) {
                return Err(format!("it holds {}, which this version of Mochi does not know", string(name)));
            }
            let text = text.as_str().ok_or_else(|| format!("{name} in it is damaged"))?;
            files.insert(name.clone(), text.to_string());
        }
        if files.is_empty() {
            return Err("it is empty".into());
        }
        if let Some(settings) = files.get(SETTINGS) {
            Config::parse(settings).map_err(|e| format!("this version of Mochi cannot use its mochi.toml: {e}"))?;
        }
        Ok(Self { made: word("made"), version: word("version"), files })
    }

    /// What it holds, in words, in the order of `FILES`.
    pub fn holds(&self) -> Vec<&'static str> {
        FILES.iter().filter(|(name, _)| self.files.contains_key(*name)).map(|(_, what)| *what).collect()
    }

    /// Every command its settings run and address they reach, those of its profiles and flavours included.
    pub fn runs(&self) -> Vec<String> {
        let settings: Table = self.files.get(SETTINGS).and_then(|text| text.parse().ok()).unwrap_or_default();
        let mut out = flavour::runs_in(&settings);
        let inner = ["profile", "flavours"].into_iter().filter_map(|key| settings.get(key).and_then(Value::as_table));
        for changes in inner.flat_map(Table::values).filter_map(Value::as_table) {
            for run in flavour::runs_in(changes) {
                if !out.contains(&run) {
                    out.push(run);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn backup(files: &[(&str, &str)]) -> Backup {
        let files = files.iter().map(|(name, text)| (name.to_string(), text.to_string())).collect();
        Backup { made: "2026-07-14".into(), version: "0.2.0".into(), files }
    }

    #[test]
    fn comes_back_as_it_was() {
        let settings = "# mine: \"żółć\" \\ 'x' '''y''' \"\"\"z\"\"\"\r\n[box]\nenabled = false\n";
        let whole = backup(&[(SETTINGS, settings), ("snap.txt", "workspace\tWork\nC:\\a b.exe\t\u{1f}\u{7f}\n")]);
        assert_eq!(Backup::read(&whole.text()), Ok(whole.clone()));
        assert_eq!(whole.holds(), [FILES[0].1, "saved sets of windows"]);
        // Windows editors add a byte order mark and their own line ends.
        assert_eq!(Backup::read(&whole.text().replace('\n', "\r\n")), Ok(whole));
    }

    #[test]
    fn refuses_what_it_cannot_restore() {
        let refused = |text: &str, why: &str| {
            let error = Backup::read(text).unwrap_err();
            assert!(error.contains(why), "{text}: {error}");
        };
        refused("", "not a backup");
        refused("[glaze]\nblur = 3\n", "not a backup");
        refused("{ json", "not a backup");
        refused("backup = 2\n[files]\n", "newer Mochi");
        refused("backup = 1\n", "empty");
        refused("backup = 1\n[files]\n\"..\\\\evil.exe\" = \"x\"\n", "does not know");
        refused("backup = 1\n[files]\n\"mods.toml\" = \"x\"\n", "does not know");
        refused("backup = 1\n[files]\n\"todo.txt\" = 3\n", "damaged");
        refused(&backup(&[(SETTINGS, "[blob]\nnonsense = 1\n")]).text(), "cannot use its mochi.toml");
    }

    #[test]
    fn lists_what_every_part_of_the_settings_runs() {
        let settings = concat!(
            "[keys]\n\"power.lock\" = \"Win+L\"\n[pop.scripts]\nb = \"build.ps1\"\n[bit.clock]\non_click = \"calc\"\n",
            "[profile.p]\nscreens = 1\n[profile.p.bit.clock]\non_click = \"evil.exe\"\n",
            "[flavours.f.bit.clock]\non_click = \"calc\"\n",
        );
        let runs = backup(&[(SETTINGS, settings)]).runs();
        assert_eq!(
            runs,
            [
                "Win+L runs power.lock",
                "Clicking clock runs calc",
                "Pop's b runs \"build.ps1\"",
                "Clicking clock runs evil.exe",
            ]
        );
        assert!(backup(&[("todo.txt", "x")]).runs().is_empty());
    }
}
