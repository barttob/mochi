//! Flavours: whole looks laid under mochi.toml's own settings, five built in and more imported from shared files.
//!
//! The layers go defaults, then the chosen flavour, then the user's own settings, then the profiles that apply. A
//! flavour changes the tables a profile may change, except that its `[bar]` holds Bar options laid under every Bar,
//! and its `[keys]` only adds shortcuts the user (or the defaults) leave free. Imported flavours live in mochi.toml as
//! `[flavours.<name>]`; a shared flavour file has the same tables under a root `name` and `description`.

use std::collections::BTreeMap;

use serde::Deserialize;
use toml::de::DeTable;
use toml::{Spanned, Table, Value};

use crate::config::{Config, ConfigError, line_of, toml_error};
use crate::edit::string;
use crate::profile::{CHANGES, default_keys, key_text, layer, main_bar, merge, valid_name, write, write_table};

/// A look: its changes go under the user's own settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Flavour {
    pub name: String,
    pub description: String,
    /// glaze, bar, blob, puff, pop, bit, keys
    pub changes: Table,
}

impl Flavour {
    /// The default settings with only this flavour laid under them.
    pub fn alone(&self) -> Result<Config, ConfigError> {
        Config::parse(&layer(Table::new(), Some(&self.changes), &[]))
    }
}

/// The flavours that come with Mochi, `mochi` (no changes) first.
pub const BUILT_IN: [&str; 5] = ["mochi", "matcha", "sakura", "kuro", "yuzu"];

/// The built-in flavours as TOML: a description, then their changes.
const BUILT_IN_TEXT: [&str; 5] = [
    r#"description = "Mochi's own look: nearly black glass, lit by your wallpaper.""#,
    r##"description = "Fresh green on nearly black: a solid Bar from edge to edge, with the Blob as a notch."
[glaze]
colour = "#111a14"
accent = "#b4d66f"
glow = "#6f9a4a"
surface = "solid"
radius = 14
[bar]
rail = "solid"
[blob]
style = "notch"
"##,
    r##"description = "Warm white and deep rose: very round pills with room between them, a little off the edge."
[glaze]
colour = "#fff4f6"
accent = "#c7366b"
glow = "#f3a3b8"
surface = "glass"
tint_opacity = 92
radius = 22
gap = 10
[bar]
margin = 6
"##,
    r##"description = "Black, sharp and outlined, with vermilion for what is on. The Blob is a notch."
[glaze]
colour = "#0a0a0b"
accent = "#ff4d36"
glow = "none"
surface = "solid"
border_width = 1
border_opacity = 22
radius = 2
gap = 3
[bar]
rail = "solid"
pills = "joined"
[blob]
style = "notch"
"##,
    r##"description = "Bright yellow on warm, dark glass: pills a little off the edge, and Puff at the top right."
[glaze]
colour = "#1a150b"
accent = "#ffd035"
glow = "#e39a1c"
surface = "glass"
[bar]
margin = 6
[puff]
position = "top-right"
"##,
];

/// The built-in flavour called `name`.
pub fn built_in(name: &str) -> Option<Flavour> {
    let at = BUILT_IN.iter().position(|built_in| *built_in == name)?;
    let table: Table = toml::from_str(BUILT_IN_TEXT[at]).ok()?;
    Some(from_table(name, &table))
}

/// A flavour from its table as written: `description`, then the changes.
fn from_table(name: &str, table: &Table) -> Flavour {
    let mut changes = table.clone();
    let description = match changes.remove("description") {
        Some(Value::String(description)) => description,
        _ => String::new(),
    };
    Flavour { name: name.to_string(), description, changes }
}

/// Whether `name` can name an imported flavour, or why not.
fn check_name(name: &str) -> Result<(), String> {
    if !valid_name(name) {
        Err("a flavour's name may hold only letters, digits, '_' and '-'".into())
    } else if BUILT_IN.contains(&name) {
        Err(format!("\"{name}\" is a built-in flavour; give this one another name"))
    } else {
        Ok(())
    }
}

/// What is wrong with a flavour's tables as written, if anything: the path of the key it concerns and why.
fn check_tables(table: &Table) -> Result<(), (Vec<String>, String)> {
    for (key, value) in table {
        let fail = |message: String| Err((vec![key.clone()], message));
        match (key.as_str(), value) {
            ("description", Value::String(_)) => {}
            ("description", _) => return fail("description must be text".into()),
            ("bar", Value::Table(bar)) => {
                if let Some((inner, _)) = bar.iter().find(|(_, value)| value.is_table()) {
                    return Err((
                        vec![key.clone(), inner.clone()],
                        format!("[bar] holds the options every Bar gets, so \"{inner}\" cannot be a table in it"),
                    ));
                }
            }
            (change, Value::Table(_)) if CHANGES.contains(&change) => {}
            (change, _) if CHANGES.contains(&change) => return fail(format!("{change} must be a table")),
            (other, _) => {
                return fail(format!(
                    "\"{other}\" cannot be in a flavour; use description and the tables {}",
                    CHANGES.join(", ")
                ));
            }
        }
    }
    Ok(())
}

/// Reads a shared flavour file: root `name` (not a built-in one) and `description`, then the tables. The flavour has
/// to work laid under the default settings. Errors name lines of `text`.
pub fn read_file(text: &str) -> Result<Flavour, ConfigError> {
    let mut table: Table = toml::from_str(text).map_err(|error| toml_error(text, error))?;
    let at = |key: &str, message: String| ConfigError { line: line_at(text, &[key.to_string()]), message };
    let name = match table.remove("name") {
        Some(Value::String(name)) => name,
        Some(_) => return Err(at("name", "name must be text".into())),
        None => return Err(ConfigError { line: 0, message: "a flavour file needs a name".into() }),
    };
    check_name(&name).map_err(|message| at("name", message))?;
    check_tables(&table).map_err(|(path, message)| ConfigError { line: line_at(text, &path), message })?;
    let flavour = from_table(&name, &table);
    let merged = layer(Table::new(), Some(&flavour.changes), &[]);
    Config::parse(&merged)
        .map_err(|error| ConfigError { line: locate(text, &[], &merged, error.line), message: error.message })?;
    Ok(flavour)
}

/// The flavour as a file to share: a comment saying what it is, `name`, `description`, then the tables.
pub fn file_text(flavour: &Flavour) -> String {
    format!(
        "# A Mochi Shell flavour: import it in Tune's Flavours section.\nname = {}\ndescription = {}\n{}",
        string(&flavour.name),
        string(&flavour.description),
        write(&flavour.changes)
    )
}

/// The flavour as `[flavours.<name>]` tables to append to mochi.toml, its description first.
pub fn config_text(flavour: &Flavour) -> String {
    let mut table = Table::from_iter([("description".to_string(), Value::String(flavour.description.clone()))]);
    table.extend(flavour.changes.iter().map(|(key, value)| (key.clone(), value.clone())));
    let mut out = String::new();
    write_table(&mut out, &mut vec!["flavours".into(), key_text(&flavour.name)], &table);
    out
}

/// Every command the flavour would run and every address it would open or fetch, one sentence each, in the order
/// keys, Bits, Pop; empty when it runs nothing.
pub fn runs(flavour: &Flavour) -> Vec<String> {
    runs_in(&flavour.changes)
}

/// `runs` for any tables of mochi.toml.
pub(crate) fn runs_in(changes: &Table) -> Vec<String> {
    let mut out = Vec::new();
    let table = |key: &str| changes.get(key).and_then(Value::as_table);
    for (command, key) in table("keys").into_iter().flatten() {
        if let Some(key) = key.as_str().filter(|key| !key.is_empty()) {
            out.push(format!("{key} runs {command}"));
        }
    }
    for (id, options) in table("bit").into_iter().flatten() {
        if let Value::Table(options) = options {
            bit_runs(id, options, &mut out);
        }
    }
    if let Some(pop) = table("pop") {
        let pairs = |key: &str| pop.get(key).and_then(Value::as_table).into_iter().flatten();
        for (keyword, line) in pairs("scripts") {
            if let Some(line) = line.as_str() {
                out.push(format!("Pop's {keyword} runs {}", string(line)));
            }
        }
        for (keyword, address) in pairs("web") {
            if let Some(address) = address.as_str() {
                out.push(format!("Pop's {keyword} opens {address}"));
            }
        }
    }
    out
}

/// What one Bit's options run, fetch or send.
fn bit_runs(id: &str, options: &Table, out: &mut Vec<String>) {
    const CLICKS: [(&str, &str); 5] = [
        ("on_click", "Clicking"),
        ("on_right_click", "Right-clicking"),
        ("on_middle_click", "Middle-clicking"),
        ("on_wheel_up", "Scrolling up on"),
        ("on_wheel_down", "Scrolling down on"),
    ];
    let text = |key: &str| options.get(key).and_then(Value::as_str);
    for (key, doing) in CLICKS {
        if let Some(command) = text(key) {
            let verb = match crate::command::Action::parse(command) {
                crate::command::Action::Open(_) => "opens",
                _ => "runs",
            };
            out.push(format!("{doing} {id} {verb} {command}"));
        }
    }
    if text("type") == Some("mod") {
        // It does nothing before the user has allowed that Mod, whatever the flavour says.
        out.push(format!(
            "The {id} Bit runs the Mod {}, if you have switched that on",
            text("mod").unwrap_or_default()
        ));
        return;
    }
    let every = text("every").map(|every| format!(" every {every}")).unwrap_or_default();
    if let Some(source) = text("source") {
        out.push(format!("The {id} Bit runs {}{every}", string(source)));
    }
    if let Some(url) = text("url") {
        out.push(format!("The {id} Bit fetches {url}{every}"));
    }
    if let Some(Value::Array(links)) = options.get("links") {
        for link in links.iter().filter_map(Value::as_str) {
            out.push(format!("The {id} Bit fetches {link}{every}"));
        }
    }
    if options.get("lyrics") == Some(&Value::Boolean(true)) {
        out.push(format!("The {id} Bit sends what plays to lrclib.net"));
    }
    if let Some(place) = text("place") {
        out.push(format!("The {id} Bit asks open-meteo.com for the weather in {place}{every}"));
    }
    switches(id, options, out);
}

/// The `on`, `off` and `check` commands anywhere in a Bit's options, such as the Panel's own tiles.
fn switches(id: &str, table: &Table, out: &mut Vec<String>) {
    let what = match table.get("name").and_then(Value::as_str) {
        Some(name) => format!("{name} in the {id} Bit"),
        None => format!("the {id} Bit"),
    };
    for (key, doing) in [("on", "Turning on"), ("off", "Turning off"), ("check", "Checking")] {
        if let Some(command) = table.get(key).and_then(Value::as_str) {
            out.push(format!("{doing} {what} runs {}", string(command)));
        }
    }
    for value in table.values() {
        match value {
            Value::Table(inner) => switches(id, inner, out),
            Value::Array(items) => {
                for inner in items.iter().filter_map(Value::as_table) {
                    switches(id, inner, out);
                }
            }
            _ => {}
        }
    }
}

/// The main Bar's table with its place: `bar.main`, else the first Bar in the file.
#[derive(Default, Deserialize)]
struct Bars {
    #[serde(default)]
    bar: BTreeMap<String, Spanned<Table>>,
}

/// The look of mochi.toml `text` as a flavour: the chosen flavour's changes with the user's own glaze, blob, puff,
/// pop, bit and keys laid over, and the main Bar's options as `bar`. Profiles and imported flavours stay out.
pub fn export(text: &str, name: &str, description: &str) -> Result<Flavour, ConfigError> {
    let config = Config::parse(text)?;
    check_name(name).map_err(|message| ConfigError { line: 0, message })?;
    let settings: Table = toml::from_str(text).map_err(|error| toml_error(text, error))?;
    let bars: Bars = toml::from_str(text).map_err(|error| toml_error(text, error))?;
    let mut changes = chosen(text, config.flavour.as_ref(), &config.flavours)?.map(|c| c.changes).unwrap_or_default();
    let mut over = |key: &str, own: &Table| match changes.get_mut(key) {
        Some(value) => merge(value, own),
        None => {
            changes.insert(key.into(), Value::Table(own.clone()));
        }
    };
    for key in ["glaze", "blob", "puff", "pop", "flip", "box", "spread", "snap", "bit", "keys"] {
        if let Some(Value::Table(own)) = settings.get(key) {
            over(key, own);
        }
    }
    let main = bars.bar.get("main").or_else(|| bars.bar.values().min_by_key(|bar| bar.span().start));
    if let Some(main) = main {
        over("bar", main.get_ref());
    }
    Ok(Flavour { name: name.to_string(), description: description.to_string(), changes })
}

/// The chosen flavour, ready to lay under the settings.
pub(crate) struct Chosen {
    name: String,
    pub(crate) changes: Table,
    /// Whether it is one of `[flavours.*]`, so its errors can name the line of the option.
    imported: bool,
    /// The line errors name when no option's can be found: the `flavour` key's, or the imported table's.
    line: usize,
}

impl Chosen {
    /// `error`, found in `merged` (the settings with this flavour laid under), as an error about the flavour.
    pub(crate) fn blame(&self, text: &str, merged: &str, error: ConfigError) -> ConfigError {
        let line = if self.imported { locate(text, &["flavours", &self.name], merged, error.line) } else { self.line };
        ConfigError { line, message: format!("flavour \"{}\": {}", self.name, error.message) }
    }
}

/// The flavour `flavour` names, among the built-in ones and `flavours`; None for `mochi` or none.
pub(crate) fn chosen(
    text: &str,
    flavour: Option<&Spanned<String>>,
    flavours: &BTreeMap<String, Spanned<Table>>,
) -> Result<Option<Chosen>, ConfigError> {
    let Some(flavour) = flavour else { return Ok(None) };
    let name = flavour.get_ref().as_str();
    if name == "mochi" {
        return Ok(None);
    }
    if let Some(built_in) = built_in(name) {
        let line = line_of(text, flavour.span().start);
        return Ok(Some(Chosen { name: name.into(), changes: built_in.changes, imported: false, line }));
    }
    match flavours.get(name) {
        Some(table) => Ok(Some(Chosen {
            name: name.into(),
            changes: from_table(name, table.get_ref()).changes,
            imported: true,
            line: line_of(text, table.span().start),
        })),
        None => Err(ConfigError::at(
            text,
            flavour.span().start,
            format!(
                "flavour \"{name}\": there is no such flavour; use {} or one under [flavours]",
                BUILT_IN.join(", ")
            ),
        )),
    }
}

/// Lays a flavour's `changes` under `settings` (mochi.toml as a table), all but the options of `[bar]`, which
/// `lay_under_bars` lays under every Bar once the profiles are in.
pub(crate) fn lay_under(settings: &mut Table, changes: &Table) {
    for key in CHANGES {
        let Some(Value::Table(change)) = changes.get(key) else { continue };
        let mut value = Value::Table(change.clone());
        match (key, settings.get(key)) {
            ("bar", None) if !change.is_empty() => value = main_bar(),
            ("bar", _) => continue,
            ("keys", Some(Value::Table(own))) => merge(&mut value, own),
            ("keys", None) => merge(&mut value, &default_keys()),
            (_, Some(Value::Table(own))) => merge(&mut value, own),
            (_, Some(_)) => continue,
            (_, None) => {}
        }
        settings.insert(key.into(), value);
    }
}

/// Lays a flavour's Bar `options` under every Bar in `settings`.
pub(crate) fn lay_under_bars(settings: &mut Table, options: &Table) {
    let Some(Value::Table(bars)) = settings.get_mut("bar") else { return };
    for (_, bar) in bars.iter_mut() {
        if let Value::Table(own) = bar {
            let mut value = Value::Table(options.clone());
            merge(&mut value, own);
            *bar = value;
        }
    }
}

/// The line of `text` to blame for an error at `line` of `merged`, the settings `layer` wrote with the flavour found
/// under `prefix` in `text` laid in: the same option in the flavour, or the nearest table around it.
fn locate(text: &str, prefix: &[&str], merged: &str, line: usize) -> usize {
    let mut path: Vec<String> = prefix.iter().map(|key| key.to_string()).collect();
    if line > 0 {
        path.extend(merged_path(merged, line));
    }
    if path.is_empty() { 0 } else { line_at(text, &path) }
}

/// The path of the option or table at `line` of text `write` wrote, a Bar's name left out as a flavour's `[bar]`
/// has none.
fn merged_path(merged: &str, line: usize) -> Vec<String> {
    let lines: Vec<&str> = merged.lines().take(line).collect();
    let Some(row) = lines.last() else { return Vec::new() };
    let mut path = Vec::new();
    if let Some(header) = lines.iter().rev().find(|line| line.starts_with('['))
        && let Ok(table) = toml::from_str::<Table>(header)
    {
        let mut value = Value::Table(table);
        while let Value::Table(table) = value {
            let Some((key, inner)) = table.into_iter().next() else { break };
            path.push(key);
            value = inner;
        }
    }
    if !row.starts_with('[')
        && let Some((key, _)) = toml::from_str::<Table>(row).ok().and_then(|table| table.into_iter().next())
    {
        path.push(key);
    }
    if path.first().is_some_and(|key| key == "bar") && path.len() > 1 {
        path.remove(1);
    }
    path
}

/// The line of the value at `path` in `text`, or of the nearest table around it that is written there.
fn line_at(text: &str, path: &[String]) -> usize {
    let Ok(root) = DeTable::parse(text) else { return 0 };
    let mut table = root.get_ref();
    let mut start = None;
    for key in path {
        let Some(value) = table.get(key.as_str()) else { break };
        start = Some(value.span().start);
        match value.get_ref().as_table() {
            Some(inner) => table = inner,
            None => break,
        }
    }
    start.map_or(0, |start| line_of(text, start))
}

impl Config {
    /// The flavour in use: `flavour`, or `mochi`.
    pub fn flavour_name(&self) -> &str {
        self.flavour.as_ref().map_or("mochi", |flavour| flavour.get_ref())
    }

    /// The built-in flavours, then the imported ones in file order.
    pub fn flavours(&self) -> Vec<Flavour> {
        let mut imported: Vec<_> = self.flavours.iter().collect();
        imported.sort_by_key(|(_, table)| table.span().start);
        BUILT_IN
            .iter()
            .filter_map(|name| built_in(name))
            .chain(imported.into_iter().map(|(name, table)| from_table(name, table.get_ref())))
            .collect()
    }

    /// Checks the chosen flavour exists and works under these settings, and every imported one on its own: its name,
    /// its tables, and the default settings with it laid under.
    pub(crate) fn check_flavours(&self, text: &str) -> Result<(), ConfigError> {
        chosen(text, self.flavour.as_ref(), &self.flavours)?;
        let mut tables: Vec<_> = self.flavours.iter().collect();
        tables.sort_by_key(|(_, table)| table.span().start);
        for (name, table) in tables {
            let blame =
                |line: usize, message: String| ConfigError { line, message: format!("flavour \"{name}\": {message}") };
            check_name(name).map_err(|message| blame(line_of(text, table.span().start), message))?;
            let prefix = ["flavours", name.as_str()];
            check_tables(table.get_ref()).map_err(|(path, message)| {
                let path: Vec<String> = prefix.iter().map(|key| key.to_string()).chain(path).collect();
                blame(line_at(text, &path), message)
            })?;
            let merged = layer(Table::new(), Some(table.get_ref()), &[]);
            Config::parse(&merged).map_err(|error| blame(locate(text, &prefix, &merged, error.line), error.message))?;
        }
        if self.flavour_name() != "mochi" {
            Config::with_profiles(text, &[])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{BlobStyle, Edge, Rail, Surface};

    /// A user file that uses most tables, for flavours to go under.
    const BUSY: &str = r#"
[bar.main]
left = ["window"]
right = ["vpn", "clock"]
rail = "transparent"
[bar.side]
edge = "left"
centre = []
right = ["power"]
[blob]
bits = ["media", "clock"]
[puff]
show = ["volume"]
[pop.scripts]
deploy = "pwsh -File deploy.ps1 {args}"
[glaze]
radius = 8
[keys]
"power.lock" = "Ctrl+Alt+L"
[bit.vpn]
type = "custom"
source = "pwsh -File vpn.ps1"
[profile.laptop]
screens = 1
[profile.laptop.glaze]
colour = "light"
"#;

    fn effective(text: &str) -> Config {
        Config::parse(text).unwrap_or_else(|error| panic!("{error}\n{text}"));
        Config::with_profiles(text, &[]).unwrap_or_else(|error| panic!("{error}\n{text}")).0
    }

    #[test]
    fn built_ins_work_under_the_defaults_and_a_busy_file() {
        for name in BUILT_IN {
            let flavour = built_in(name).unwrap();
            assert!(!flavour.description.is_empty(), "{name}");
            assert!(runs(&flavour).is_empty(), "{name}");
            effective(&format!("flavour = \"{name}\"\n"));
            let config = effective(&format!("flavour = \"{name}\"\n{BUSY}"));
            assert_eq!(*config.glaze.radius.get_ref(), 8.0, "{name}: the user's radius wins");
            Config::with_profiles(&format!("flavour = \"{name}\"\n{BUSY}"), &["laptop"]).unwrap();
        }
        assert!(built_in("mochi").unwrap().changes.is_empty());
        assert_eq!(effective("flavour = \"mochi\"\n"), Config::default());
        assert!(built_in("vanilla").is_none());
    }

    #[test]
    fn user_values_win_over_the_flavour() {
        let config = effective("flavour = \"kuro\"\n[glaze]\nradius = 20\n[blob]\nstyle = \"pill\"\n");
        assert_eq!(config.glaze.colour.get_ref(), "#0a0a0b");
        assert_eq!(config.glaze.surface, Surface::Solid);
        assert_eq!(*config.glaze.radius.get_ref(), 20.0);
        assert_eq!(config.blob.style, BlobStyle::Pill);
        assert_eq!(config.bar["main"].rail, crate::config::Rail::Solid);

        let text = "flavour = \"kuro\"\n[glaze]\nradius = 20\n";
        let written = Config::parse(text).unwrap();
        assert_eq!(written.flavour_name(), "kuro");
        assert_eq!(written.glaze.colour.get_ref(), "wallpaper", "as written");
        assert_eq!(line_of(text, written.glaze.radius.span().start), 3);

        let (config, _) = Config::with_profiles(&format!("flavour = \"kuro\"\n{BUSY}"), &["laptop"]).unwrap();
        assert_eq!((config.glaze.colour.get_ref().as_str(), config.glaze.surface), ("light", Surface::Solid));
    }

    #[test]
    fn a_flavour_bar_goes_under_every_bar() {
        let config = effective(
            "flavour = \"sakura\"\n[bar.main]\nmargin = 2\n[bar.side]\nedge = \"left\"\ncentre = []\n\
             [profile.p]\nscreens = 2\n[profile.p.bar.extra]\nedge = \"bottom\"\ncentre = []\n",
        );
        assert_eq!(*config.bar["main"].margin.get_ref(), 2.0);
        assert_eq!(*config.bar["side"].margin.get_ref(), 6.0);
        assert_eq!(config.bar["side"].edge, Edge::Left);

        let config = effective("flavour = \"matcha\"\n");
        assert_eq!(config.bar.keys().collect::<Vec<_>>(), ["main"]);
        assert_eq!(config.bar["main"].rail, Rail::Solid);
        assert_eq!(config.bar["main"].right, crate::config::BarConfig::default().right);

        let text = "flavour = \"matcha\"\n[bar.top]\n[profile.p]\nscreens = 2\n[profile.p.bar.low]\nedge = \"bottom\"\ncentre = []\n";
        let (config, _) = Config::with_profiles(text, &["p"]).unwrap();
        assert_eq!(config.bar.keys().collect::<Vec<_>>(), ["low", "top"]);
        assert!(config.bar.values().all(|bar| bar.rail == Rail::Solid));
    }

    fn keys(config: &Config) -> Vec<(&str, &str)> {
        config.keys.iter().map(|(command, key)| (command.as_str(), key.get_ref().as_str())).collect()
    }

    #[test]
    fn flavour_keys_only_fill_free_commands() {
        let flavour =
            "[flavours.mine]\n[flavours.mine.keys]\n\"power.lock\" = \"Ctrl+Alt+L\"\n\"pop.open\" = \"Win+Space\"\n";
        let config = effective(&format!("flavour = \"mine\"\n{flavour}"));
        assert_eq!(
            keys(&config).into_iter().filter(|(command, _)| !command.starts_with("snap.")).collect::<Vec<_>>(),
            [
                ("bar.focus", "Win+Alt+Z"),
                ("blob.open", "Win+Alt+O"),
                ("pop.open", "Alt+Space"),
                ("power.lock", "Ctrl+Alt+L")
            ]
        );
        let config = effective(&format!("flavour = \"mine\"\n[keys]\n\"bar.focus\" = \"Win+B\"\n{flavour}"));
        assert_eq!(keys(&config), [("bar.focus", "Win+B"), ("pop.open", "Win+Space"), ("power.lock", "Ctrl+Alt+L")]);
    }

    #[test]
    fn imported_flavours_can_be_chosen() {
        let text = "\
flavour = \"zeta\"
[flavours.zeta]
description = \"Mine\"
[flavours.zeta.glaze]
colour = \"#123456\"
[flavours.alpha.blob]
style = \"hidden\"
";
        let config = Config::parse(text).unwrap();
        let names: Vec<String> = config.flavours().into_iter().map(|f| f.name).collect();
        assert_eq!(names, ["mochi", "matcha", "sakura", "kuro", "yuzu", "zeta", "alpha"]);
        assert_eq!(config.flavours()[5].description, "Mine");
        assert!(!config.flavours()[5].changes.contains_key("description"));
        let (config, merged) = Config::with_profiles(text, &[]).unwrap();
        assert_eq!(config.glaze.colour.get_ref(), "#123456");
        assert_eq!(config.blob.style, BlobStyle::Pill, "only the chosen one");
        assert!(!merged.contains("flavour"), "{merged}");
        assert_eq!(config.flavour_name(), "mochi");
        assert_eq!(effective(&text.replace("\"zeta\"\n[", "\"alpha\"\n[")).blob.style, BlobStyle::Hidden);
    }

    #[test]
    fn errors_name_the_flavour_and_its_line() {
        let cases = [
            ("\nflavour = \"nope\"\n", 2, "flavour \"nope\": there is no such flavour"),
            ("[flavours.kuro]\ndescription = \"x\"\n", 1, "flavour \"kuro\": \"kuro\" is a built-in"),
            ("[flavours.\"my look\"]\n", 1, "flavour \"my look\": a flavour's name"),
            ("[flavours.x]\nscreens = 1\n", 2, "flavour \"x\": \"screens\" cannot be in a flavour"),
            ("[flavours.x]\ndescription = 3\n", 2, "description must be text"),
            ("\n[flavours.x.bar]\nedge = \"top\"\n[flavours.x.bar.main]\nmargin = 3\n", 4, "cannot be a table"),
            (
                "[flavours.x]\ndescription = \"a\"\n[flavours.x.glaze]\n\nradius = 99\n",
                5,
                "flavour \"x\": radius must be",
            ),
            ("[flavours.x.bar]\nrail = \"wood\"\n", 2, "flavour \"x\": "),
            ("[flavours.x.bar]\nthickness = 4\n", 2, "thickness must be"),
            ("[flavours.x.keys]\n\"bar.dance\" = \"Win+D\"\n", 2, "not a command"),
            ("[flavours.x.glaze]\nshadow = true\n", 2, "shadow"),
            ("[flavours.x.blob]\nedge = \"left\"\n", 2, "edge must be top or bottom"),
        ];
        for (text, line, words) in cases {
            let error = Config::parse(text).unwrap_err();
            assert_eq!(error.line, line, "{text:?}: {error}");
            assert!(error.message.starts_with("flavour \""), "{text:?}: {error}");
            assert!(error.message.contains(words), "{text:?}: {error}");
        }
        let error = Config::parse("flavour = \"kuro\"\n[bar.main]\nthickness = 20\n").unwrap_err();
        assert_eq!(error.line, 3, "the user's own mistake: {error}");
    }

    fn sample() -> Flavour {
        let mut changes = built_in("kuro").unwrap().changes;
        let extra: Table = toml::from_str(
            r#"
[keys]
"power.lock" = "Win+Alt+L"
[bit.vpn]
type = "custom"
source = "pwsh -File \"C:\\my tools\\vpn.ps1\""
every = "30s"
on_click = "pwsh -File x.ps1"
on_wheel_down = "bit.vpn.refresh"
[bit.feed]
type = "custom"
url = "https://example.com/feed.json"
[bit.calendar]
links = ["https://example.com/a.ics", "webcal://example.com/b.ics"]
[bit.media]
lyrics = true
[bit.weather]
place = "Krakow"
[bit.status]
custom = [{ name = "Work VPN", on = "vpn up", off = "vpn down", check = "vpn status" }, { on = "fan" }]
[pop]
search = "gh"
[pop.scripts]
deploy = "pwsh -File deploy.ps1 {args}"
[pop.web]
gh = "https://github.com/search?q={query}"
"#,
        )
        .unwrap();
        changes.extend(extra);
        Flavour { name: "night-owl".into(), description: "Says \"hoo\"\nat night".into(), changes }
    }

    #[test]
    fn files_round_trip() {
        let flavour = sample();
        let file = file_text(&flavour);
        assert!(file.starts_with("# "), "{file}");
        assert_eq!(read_file(&file).unwrap_or_else(|error| panic!("{error}\n{file}")), flavour);
        let empty = Flavour { name: "plain".into(), description: String::new(), changes: Table::new() };
        assert_eq!(read_file(&file_text(&empty)).unwrap(), empty);

        let text = format!("flavour = \"night-owl\"\n\n{}", config_text(&flavour));
        assert!(text.contains("[flavours.night-owl]\ndescription = "), "{text}");
        let config = Config::parse(&text).unwrap_or_else(|error| panic!("{error}\n{text}"));
        assert_eq!(config.flavours().last(), Some(&flavour));
        assert_eq!(effective(&text).glaze.colour.get_ref(), "#0a0a0b");
        let second = Flavour { name: "other".into(), ..empty };
        Config::parse(&format!("{text}{}", config_text(&second))).unwrap();

        for (file, line, words) in [
            ("name = \"kuro\"\n", 1, "built-in"),
            ("description = \"x\"\n", 0, "needs a name"),
            ("name = 3\n", 1, "name must be text"),
            ("name = \"x\"\n[glaze]\nradius = 99\n", 3, "radius must be"),
            ("name = \"x\"\n[bar]\n\nthickness = 4\n", 4, "thickness must be"),
            ("name = \"x\"\n[bar.main]\nedge = \"top\"\n", 2, "cannot be a table"),
            ("name = \"x\"\n[profile.p]\nscreens = 1\n", 2, "cannot be in a flavour"),
        ] {
            let error = read_file(file).unwrap_err();
            assert_eq!(error.line, line, "{file:?}: {error}");
            assert!(error.message.contains(words), "{file:?}: {error}");
        }
    }

    #[test]
    fn runs_lists_every_command_and_address() {
        assert_eq!(
            runs(&sample()),
            [
                "Win+Alt+L runs power.lock",
                "The calendar Bit fetches https://example.com/a.ics",
                "The calendar Bit fetches webcal://example.com/b.ics",
                "The feed Bit fetches https://example.com/feed.json",
                "The media Bit sends what plays to lrclib.net",
                "Turning on Work VPN in the status Bit runs \"vpn up\"",
                "Turning off Work VPN in the status Bit runs \"vpn down\"",
                "Checking Work VPN in the status Bit runs \"vpn status\"",
                "Turning on the status Bit runs \"fan\"",
                "Clicking vpn runs pwsh -File x.ps1",
                "Scrolling down on vpn runs bit.vpn.refresh",
                "The vpn Bit runs \"pwsh -File \\\"C:\\\\my tools\\\\vpn.ps1\\\"\" every 30s",
                "The weather Bit asks open-meteo.com for the weather in Krakow",
                "Pop's deploy runs \"pwsh -File deploy.ps1 {args}\"",
                "Pop's gh opens https://github.com/search?q={query}",
            ]
        );
    }

    #[test]
    fn clicks_that_open_an_address_say_so() {
        let file = "name = \"x\"\n[bit.clock]\non_right_click = \"ms-settings:dateandtime\"\n";
        assert_eq!(runs(&read_file(file).unwrap()), ["Right-clicking clock opens ms-settings:dateandtime"]);
    }

    #[test]
    fn export_takes_the_look_and_leaves_the_rest() {
        let text = "\
# my settings
flavour = \"sakura\"   # pink!

[bar.side]
edge = \"left\"
centre = []
[bar.main]
edge = \"bottom\"     # down here
[glaze]
radius = 4          # sharper
[bit.vpn]
type = \"custom\"
source = \"vpn.ps1\"
[fresh]
check = \"daily\"
[profile.p]
screens = 1
[profile.p.glaze]
colour = \"dark\"
[flavours.old.glaze]
colour = \"light\"
";
        let flavour = export(text, "mine", "My look").unwrap();
        assert_eq!((flavour.name.as_str(), flavour.description.as_str()), ("mine", "My look"));
        let keys: Vec<&str> = flavour.changes.keys().map(String::as_str).collect();
        assert_eq!(keys, ["bar", "bit", "glaze"]);
        let glaze = flavour.changes["glaze"].as_table().unwrap();
        assert_eq!(glaze["radius"].as_integer(), Some(4));
        assert_eq!(glaze["colour"].as_str(), Some("#fff4f6"), "sakura's colour kept");
        let bar = flavour.changes["bar"].as_table().unwrap();
        assert_eq!((bar["edge"].as_str(), bar["margin"].as_integer()), (Some("bottom"), Some(6)));
        assert_eq!(read_file(&file_text(&flavour)).unwrap(), flavour);
        assert_eq!(runs(&flavour), ["The vpn Bit runs \"vpn.ps1\""]);

        let first = export("[bar.b]\nmargin = 3\n[bar.a]\nmargin = 9\ncentre = []\n", "x", "").unwrap();
        assert_eq!(first.changes["bar"]["margin"].as_integer(), Some(3), "the first Bar in the file");
        assert!(export("", "x", "").unwrap().changes.is_empty());
        assert!(export("", "kuro", "").unwrap_err().message.contains("built-in"));
        assert!(export("[glaze]\nradius = 99\n", "x", "").is_err());
    }
}
