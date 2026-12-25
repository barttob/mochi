//! Profiles: `[profile.<name>]` tables that change some settings while the screens, the time or the app in front match.
//!
//! A profile's conditions all have to hold for it to apply; its changes are laid over the everyday settings table by
//! table, in file order when several apply, and the chosen flavour goes under them all. Laying over works on the
//! TOML tables and writes them back as text, so the result is checked by `Config::parse` and `bits::resolve` like any
//! mochi.toml.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Deserialize;
use toml::{Spanned, Table, Value};

use crate::config::{Config, ConfigError, line_of, toml_error};
use crate::edit::string;
use crate::flavour;
use crate::pings::QuietHours;

/// The tables a profile may change.
pub const CHANGES: [&str; 11] = ["bar", "bit", "blob", "puff", "pop", "flip", "box", "spread", "snap", "glaze", "keys"];

/// What a profile may hold besides its changes: its conditions, and the windows it puts in place.
const OWN: [&str; 4] = ["screens", "time", "apps", "windows"];

/// One `[profile.<name>]`: when it applies. Its changes stay in mochi.toml's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    /// Exactly this many screens.
    pub screens: Option<u8>,
    /// Between these times of day; may cross midnight.
    pub time: Option<QuietHours>,
    /// One of these apps in front, as written (executable names, any case, `.exe` optional).
    pub apps: Vec<String>,
    /// The windows saved under this name go in place when the profile starts to apply.
    pub windows: Option<String>,
}

/// What profiles are checked against.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Situation {
    pub screens: usize,
    pub hour: u8,
    pub minute: u8,
    /// The app in front (`WindowSummary::app`: the executable name without extension), None for none.
    pub app: Option<String>,
}

impl Profile {
    /// Whether every condition holds.
    pub fn applies(&self, now: &Situation) -> bool {
        self.screens.is_none_or(|screens| usize::from(screens) == now.screens)
            && self.time.is_none_or(|time| time.contains(now.hour, now.minute))
            && (self.apps.is_empty()
                || now.app.as_deref().is_some_and(|app| self.apps.iter().any(|a| app_name(a) == app_name(app))))
    }

    /// The conditions in a few words: `2 screens · 09:00-17:00 · code, Teams.exe`.
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if let Some(screens) = self.screens {
            parts.push(format!("{screens} screen{}", if screens == 1 { "" } else { "s" }));
        }
        if let Some(time) = self.time {
            let hhmm = |minutes: u16| format!("{:02}:{:02}", minutes / 60, minutes % 60);
            parts.push(format!("{}-{}", hhmm(time.start), hhmm(time.end)));
        }
        if !self.apps.is_empty() {
            parts.push(self.apps.join(", "));
        }
        parts.join(" · ")
    }

    /// Reads a profile's table, or says what is wrong with it.
    pub(crate) fn read(name: &str, table: &Table) -> Result<Self, String> {
        if !valid_name(name) {
            return Err("a profile's name may hold only letters, digits, '_' and '-'".into());
        }
        let mut profile = Self { name: name.to_string(), screens: None, time: None, apps: Vec::new(), windows: None };
        for (key, value) in table {
            match (key.as_str(), value) {
                ("screens", Value::Integer(n)) if (1..=16).contains(n) => profile.screens = Some(*n as u8),
                ("screens", _) => return Err("screens must be a number from 1 to 16".into()),
                ("time", Value::String(text)) if let Some(time) = QuietHours::parse(text) => profile.time = Some(time),
                ("time", _) => return Err("time must be \"HH:MM-HH:MM\", such as \"09:00-17:00\"".into()),
                ("apps", Value::Array(apps)) => {
                    for app in apps {
                        match app {
                            Value::String(app) if !app.trim().is_empty() => profile.apps.push(app.clone()),
                            _ => {
                                return Err(
                                    "apps must be a list of app names, such as [\"code\", \"Teams.exe\"]".into()
                                );
                            }
                        }
                    }
                }
                ("apps", _) => return Err("apps must be a list of app names, such as [\"code\", \"Teams.exe\"]".into()),
                ("windows", Value::String(set)) => profile.windows = crate::snap::clean_name(set),
                ("windows", _) => return Err("windows must be the name of saved windows, such as \"Work\"".into()),
                (change, Value::Table(_)) if CHANGES.contains(&change) => {}
                (change, _) if CHANGES.contains(&change) => return Err(format!("{change} must be a table")),
                (other, _) => {
                    return Err(format!(
                        "\"{other}\" cannot be in a profile; use {} or the tables {}",
                        OWN.join(", "),
                        CHANGES.join(", ")
                    ));
                }
            }
        }
        if profile.screens.is_none() && profile.time.is_none() && profile.apps.is_empty() {
            return Err("needs at least one condition: screens, time or apps".into());
        }
        if profile.windows.is_some() && !profile.apps.is_empty() {
            return Err("windows cannot go with apps: they would move with every change of the app in front".into());
        }
        Ok(profile)
    }
}

/// An app name compared without case and without `.exe`.
fn app_name(app: &str) -> String {
    let app = app.trim().to_lowercase();
    match app.strip_suffix(".exe") {
        Some(stem) => stem.to_string(),
        None => app,
    }
}

/// Names of the profiles that apply, in file order.
pub fn active<'a>(profiles: &'a [Profile], now: &Situation) -> Vec<&'a str> {
    profiles.iter().filter(|p| p.applies(now)).map(|p| p.name.as_str()).collect()
}

/// The windows to put in place as the profiles applying change from `before` to `now`: those of the last one that
/// starts to apply and has some, with its name.
pub fn windows_to_place<'a>(profiles: &'a [Profile], before: &[String], now: &[String]) -> Option<(&'a str, &'a str)> {
    let starts = |p: &&Profile| now.contains(&p.name) && !before.contains(&p.name);
    profiles.iter().filter(starts).filter_map(|p| Some((p.name.as_str(), p.windows.as_deref()?))).next_back()
}

/// Minutes from `hour:minute` until the next start or end of any profile's time; None when no profile has a time.
pub fn next_change(profiles: &[Profile], hour: u8, minute: u8) -> Option<u32> {
    const DAY: u32 = 24 * 60;
    let now = u32::from(hour) * 60 + u32::from(minute);
    profiles
        .iter()
        .filter_map(|p| p.time)
        .flat_map(|time| [time.start, time.end])
        .map(|edge| match (u32::from(edge) + DAY - now) % DAY {
            0 => DAY,
            minutes => minutes,
        })
        .min()
}

/// Whether `name` can name a profile: letters, digits, `_` and `-`, so it is a bare TOML key.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The profile and flavour tables of mochi.toml with their places, read apart from the rest.
#[derive(Default, Deserialize)]
struct Layers {
    #[serde(default)]
    profile: BTreeMap<String, Spanned<Table>>,
    #[serde(default)]
    flavour: Option<Spanned<String>>,
    #[serde(default)]
    flavours: BTreeMap<String, Spanned<Table>>,
}

impl Config {
    /// Every profile, in file order; `Config::parse` has checked them.
    pub fn profiles(&self) -> Vec<Profile> {
        let mut tables: Vec<_> = self.profile.iter().collect();
        tables.sort_by_key(|(_, table)| table.span().start);
        tables.into_iter().filter_map(|(name, table)| Profile::read(name, table.get_ref()).ok()).collect()
    }

    /// The settings in `text` with the chosen flavour laid under and the named profiles laid over in the order
    /// given, and the mochi.toml text they parse from (no `profile`, `flavour` or `flavours` in it), for
    /// `bits::resolve::resolve`. With no names these are the everyday settings in effect. Errors name the profile
    /// (or the flavour) and the line of its table.
    pub fn with_profiles(text: &str, names: &[&str]) -> Result<(Config, String), ConfigError> {
        let settings: Table = toml::from_str(text).map_err(|error| toml_error(text, error))?;
        let layers: Layers = toml::from_str(text).map_err(|error| toml_error(text, error))?;
        let line = |name: &str| layers.profile.get(name).map_or(0, |table| line_of(text, table.span().start));
        let mut profiles = Vec::with_capacity(names.len());
        for name in names {
            let blame =
                |message: String| ConfigError { line: line(name), message: format!("profile \"{name}\": {message}") };
            let table = layers.profile.get(*name).ok_or_else(|| blame("there is no such profile".into()))?;
            Profile::read(name, table.get_ref()).map_err(blame)?;
            profiles.push(table.get_ref());
        }
        let chosen = flavour::chosen(text, layers.flavour.as_ref(), &layers.flavours)?;
        let merged = layer(settings, chosen.as_ref().map(|chosen| &chosen.changes), &profiles);
        let config = Config::parse(&merged).map_err(|error| match (names, &chosen) {
            ([], None) => ConfigError { line: 0, message: error.message },
            ([], Some(chosen)) => chosen.blame(text, &merged, error),
            ([name], _) => ConfigError { line: line(name), message: format!("profile \"{name}\": {}", error.message) },
            ([.., last], _) => ConfigError {
                line: line(last),
                message: format!("profiles {} together: {}", names.join(", "), error.message),
            },
        })?;
        Ok((config, merged))
    }

    /// Checks every profile on its own: its conditions and tables, and the settings with it laid over.
    pub(crate) fn check_profiles(&self, text: &str) -> Result<(), ConfigError> {
        let mut tables: Vec<_> = self.profile.iter().collect();
        tables.sort_by_key(|(_, table)| table.span().start);
        for (name, table) in tables {
            Profile::read(name, table.get_ref()).map_err(|message| {
                ConfigError::at(text, table.span().start, format!("profile \"{name}\": {message}"))
            })?;
            Config::with_profiles(text, &[name])?;
        }
        Ok(())
    }
}

/// mochi.toml text for `settings` with a flavour's `changes` laid under and each of the `profiles`' changes laid
/// over in order; `profile`, `flavour` and `flavours` are left out.
pub(crate) fn layer(mut settings: Table, flavour: Option<&Table>, profiles: &[&Table]) -> String {
    for key in ["profile", "flavour", "flavours"] {
        settings.remove(key);
    }
    if let Some(changes) = flavour {
        flavour::lay_under(&mut settings, changes);
    }
    for profile in profiles {
        for change in CHANGES {
            let Some(Value::Table(changes)) = profile.get(change) else { continue };
            if !settings.contains_key(change) {
                match change {
                    "bar" => {
                        settings.insert("bar".into(), main_bar());
                    }
                    "keys" => {
                        settings.insert("keys".into(), Value::Table(default_keys()));
                    }
                    _ => {}
                }
            }
            merge(settings.entry(change).or_insert_with(|| Value::Table(Table::new())), changes);
        }
    }
    if let Some(Value::Table(bar)) = flavour.and_then(|changes| changes.get("bar")) {
        flavour::lay_under_bars(&mut settings, bar);
    }
    write(&settings)
}

/// The `bar` table when none is written: the default main Bar alone.
pub(crate) fn main_bar() -> Value {
    Value::Table(Table::from_iter([("main".into(), Value::Table(Table::new()))]))
}

/// The default shortcuts as a `[keys]` table.
pub(crate) fn default_keys() -> Table {
    Config::default().keys.into_iter().map(|(command, key)| (command, Value::String(key.into_inner()))).collect()
}

/// Lays `changes` over `base`: tables in both are merged, anything else is replaced whole.
pub(crate) fn merge(base: &mut Value, changes: &Table) {
    let Value::Table(base) = base else {
        *base = Value::Table(changes.clone());
        return;
    };
    for (key, change) in changes {
        match (base.get_mut(key), change) {
            (Some(old @ Value::Table(_)), Value::Table(change)) => merge(old, change),
            _ => {
                base.insert(key.clone(), change.clone());
            }
        }
    }
}

/// mochi.toml text for `table`: its values first, then a `[header]` for every table inside, however deep.
pub(crate) fn write(table: &Table) -> String {
    let mut out = String::new();
    write_table(&mut out, &mut Vec::new(), table);
    out
}

/// `table` written under `[path]` (keys already in `key_text` form), then every table inside it.
pub(crate) fn write_table(out: &mut String, path: &mut Vec<String>, table: &Table) {
    if !path.is_empty() {
        let _ = writeln!(out, "[{}]", path.join("."));
    }
    for (key, value) in table.iter().filter(|(_, value)| !value.is_table()) {
        let _ = writeln!(out, "{} = {}", key_text(key), value_text(value));
    }
    for (key, value) in table {
        if let Value::Table(inner) = value {
            path.push(key_text(key));
            write_table(out, path, inner);
            path.pop();
        }
    }
}

/// A key bare when TOML allows it, else quoted.
pub(crate) fn key_text(key: &str) -> String {
    if valid_name(key) { key.to_string() } else { string(key) }
}

/// A value on one line: arrays inline, and tables inside them as inline tables.
pub fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => string(text),
        Value::Integer(n) => n.to_string(),
        Value::Float(f) if f.is_nan() => "nan".into(),
        Value::Float(f) if f.is_infinite() => if *f > 0.0 { "inf" } else { "-inf" }.into(),
        Value::Float(f) => format!("{f:?}"),
        Value::Boolean(b) => b.to_string(),
        Value::Datetime(datetime) => datetime.to_string(),
        Value::Array(items) => format!("[{}]", items.iter().map(value_text).collect::<Vec<_>>().join(", ")),
        Value::Table(table) if table.is_empty() => "{}".into(),
        Value::Table(table) => {
            let pairs: Vec<String> =
                table.iter().map(|(key, value)| format!("{} = {}", key_text(key), value_text(value))).collect();
            format!("{{ {} }}", pairs.join(", "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn situation(screens: usize, time: &str, app: Option<&str>) -> Situation {
        let (hour, minute) = time.split_once(':').unwrap();
        Situation { screens, hour: hour.parse().unwrap(), minute: minute.parse().unwrap(), app: app.map(Into::into) }
    }

    fn profile(table: &str) -> Profile {
        Profile::read("p", &toml::from_str(table).unwrap()).unwrap()
    }

    #[test]
    fn conditions_all_have_to_hold() {
        let screens = profile("screens = 2");
        assert!(screens.applies(&situation(2, "12:00", None)));
        assert!(!screens.applies(&situation(1, "12:00", None)));

        let night = profile("time = \"22:00-07:00\"");
        for (now, applies) in [("22:00", true), ("23:59", true), ("00:00", true), ("06:59", true), ("07:00", false)] {
            assert_eq!(night.applies(&situation(1, now, None)), applies, "{now}");
        }
        assert!(!night.applies(&situation(1, "21:59", None)));

        let apps = profile("apps = [\"code\", \"Teams.exe\"]");
        for (app, applies) in [
            (Some("Code"), true),
            (Some("code.EXE"), true),
            (Some("teams"), true),
            (Some("explorer"), false),
            (None, false),
        ] {
            assert_eq!(apps.applies(&situation(1, "12:00", app)), applies, "{app:?}");
        }

        let all = profile("screens = 1\ntime = \"09:00-17:00\"\napps = [\"code\"]");
        assert!(all.applies(&situation(1, "09:00", Some("code"))));
        assert!(!all.applies(&situation(2, "09:00", Some("code"))));
        assert!(!all.applies(&situation(1, "17:00", Some("code"))));
        assert!(!all.applies(&situation(1, "09:00", Some("notepad"))));
        assert_eq!(all.summary(), "1 screen · 09:00-17:00 · code");
        assert_eq!(profile("screens = 2\napps = [\"code\", \"Teams.exe\"]").summary(), "2 screens · code, Teams.exe");
    }

    #[test]
    fn active_profiles_keep_file_order() {
        let config = Config::parse(
            "[profile.zeta]\nscreens = 1\n[profile.alpha]\napps = [\"code\"]\n[profile.mid]\ntime = \"08:00-09:00\"\n",
        )
        .unwrap();
        let profiles = config.profiles();
        assert_eq!(profiles.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["zeta", "alpha", "mid"]);
        assert_eq!(active(&profiles, &situation(1, "08:30", Some("Code"))), ["zeta", "alpha", "mid"]);
        assert_eq!(active(&profiles, &situation(2, "10:00", Some("Code"))), ["alpha"]);
        assert!(active(&profiles, &situation(2, "10:00", None)).is_empty());
    }

    #[test]
    fn windows_go_in_place_only_as_a_profile_starts() {
        let config = Config::parse(concat!(
            "[profile.desk]\nscreens = 2\nwindows = \" Work \"\n[profile.day]\ntime = \"09:00-17:00\"\n",
            "[profile.late]\ntime = \"17:00-23:00\"\nwindows = \"Home\"\n[profile.none]\nscreens = 3\nwindows = \"\"\n",
        ))
        .unwrap();
        let profiles = config.profiles();
        let go = |before: &[&str], now: &[&str]| {
            let names = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
            windows_to_place(&profiles, &names(before), &names(now))
        };
        assert_eq!(go(&[], &["desk"]), Some(("desk", "Work")));
        assert_eq!(go(&["desk"], &["desk", "day"]), None, "the one that starts has none");
        assert_eq!(go(&["desk", "day"], &["desk"]), None, "nothing starts");
        assert_eq!(go(&[], &["desk", "late"]), Some(("late", "Home")), "later profiles win");
        assert_eq!(go(&[], &["none"]), None);
    }

    #[test]
    fn next_change_finds_the_nearest_start_or_end() {
        let config =
            Config::parse("[profile.work]\ntime = \"09:00-17:00\"\n[profile.night]\ntime = \"22:00-07:30\"\n").unwrap();
        let profiles = config.profiles();
        assert_eq!(next_change(&profiles, 8, 59), Some(1));
        assert_eq!(next_change(&profiles, 9, 0), Some(8 * 60), "a start that is now is not next");
        assert_eq!(next_change(&profiles, 17, 30), Some(4 * 60 + 30));
        assert_eq!(next_change(&profiles, 23, 0), Some(8 * 60 + 30), "past midnight");
        assert_eq!(next_change(&profiles, 7, 30), Some(90));
        assert_eq!(next_change(&Config::parse("[profile.a]\nscreens = 1\n").unwrap().profiles(), 9, 0), None);
    }

    #[test]
    fn names() {
        for name in ["laptop", "Work_2", "home-office"] {
            assert!(valid_name(name), "{name}");
        }
        for name in ["", "my laptop", "work.home", "café"] {
            assert!(!valid_name(name), "{name}");
        }
    }

    #[test]
    fn profiles_merge_deep_and_replace_arrays() {
        let text = "\
[bar.main]
left = [\"window\"]
right = [\"clock\"]
[glaze]
colour = \"dark\"
radius = 12
[profile.laptop]
screens = 1
[profile.laptop.bar.main]
edge = \"bottom\"
right = [\"power\"]
[profile.laptop.glaze]
colour = \"light\"
";
        let (config, merged) = Config::with_profiles(text, &["laptop"]).unwrap();
        assert!(!merged.contains("profile"), "{merged}");
        let bar = &config.bar["main"];
        assert_eq!(bar.edge, crate::config::Edge::Bottom);
        assert_eq!(bar.left.iter().map(|s| s.get_ref().as_str()).collect::<Vec<_>>(), ["window"], "kept");
        assert_eq!(bar.right.iter().map(|s| s.get_ref().as_str()).collect::<Vec<_>>(), ["power"], "replaced");
        assert_eq!(config.glaze.colour.get_ref(), "light");
        assert_eq!(*config.glaze.radius.get_ref(), 12.0);
        assert!(config.profile.is_empty());

        let (everyday, _) = Config::with_profiles(text, &[]).unwrap();
        assert_eq!(everyday.glaze.colour.get_ref(), "dark");
        assert_eq!(everyday.bar, Config::parse(text).unwrap().bar);
    }

    #[test]
    fn default_bar_and_keys_stay_under_a_profile() {
        let text = "\
[profile.p]
time = \"09:00-17:00\"
[profile.p.bar.side]
edge = \"left\"
centre = []
[profile.p.keys]
\"power.lock\" = \"Ctrl+Alt+L\"
\"pop.open\" = \"\"
";
        let (config, _) = Config::with_profiles(text, &["p"]).unwrap();
        assert_eq!(config.bar.keys().map(String::as_str).collect::<Vec<_>>(), ["main", "side"]);
        assert_eq!(config.bar["main"], crate::config::BarConfig::default());
        assert!(config.keys.contains_key("snap.left"), "default shortcuts stay");
        let keys: Vec<(&str, &str)> = config
            .keys
            .iter()
            .map(|(c, k)| (c.as_str(), k.get_ref().as_str()))
            .filter(|(command, _)| !command.starts_with("snap."))
            .collect();
        assert_eq!(
            keys,
            [("bar.focus", "Win+Alt+Z"), ("blob.open", "Win+Alt+O"), ("pop.open", ""), ("power.lock", "Ctrl+Alt+L")]
        );
    }

    #[test]
    fn later_profiles_win() {
        let text = "[profile.a]\nscreens = 1\n[profile.a.glaze]\ncolour = \"dark\"\nradius = 4\n[profile.b]\nscreens = 1\n[profile.b.glaze]\ncolour = \"light\"\n";
        let (config, _) = Config::with_profiles(text, &["a", "b"]).unwrap();
        assert_eq!((config.glaze.colour.get_ref().as_str(), *config.glaze.radius.get_ref()), ("light", 4.0));
        let (config, _) = Config::with_profiles(text, &["b", "a"]).unwrap();
        assert_eq!(config.glaze.colour.get_ref(), "dark");
    }

    #[test]
    fn writer_round_trips_values() {
        let text = r#"
[bit.status]
custom = [{ name = "Say \"hi\"", on = "C:\\tools\\on.cmd", off = "b", nested = { deep = [1, 2.5] } }]
[bit."my bit"]
type = "custom"
source = "echo"
[profile.p]
apps = ["code"]
[profile.p.bit.status]
custom = [{ name = "x", on = "a", off = "b" }, {}]
[profile.p.bit.clock]
format = "tab\there\nline \u0007"
"#;
        let mut table: Table = toml::from_str(text).unwrap();
        table.insert(
            "numbers".into(),
            Value::Array(vec![
                Value::Float(1.0),
                Value::Float(-0.5),
                Value::Float(1e20),
                Value::Float(3e-9),
                Value::Float(f64::INFINITY),
                Value::Float(f64::NEG_INFINITY),
                Value::Integer(-7),
                Value::Boolean(false),
                Value::Datetime("1979-05-27T07:32:00Z".parse().unwrap()),
            ]),
        );
        table.insert("nan".into(), Value::Float(f64::NAN));
        let written = write(&table);
        let read: Table = toml::from_str(&written).unwrap_or_else(|error| panic!("{error}\n{written}"));
        assert!(read["nan"].as_float().unwrap().is_nan());
        let without_nan = |mut t: Table| {
            t.remove("nan");
            t
        };
        assert_eq!(without_nan(read), without_nan(table));

        let (config, merged) = Config::with_profiles(text, &["p"]).unwrap();
        let custom = config.bit["status"].get_ref()["custom"].as_array().unwrap();
        assert_eq!(custom[0].as_table().unwrap()["name"].as_str(), Some("x"), "{merged}");
        assert_eq!(config.bit["clock"].get_ref()["format"].as_str(), Some("tab\there\nline \u{7}"));
        assert_eq!(config.bit["my bit"].get_ref()["type"].as_str(), Some("custom"));
    }

    #[test]
    fn errors_name_the_profile_and_its_line() {
        let cases = [
            ("[profile.\"my laptop\"]\nscreens = 1\n", 1, "profile \"my laptop\": a profile's name"),
            ("\n[profile.p]\nscreens = 0\n", 2, "screens must be"),
            ("[profile.p]\ntime = \"9-5\"\n", 1, "time must be"),
            ("[profile.p]\napps = \"code\"\n", 1, "apps must be"),
            ("[profile.p]\napps = [\"\"]\n", 1, "apps must be"),
            ("[profile.p]\nscreens = 2\nwindows = 3\n", 1, "windows must be"),
            ("[profile.p]\napps = [\"code\"]\nwindows = \"Work\"\n", 1, "windows cannot go with apps"),
            ("[profile.p]\nwindows = \"Work\"\n", 1, "at least one condition"),
            ("[profile.p]\nscreens = 1\n[profile.p.fresh]\ncheck = \"daily\"\n", 1, "\"fresh\" cannot be in a profile"),
            ("[profile.p]\nscreens = 1\nglaze = 3\n", 1, "glaze must be a table"),
            ("[glaze]\n[profile.p]\n[profile.p.glaze]\ncolour = \"dark\"\n", 2, "at least one condition"),
            ("[glaze]\n\n[profile.p]\nscreens = 1\n[profile.p.glaze]\ncolour = \"pink\"\n", 3, "colour must be one of"),
            ("[profile.p]\nscreens = 1\n[profile.p.glaze]\nshadow = true\n", 1, "shadow"),
            ("[profile.p]\nscreens = 1\n[profile.p.keys]\n\"bar.dance\" = \"Win+D\"\n", 1, "not a command"),
        ];
        for (text, line, words) in cases {
            let error = Config::parse(text).unwrap_err();
            assert_eq!(error.line, line, "{text:?}: {error}");
            assert!(error.message.starts_with("profile \""), "{text:?}: {error}");
            assert!(error.message.contains(words), "{text:?}: {error}");
        }
        let error = Config::with_profiles("[profile.a]\nscreens = 1\n", &["b"]).unwrap_err();
        assert_eq!(error.message, "profile \"b\": there is no such profile");
    }

    #[test]
    fn a_profile_table_only_through_its_changes_counts() {
        let text = "[bar.main]\n\n[profile.p.glaze]\ncolour = \"dark\"\n[profile.p]\nscreens = 2\n";
        let config = Config::parse(text).unwrap();
        assert_eq!(config.profiles()[0].screens, Some(2));
    }
}
