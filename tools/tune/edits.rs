//! The changes Tune makes to mochi.toml: which key of which table to write, worked out from the parsed settings,
//! and the edited text checked with `Config::parse` before anything is saved.

use mochi_core::command::is_command;
use mochi_core::config::{BLOB, BarConfig, BlobStyle, Config, Edge, PuffPosition, Surface, UpdateCheck};
use mochi_core::edit;
use mochi_core::hotkey::Hotkey;
use toml::Spanned;

/// The Blob's tabs Tune switches, in their usual order.
pub const TABS: [&str; 5] = ["media", "calendar", "timers", "clipboard", "pocket"];

/// The Bar Bits Tune switches.
pub const BAR_BITS: [&str; 4] = ["window", "system", "clock", "power"];

/// One setting Tune changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    /// The Blob's place in the main Bar's centre.
    Blob(bool),
    /// One of the Blob's tabs (`TABS`).
    Tab(String, bool),
    /// Puff's pop-ups: off is `show = []`; on brings the default list back.
    Puff(bool),
    /// Pop, the launcher: `[pop] enabled`.
    Pop(bool),
    /// One of `BAR_BITS` on the main Bar.
    BarBit(String, bool),
    Choice(Choice, String),
    Motion(bool),
    /// `[fresh] check = "daily"` (true) or `"manual"`.
    DailyCheck(bool),
    /// Sets the shortcut of a command, adding the entry when it is new.
    Shortcut {
        command: String,
        shortcut: String,
    },
    RemoveShortcut(String),
}

/// A setting with a few named values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Colour,
    Surface,
    BlobStyle,
    Edge,
    PuffPosition,
}

impl Choice {
    pub const ALL: [Self; 5] = [Self::Colour, Self::Surface, Self::BlobStyle, Self::Edge, Self::PuffPosition];

    /// The values offered, as mochi.toml writes them.
    pub fn options(self) -> &'static [&'static str] {
        match self {
            Self::Colour => &["system", "dark", "light", "accent", "wallpaper"],
            Self::Surface => &["glass", "solid", "transparent"],
            Self::BlobStyle => &["pill", "notch", "hidden"],
            Self::Edge => &["top", "bottom", "left", "right"],
            Self::PuffPosition => &PuffPosition::NAMES,
        }
    }

    /// The value in use, as mochi.toml writes it (a colour may be `#rrggbb`, which no option matches).
    pub fn current(self, config: &Config) -> String {
        match self {
            Self::Colour => config.glaze.colour.get_ref().clone(),
            Self::Surface => match config.glaze.surface {
                Surface::Glass => "glass",
                Surface::Solid => "solid",
                Surface::Transparent => "transparent",
            }
            .into(),
            Self::BlobStyle => match config.blob.style {
                BlobStyle::Pill => "pill",
                BlobStyle::Notch => "notch",
                BlobStyle::Hidden => "hidden",
            }
            .into(),
            Self::Edge => match main_bar(config).map_or(Edge::Top, |(_, bar)| bar.edge) {
                Edge::Top => "top",
                Edge::Bottom => "bottom",
                Edge::Left => "left",
                Edge::Right => "right",
            }
            .into(),
            Self::PuffPosition => config.puff.position.get_ref().clone(),
        }
    }

    /// The table and key it lives in.
    fn place(self, config: &Config) -> (String, &'static str) {
        match self {
            Self::Colour => ("glaze".into(), "colour"),
            Self::Surface => ("glaze".into(), "surface"),
            Self::BlobStyle => ("blob".into(), "style"),
            Self::Edge => (main_table(config), "edge"),
            Self::PuffPosition => ("puff".into(), "position"),
        }
    }
}

/// The main Bar: `bar.main`, else the first one.
pub fn main_bar(config: &Config) -> Option<(&str, &BarConfig)> {
    config.bar.get_key_value("main").or_else(|| config.bar.iter().next()).map(|(name, bar)| (name.as_str(), bar))
}

/// The table of the main Bar, its name quoted when it is not a bare key.
fn main_table(config: &Config) -> String {
    let name = main_bar(config).map_or("main", |(name, _)| name);
    if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        format!("bar.{name}")
    } else {
        format!("bar.{}", edit::string(name))
    }
}

pub fn blob_on(config: &Config) -> bool {
    main_bar(config).is_some_and(|(_, bar)| bar.has_blob())
}

pub fn tab_on(config: &Config, id: &str) -> bool {
    config.blob.bits.iter().any(|b| b.get_ref() == id)
}

pub fn puff_on(config: &Config) -> bool {
    !config.puff.show.is_empty()
}

pub fn bar_bit_on(config: &Config, id: &str) -> bool {
    main_bar(config).is_some_and(|(_, bar)| zones(bar).iter().any(|(_, ids)| ids.iter().any(|i| i == id)))
}

pub fn daily_check(config: &Config) -> bool {
    config.fresh.check == UpdateCheck::Daily
}

/// `text` with `change` made, when the result is valid mochi.toml; otherwise the message to show, and nothing
/// may be written. A file that is already broken must be fixed first.
pub fn apply(text: &str, change: &Edit) -> Result<String, String> {
    let config = Config::parse(text).map_err(|e| format!("Fix this first: {e}"))?;
    let out = edited(text, &config, change)?;
    match Config::parse(&out) {
        Ok(_) => Ok(out),
        Err(e) => Err(sentence(&e.message)),
    }
}

/// The message with a capital first letter.
fn sentence(message: &str) -> String {
    let mut chars = message.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

fn ids(list: &[Spanned<String>]) -> Vec<String> {
    list.iter().map(|s| s.get_ref().clone()).collect()
}

/// The Bar's zones by key, with their ids.
fn zones(bar: &BarConfig) -> [(&'static str, Vec<String>); 3] {
    [("left", ids(&bar.left)), ("centre", ids(&bar.centre)), ("right", ids(&bar.right))]
}

/// Puts `id` into `list` where it usually goes: after the last entry that `usual` lists before it, else first.
/// Ids `usual` does not know go last.
fn insert_usual(list: &mut Vec<String>, id: &str, usual: &[&str]) {
    let rank = |x: &str| usual.iter().position(|u| *u == x);
    let at = match rank(id) {
        Some(mine) => list.iter().rposition(|x| rank(x).is_some_and(|r| r < mine)).map_or(0, |i| i + 1),
        None => list.len(),
    };
    list.insert(at, id.to_string());
}

fn set_list(text: &str, table: &str, key: &str, list: &[String]) -> String {
    edit::set(text, table, key, &edit::strings(list))
}

/// Writes every Bar zone that holds `id` again without it.
fn remove_from_zones(text: &str, config: &Config, id: &str) -> String {
    let Some((_, bar)) = main_bar(config) else { return text.to_string() };
    let table = main_table(config);
    let mut out = text.to_string();
    for (key, mut list) in zones(bar) {
        if list.iter().any(|i| i == id) {
            list.retain(|i| i != id);
            out = set_list(&out, &table, key, &list);
        }
    }
    out
}

/// Adds `id` to zone `key` of the main Bar, where `usual` puts it.
fn add_to_zone(text: &str, config: &Config, key: &str, id: &str, usual: &[&str]) -> String {
    let bar = main_bar(config).map(|(_, bar)| bar.clone()).unwrap_or_default();
    let Some((_, mut list)) = zones(&bar).into_iter().find(|(k, _)| *k == key) else { return text.to_string() };
    insert_usual(&mut list, id, usual);
    set_list(text, &main_table(config), key, &list)
}

/// The edited text, not yet checked.
fn edited(text: &str, config: &Config, change: &Edit) -> Result<String, String> {
    Ok(match change {
        Edit::Blob(true) if blob_on(config) => text.to_string(),
        Edit::Blob(true) => add_to_zone(text, config, "centre", BLOB, &[BLOB]),
        Edit::Blob(false) => remove_from_zones(text, config, BLOB),
        Edit::Tab(id, on) if *on == tab_on(config, id) => text.to_string(),
        Edit::Tab(id, true) => {
            let mut bits = ids(&config.blob.bits);
            insert_usual(&mut bits, id, &TABS);
            set_list(text, "blob", "bits", &bits)
        }
        Edit::Tab(id, false) => {
            if config.blob.bits.len() <= 1 {
                return Err("The Blob needs at least one tab.".into());
            }
            let mut out = text.to_string();
            for (key, list) in
                [("bits", &config.blob.bits), ("priority", &config.blob.priority), ("mute", &config.blob.mute)]
            {
                if list.iter().any(|b| b.get_ref() == id) {
                    let kept: Vec<String> = list.iter().map(|b| b.get_ref().clone()).filter(|b| b != id).collect();
                    out = set_list(&out, "blob", key, &kept);
                }
            }
            out
        }
        Edit::Puff(true) if puff_on(config) => text.to_string(),
        Edit::Puff(true) => edit::remove(text, "puff", "show"),
        Edit::Puff(false) => edit::set(text, "puff", "show", "[]"),
        Edit::Pop(true) => edit::remove(text, "pop", "enabled"),
        Edit::Pop(false) => edit::set(text, "pop", "enabled", "false"),
        Edit::BarBit(id, on) if *on == bar_bit_on(config, id) => text.to_string(),
        Edit::BarBit(id, true) if id == "window" => add_to_zone(text, config, "left", id, &["window"]),
        Edit::BarBit(id, true) => add_to_zone(text, config, "right", id, &["system", "clock", "power"]),
        Edit::BarBit(id, false) => remove_from_zones(text, config, id),
        Edit::Choice(choice, value) => {
            let (table, key) = choice.place(config);
            edit::set(text, &table, key, &edit::string(value))
        }
        Edit::Motion(on) => edit::set(text, "glaze", "motion", if *on { "true" } else { "false" }),
        Edit::DailyCheck(on) => edit::set(text, "fresh", "check", &edit::string(if *on { "daily" } else { "manual" })),
        Edit::Shortcut { command, shortcut } => {
            let command = command.trim();
            if !is_command(command) {
                return Err(format!("'{command}' is not a command. `mochi commands` lists them all."));
            }
            let hotkey = Hotkey::parse(shortcut).map_err(|e| sentence(&e))?;
            let out = with_keys_written(text, config);
            edit::set(&out, "keys", &edit::string(command), &edit::string(&hotkey.to_string()))
        }
        Edit::RemoveShortcut(command) => edit::remove(&with_keys_written(text, config), "keys", &edit::string(command)),
    })
}

/// `text` with every shortcut in use written out in `[keys]`. Without a `[keys]` table the defaults apply, and
/// they would vanish as soon as one entry is written; with one, every entry is already there and nothing changes.
fn with_keys_written(text: &str, config: &Config) -> String {
    let mut out = text.to_string();
    for (command, shortcut) in &config.keys {
        let key = edit::string(command);
        if edit::remove(&out, "keys", &key) == out {
            out = edit::set(&out, "keys", &key, &edit::string(shortcut.get_ref()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab_ids(config: &Config) -> Vec<String> {
        ids(&config.blob.bits)
    }

    fn zone(config: &Config, key: &str) -> Vec<String> {
        let (_, bar) = main_bar(config).unwrap();
        zones(bar).into_iter().find(|(k, _)| *k == key).unwrap().1
    }

    /// Applies `edit` and returns the text and what it parses to.
    fn run(text: &str, change: Edit) -> (String, Config) {
        let out = apply(text, &change).unwrap_or_else(|e| panic!("{change:?}: {e}"));
        let config = Config::parse(&out).unwrap();
        (out, config)
    }

    #[test]
    fn from_an_empty_file() {
        let (_, c) = run("", Edit::Blob(false));
        assert!(!blob_on(&c));
        assert_eq!(zone(&c, "centre"), Vec::<String>::new());
        let (_, c) = run("", Edit::Tab("pocket".into(), false));
        assert_eq!(tab_ids(&c), ["media", "calendar", "timers", "clipboard"]);
        let (text, c) = run("", Edit::Puff(false));
        assert!(!puff_on(&c));
        let (_, c) = run(&text, Edit::Puff(true));
        assert!(puff_on(&c) && c.puff == Config::default().puff, "removing the key brings the default back");
        let (text, c) = run("", Edit::Pop(false));
        assert!(!c.pop.enabled);
        let (_, c) = run(&text, Edit::Pop(true));
        assert_eq!(c.pop, Config::default().pop);
        let (_, c) = run("", Edit::BarBit("clock".into(), false));
        assert_eq!(zone(&c, "right"), ["system", "power"]);
        assert_eq!(zone(&c, "left"), ["window"], "other zones keep their defaults");
        let (_, c) = run("", Edit::Choice(Choice::Edge, "bottom".into()));
        assert_eq!(Choice::Edge.current(&c), "bottom");
        let (_, c) = run("", Edit::Choice(Choice::Surface, "solid".into()));
        assert_eq!(Choice::Surface.current(&c), "solid");
        let (_, c) = run("", Edit::Motion(false));
        assert!(!c.glaze.motion);
        let (_, c) = run("", Edit::DailyCheck(true));
        assert!(daily_check(&c));
    }

    #[test]
    fn shortcuts_keep_the_defaults() {
        let (text, c) = run("", Edit::Shortcut { command: "tune.open".into(), shortcut: "win+alt+t".into() });
        assert_eq!(c.keys["tune.open"].get_ref(), "Win+Alt+T");
        assert_eq!(c.keys["bar.focus"].get_ref(), "Win+Alt+Z", "the defaults are written out too");
        assert_eq!(c.keys["blob.open"].get_ref(), "Win+Alt+O");
        assert_eq!(c.keys["pop.open"].get_ref(), "Alt+Space");
        assert!(text.contains("\"tune.open\" = \"Win+Alt+T\""));

        let (_, c) = run("", Edit::RemoveShortcut("bar.focus".into()));
        assert_eq!(c.keys.keys().collect::<Vec<_>>(), ["blob.open", "pop.open"]);

        let (_, c) = run("", Edit::Shortcut { command: "blob.open".into(), shortcut: "Ctrl+Alt+B".into() });
        assert_eq!(c.keys["blob.open"].get_ref(), "Ctrl+Alt+B");
        assert_eq!(c.keys.len(), 3);

        let bad = Edit::Shortcut { command: "blob.dance".into(), shortcut: "Win+D".into() };
        assert!(apply("", &bad).unwrap_err().contains("not a command"));
        let bad = Edit::Shortcut { command: "blob.open".into(), shortcut: "K".into() };
        assert!(apply("", &bad).unwrap_err().starts_with("A shortcut needs"));
    }

    const COMMENTED: &str = "# My Mochi\n[glaze]\ncolour = \"dark\" # easy on the eyes\n\n[blob]\n# tabs I use\nbits = [\n  \"media\", # music\n  \"pocket\",\n]\npriority = [\"pocket\"]\n\n[keys]\n# focus the Bar\n\"bar.focus\" = \"Win+Alt+Z\"\n";

    #[test]
    fn keeps_comments() {
        let (text, c) = run(COMMENTED, Edit::Tab("calendar".into(), true));
        assert_eq!(tab_ids(&c), ["media", "calendar", "pocket"], "a new tab goes in its usual place");
        let (text, c) = run(&text, Edit::Tab("pocket".into(), false));
        assert_eq!(tab_ids(&c), ["media", "calendar"]);
        assert!(c.blob.priority.is_empty(), "a tab that goes leaves the priority list too");
        let (text, c) = run(&text, Edit::Choice(Choice::Colour, "accent".into()));
        assert_eq!(Choice::Colour.current(&c), "accent");
        let (text, c) = run(&text, Edit::Shortcut { command: "tune.open".into(), shortcut: "Win+Alt+T".into() });
        assert_eq!(c.keys.len(), 2, "a [keys] table already lists everything: {text}");
        let (text, c) = run(&text, Edit::BarBit("window".into(), false));
        assert!(!bar_bit_on(&c, "window"));
        for comment in ["# My Mochi", "# tabs I use", "# focus the Bar"] {
            assert!(text.contains(comment), "{comment} is gone from:\n{text}");
        }
    }

    #[test]
    fn edits_the_only_bar_when_there_is_no_main_one() {
        let text = "# just one Bar\n[bar.side]\nedge = \"bottom\"\nright = [\"clock\"] # the time\n";
        let (out, c) = run(text, Edit::Blob(false));
        assert!(!blob_on(&c) && c.bar.len() == 1 && c.bar.contains_key("side"), "{out}");
        let (out, c) = run(&out, Edit::BarBit("power".into(), true));
        assert_eq!(zone(&c, "right"), ["clock", "power"]);
        let (out, c) = run(&out, Edit::BarBit("system".into(), true));
        assert_eq!(zone(&c, "right"), ["system", "clock", "power"]);
        let (out, c) = run(&out, Edit::Blob(true));
        assert!(blob_on(&c));
        assert!(!out.contains("[bar.main]") && out.contains("# just one Bar"), "{out}");
        assert_eq!(Choice::Edge.current(&c), "bottom");

        let refused = apply(&out, &Edit::Choice(Choice::Edge, "left".into())).unwrap_err();
        assert!(refused.contains("top or bottom"), "{refused}");
    }

    #[test]
    fn keeps_the_last_blob_tab() {
        let text = "[blob]\nbits = [\"timers\"] # only timers\n";
        assert!(apply(text, &Edit::Tab("timers".into(), false)).is_err());
        let (out, c) = run(text, Edit::Tab("media".into(), true));
        assert_eq!(tab_ids(&c), ["media", "timers"]);
        let (out, c) = run(&out, Edit::Tab("timers".into(), false));
        assert_eq!(tab_ids(&c), ["media"]);
        assert!(apply(&out, &Edit::Tab("media".into(), false)).unwrap_err().contains("at least one"));
    }

    #[test]
    fn a_broken_file_is_left_alone() {
        let err = apply("[glaze]\nradius = 99\n", &Edit::Motion(false)).unwrap_err();
        assert!(err.starts_with("Fix this first: mochi.toml line 2"), "{err}");
    }

    #[test]
    fn usual_places() {
        let mut list = vec!["pocket".to_string(), "mine".to_string()];
        insert_usual(&mut list, "media", &TABS);
        insert_usual(&mut list, "timers", &TABS);
        insert_usual(&mut list, "custom", &TABS);
        assert_eq!(list, ["media", "timers", "pocket", "mine", "custom"]);
    }
}
