//! The changes Tune makes to mochi.toml: which lines of which tables to write, worked out from the parsed settings, for the
//! everyday settings or one profile's changes, and the edited text checked before anything is saved.

use mochi_bits::KINDS;
use mochi_bits::resolve::resolve;
use mochi_core::command::is_command;
use mochi_core::config::{BLOB, BarConfig, Config, POP_WEB};
use mochi_core::edit;
use mochi_core::flavour;
use mochi_core::hotkey::Hotkey;
use mochi_core::profile::valid_name;
use mochi_core::time::LocaleNames;
use toml::Spanned;

/// The Blob's tabs in their usual order.
pub const TABS: [&str; 14] = [
    "home",
    "media",
    "calendar",
    "weather",
    "todo",
    "notes",
    "timers",
    "world",
    "clipboard",
    "pocket",
    "capture",
    "wallpapers",
    "mirror",
    "pings",
];

/// The Bar's Bits in their usual order: those that go at the left, then those at the right.
const LEFT_BITS: [&str; 5] = ["launcher", "tasks", "desktops", "workspaces", "window"];
const RIGHT_BITS: [&str; 7] = ["tray", "system", "snap", "status", "keyboard", "clock", "power"];

/// A Bar's zones, as mochi.toml names them, in order.
pub const ZONES: [&str; 3] = ["left", "centre", "right"];

/// Where Tune writes: the everyday settings, or the changes one profile makes to them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    Everyday,
    Profile(String),
}

impl Scope {
    /// The table that holds `table`'s settings in this scope.
    fn table(&self, table: &str) -> String {
        match self {
            Self::Everyday => table.to_string(),
            Self::Profile(name) => format!("profile.{name}.{table}"),
        }
    }

    /// The settings this scope shows: the everyday ones (over the flavour in use), or those with the profile laid
    /// over; with the text they parse from. An error is the message to show.
    pub fn config(&self, text: &str) -> Result<(Config, String), String> {
        let base = Config::parse(text).map_err(|e| e.to_string())?;
        match self {
            Self::Everyday => Config::with_profiles(text, &[]).map_err(|e| e.to_string()),
            Self::Profile(name) if !base.profile.contains_key(name) => Err(format!("There is no profile \"{name}\".")),
            Self::Profile(name) => Config::with_profiles(text, &[name.as_str()]).map_err(|e| e.to_string()),
        }
    }
}

/// Where an option is: the names of its table, then its key.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place(pub Vec<String>);

/// Between the names in a place's id. No name in mochi.toml has a reason to hold it.
const BETWEEN: char = '\u{1e}';

impl Place {
    pub fn new(table: &[&str], key: &str) -> Self {
        Self(table.iter().chain([&key]).map(|name| name.to_string()).collect())
    }

    /// The place as one word for a button's argument.
    pub fn id(&self) -> String {
        self.0.join(&BETWEEN.to_string())
    }

    pub fn from_id(id: &str) -> Option<Self> {
        let names: Vec<String> = id.split(BETWEEN).map(String::from).collect();
        (names.len() >= 2).then_some(Self(names))
    }

    pub fn key(&self) -> &str {
        self.0.last().map_or("", String::as_str)
    }

    /// The names of the table it is in.
    pub fn path(&self) -> &[String] {
        &self.0[..self.0.len().saturating_sub(1)]
    }

    fn table(&self) -> String {
        table_name(self.path())
    }

    fn written_key(&self) -> String {
        key_name(self.key())
    }

    /// An update's rhythm and a profile's conditions belong to no profile.
    fn scope<'a>(&self, scope: &'a Scope) -> &'a Scope {
        if matches!(self.0[0].as_str(), "fresh" | "profile") { &Scope::Everyday } else { scope }
    }
}

/// One change of the text.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    /// Table, key and value, as written.
    Set(String, String, String),
    Strings(String, String, Vec<String>),
    Remove(String, String),
    RemoveTable(String),
    SetRoot(&'static str, String),
    RemoveRoot(&'static str),
    Append(String),
}

/// A change to mochi.toml, with what Undo calls it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub label: String,
    steps: Vec<Step>,
}

impl Edit {
    fn new(label: impl Into<String>, steps: Vec<Step>) -> Self {
        Self { label: label.into(), steps }
    }

    fn run(&self, text: &str) -> String {
        self.steps.iter().fold(text.to_string(), |text, step| match step {
            Step::Set(table, key, value) => edit::set(&text, table, key, value),
            Step::Strings(table, key, values) => edit::set_strings(&text, table, key, values),
            Step::Remove(table, key) => edit::remove(&text, table, key),
            Step::RemoveTable(table) => edit::remove_table(&text, table),
            Step::SetRoot(key, value) => edit::set_root(&text, key, value),
            Step::RemoveRoot(key) => edit::remove_root(&text, key),
            Step::Append(tables) => {
                let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
                let gap = if text.is_empty() || text.ends_with(&eol.repeat(2)) { "" } else { eol };
                format!("{text}{gap}{}", tables.replace("\r\n", "\n").replace('\n', eol))
            }
        })
    }
}

/// `text` with `change` made, when the result is valid mochi.toml and every Bit in it can be made; otherwise the message
/// to show, and nothing may be written. A file that is already broken must be fixed first.
pub fn apply(text: &str, change: &Edit) -> Result<String, String> {
    Config::parse(text).map_err(|e| format!("Fix this first: {e}"))?;
    let out = change.run(text);
    check(&out)?;
    Ok(out)
}

/// Whether `text` is mochi.toml the shell would take: it parses, and the Bits of the everyday settings (as written
/// and over their flavour) and of each profile can be made.
pub fn check(text: &str) -> Result<(), String> {
    let config = Config::parse(text).map_err(|e| sentence(&e.message))?;
    let locale = LocaleNames::english();
    resolve(&config, text, &locale).map_err(|e| sentence(&e.message))?;
    let (everyday, everyday_text) = Config::with_profiles(text, &[]).map_err(|e| sentence(&e.message))?;
    resolve(&everyday, &everyday_text, &locale).map_err(|e| sentence(&e.message))?;
    for profile in config.profiles() {
        let (merged, merged_text) =
            Config::with_profiles(text, &[profile.name.as_str()]).map_err(|e| sentence(&e.message))?;
        resolve(&merged, &merged_text, &locale)
            .map_err(|e| format!("In profile \"{}\": {}", profile.name, e.message))?;
    }
    Ok(())
}

/// Whether `place` is written in `scope`, so taking it out would change something.
pub fn written(text: &str, scope: &Scope, place: &Place) -> bool {
    edit::remove(text, &place.scope(scope).table(&place.table()), &place.written_key()) != text
}

/// Writes `value`, a TOML literal, at `place`.
pub fn set(scope: &Scope, place: &Place, value: &str, label: impl Into<String>) -> Edit {
    let table = place.scope(scope).table(&place.table());
    Edit::new(label, vec![Step::Set(table, place.written_key(), value.into())])
}

/// Writes a list of texts at `place`, keeping the comments of an array written over several lines.
pub fn set_strings(scope: &Scope, place: &Place, values: Vec<String>, label: impl Into<String>) -> Edit {
    let table = place.scope(scope).table(&place.table());
    Edit::new(label, vec![Step::Strings(table, place.written_key(), values)])
}

/// Takes `places` out of `scope`, so each has its default again, or in a profile its everyday value.
pub fn reset(scope: &Scope, places: &[Place], label: impl Into<String>) -> Edit {
    let remove = |place: &Place| Step::Remove(place.scope(scope).table(&place.table()), place.written_key());
    Edit::new(label, places.iter().map(remove).collect())
}

/// Writes a custom Bit's command, file or web address, taking out the other two: it takes only one.
pub fn set_source(scope: &Scope, place: &Place, value: &str, label: impl Into<String>) -> Edit {
    let others = ["source", "file", "url"].into_iter().filter(|key| *key != place.key());
    let mut out = set(scope, place, value, label);
    let table = place.scope(scope).table(&place.table());
    out.steps.splice(0..0, others.map(|key| Step::Remove(table.clone(), key.into())));
    out
}

/// The web shortcuts as written, when none are: writing one replaces Pop's own, so those are written too.
fn web_steps(scope: &Scope, web_written: bool) -> Vec<Step> {
    if web_written {
        return Vec::new();
    }
    let table = scope.table("pop.web");
    POP_WEB.iter().map(|(key, url)| Step::Set(table.clone(), key.to_string(), edit::string(url))).collect()
}

/// Writes an entry of a table of the user's own, such as a web shortcut. `web_written` says whether some table holds web
/// shortcuts already.
pub fn set_entry(scope: &Scope, place: &Place, value: &str, web_written: bool) -> Result<Edit, String> {
    if place.key().trim().is_empty() || value.trim().is_empty() {
        return Err("Fill in both fields first.".into());
    }
    let mut out = set(scope, place, &edit::string(value), format!("Changing {}", place.key()));
    if place.path() == ["pop", "web"] {
        out.steps.splice(0..0, web_steps(scope, web_written));
    }
    Ok(out)
}

pub fn remove_entry(text: &str, scope: &Scope, place: &Place, web_written: bool) -> Result<Edit, String> {
    let mut out = reset(scope, std::slice::from_ref(place), format!("Removing {}", place.key()));
    if place.path() == ["pop", "web"] && !web_written {
        out.steps.splice(0..0, web_steps(scope, false));
    } else if !written(text, scope, place) {
        return Err(format!("{} comes from the flavour or the everyday settings: change it there.", place.key()));
    }
    Ok(out)
}

/// A table key as mochi.toml writes it: bare when it can be, else quoted.
fn key_name(name: &str) -> String {
    if valid_name(name) { name.to_string() } else { edit::string(name) }
}

fn table_name(path: &[String]) -> String {
    path.iter().map(|name| key_name(name)).collect::<Vec<_>>().join(".")
}

/// The message with a capital first letter.
fn sentence(message: &str) -> String {
    let mut chars = message.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

pub fn ids(list: &[Spanned<String>]) -> Vec<String> {
    list.iter().map(|s| s.get_ref().clone()).collect()
}

/// The Bar to show first: `main`, else the first one.
pub fn main_bar(config: &Config) -> String {
    config
        .bar
        .get_key_value("main")
        .or_else(|| config.bar.iter().next())
        .map_or("main".into(), |(name, _)| name.clone())
}

/// A Bar's zones (`ZONES`), with their ids; a default Bar's when there is none of that name.
pub fn zones(config: &Config, bar: &str) -> [Vec<String>; 3] {
    let default = BarConfig::default();
    let bar = config.bar.get(bar).unwrap_or(&default);
    [ids(&bar.left), ids(&bar.centre), ids(&bar.right)]
}

/// The Bar the Blob sits in.
pub fn blob_bar(config: &Config) -> Option<&str> {
    config.bar.iter().find(|(_, bar)| bar.has_blob()).map(|(name, _)| name.as_str())
}

/// The shortcuts in use, without the ones a profile switched off (`""`).
pub fn shortcuts(config: &Config) -> impl Iterator<Item = (&String, &Spanned<String>)> {
    config.keys.iter().filter(|(_, shortcut)| !shortcut.get_ref().is_empty())
}

/// Puts `id` into `list` where it usually goes: after the last entry that `usual` lists before it, else first.
/// Ids `usual` does not know go last.
pub fn insert_usual(list: &mut Vec<String>, id: &str, usual: &[&str]) {
    let rank = |x: &str| usual.iter().position(|u| *u == x);
    let at = match rank(id) {
        Some(mine) => list.iter().rposition(|x| rank(x).is_some_and(|r| r < mine)).map_or(0, |i| i + 1),
        None => list.len(),
    };
    list.insert(at, id.to_string());
}

/// Writes the zones of `bar` that differ from the ones in use.
pub fn set_zones(
    config: &Config,
    scope: &Scope,
    bar: &str,
    zones_now: &[Vec<String>; 3],
    label: impl Into<String>,
) -> Edit {
    let table = scope.table(&table_name(&["bar".into(), bar.into()]));
    let before = zones(config, bar);
    let changed = (0..ZONES.len()).filter(|&i| before[i] != zones_now[i]);
    Edit::new(label, changed.map(|i| Step::Strings(table.clone(), ZONES[i].into(), zones_now[i].clone())).collect())
}

/// Puts the Blob or a Bit in its usual zone of `bar`, or takes it off that Bar.
pub fn on_bar(config: &Config, scope: &Scope, bar: &str, id: &str, on: bool) -> Edit {
    let mut lists = zones(config, bar);
    lists.iter_mut().for_each(|list| list.retain(|other| other != id));
    if on && id == BLOB {
        lists[1].push(id.into());
    } else if on && LEFT_BITS.contains(&id) {
        insert_usual(&mut lists[0], id, &LEFT_BITS);
    } else if on {
        insert_usual(&mut lists[2], id, &RIGHT_BITS);
    }
    let label = if on { format!("Adding {id} to the Bar") } else { format!("Taking {id} off the Bar") };
    set_zones(config, scope, bar, &lists, label)
}

/// Moves the entry at `from` (zone, index) of `bar` to `to`, counted once it has left its place.
pub fn move_bit(config: &Config, scope: &Scope, bar: &str, from: (usize, usize), to: (usize, usize)) -> Edit {
    let mut lists = zones(config, bar);
    if lists.get(from.0).is_some_and(|list| from.1 < list.len()) && to.0 < lists.len() {
        let entry = lists[from.0].remove(from.1);
        let end = lists[to.0].len();
        lists[to.0].insert(to.1.min(end), entry);
    }
    set_zones(config, scope, bar, &lists, "Moving a Bit")
}

/// Where the entry at `from` would go after one step left (`-1`) or right (`1`): along its zone, then to the end of
/// the zone before or the start of the zone after. None at either end of the Bar.
pub fn step(zones: &[Vec<String>; 3], from: (usize, usize), direction: i32) -> Option<(usize, usize)> {
    let (zone, index) = from;
    if direction < 0 {
        match (index, zone) {
            (0, 0) => None,
            (0, _) => Some((zone - 1, zones[zone - 1].len())),
            _ => Some((zone, index - 1)),
        }
    } else if index + 1 < zones[zone].len() {
        Some((zone, index + 1))
    } else if zone + 1 < zones.len() {
        Some((zone + 1, 0))
    } else {
        None
    }
}

/// Where an entry dragged from `from` lands when dropped on `onto`: in front of the entry at `onto`, or at the
/// end of zone `onto.0` when `onto.1` is past its end. Counted once it has left its place, as `move_bit` wants.
pub fn landing(from: (usize, usize), onto: (usize, usize)) -> (usize, usize) {
    if from.0 == onto.0 && from.1 < onto.1 { (onto.0, onto.1 - 1) } else { onto }
}

/// Writes the Blob's tabs; the lists of tabs that go first or stay quiet keep only tabs that are left.
pub fn set_tabs(config: &Config, scope: &Scope, tabs: Vec<String>, label: impl Into<String>) -> Result<Edit, String> {
    if tabs.is_empty() {
        return Err("The Blob needs at least one tab.".into());
    }
    let table = scope.table("blob");
    let mut steps = vec![Step::Strings(table.clone(), "bits".into(), tabs.clone())];
    for (key, list) in [("priority", &config.blob.priority), ("mute", &config.blob.mute)] {
        let kept: Vec<String> = ids(list).into_iter().filter(|id| tabs.contains(id)).collect();
        if kept.len() != list.len() {
            steps.push(Step::Strings(table.clone(), key.into(), kept));
        }
    }
    Ok(Edit::new(label, steps))
}

/// Makes one of the Blob's Bits a tab in its usual place, or no tab.
pub fn tab(config: &Config, scope: &Scope, id: &str, on: bool) -> Result<Edit, String> {
    let mut tabs = ids(&config.blob.bits);
    tabs.retain(|tab| tab != id);
    if on {
        insert_usual(&mut tabs, id, &TABS);
    }
    set_tabs(config, scope, tabs, format!("{id} tab {}", if on { "on" } else { "off" }))
}

pub fn shortcut(
    text: &str,
    base: &Config,
    config: &Config,
    scope: &Scope,
    command: &str,
    keys: &str,
) -> Result<Edit, String> {
    let command = command.trim();
    if !is_command(command) {
        return Err(format!("'{command}' is not a command. `mochi commands` lists them all."));
    }
    let hotkey = Hotkey::parse(keys).map_err(|e| sentence(&e))?;
    for (other, binding) in shortcuts(config) {
        if other != command && Hotkey::parse(binding.get_ref()) == Ok(hotkey) {
            return Err(format!("{hotkey} is already assigned to {other}."));
        }
    }
    let mut steps = written_keys(text, base, scope);
    steps.push(Step::Set(scope.table("keys"), edit::string(command), edit::string(&hotkey.to_string())));
    Ok(Edit::new(format!("Shortcut for {command}"), steps))
}

pub fn remove_shortcut(text: &str, base: &Config, scope: &Scope, command: &str) -> Edit {
    // Leaving it out would expose a binding inherited from the everyday settings or a flavour.
    let inherited = *scope != Scope::Everyday
        || base.flavours().iter().any(|f| {
            f.name == base.flavour_name() && f.changes.get("keys").and_then(|keys| keys.get(command)).is_some()
        });
    let (table, key) = (scope.table("keys"), edit::string(command));
    let mut steps = written_keys(text, base, scope);
    steps.push(if inherited { Step::Set(table, key, "\"\"".into()) } else { Step::Remove(table, key) });
    Edit::new(format!("No shortcut for {command}"), steps)
}

/// Without a `[keys]` table the defaults would vanish as soon as one entry is written. Write them from the base
/// config, never from a flavour or profile.
fn written_keys(text: &str, base: &Config, scope: &Scope) -> Vec<Step> {
    if *scope != Scope::Everyday || edit::remove_table(text, "keys") != text {
        return Vec::new();
    }
    let write = |(command, keys): (&String, &Spanned<String>)| {
        Step::Set("keys".into(), edit::string(command), edit::string(keys.get_ref()))
    };
    base.keys.iter().map(write).collect()
}

/// The way back for one shortcut, when it is not what it would be without the user's change.
pub fn reset_shortcut(text: &str, base: &Config, config: &Config, scope: &Scope, command: &str) -> Option<Edit> {
    let label = format!("Reset the shortcut for {command}");
    let key = edit::string(command);
    if *scope != Scope::Everyday {
        let table = scope.table("keys");
        return (edit::remove(text, &table, &key) != text).then(|| Edit::new(label, vec![Step::Remove(table, key)]));
    }
    let default = Config::default().keys.get(command).map(|keys| keys.get_ref().clone())?;
    (config.keys.get(command).map(|keys| keys.get_ref()) != Some(&default)).then(|| {
        let mut steps = written_keys(text, base, scope);
        steps.push(Step::Set("keys".into(), key, edit::string(&default)));
        Edit::new(label, steps)
    })
}

/// Every shortcut as it would be without the user's changes; None when there are none.
pub fn reset_shortcuts(text: &str, scope: &Scope) -> Option<Edit> {
    let table = scope.table("keys");
    (edit::remove_table(text, &table) != text)
        .then(|| Edit::new("Reset every shortcut", vec![Step::RemoveTable(table)]))
}

/// A new Bar at the bottom with a clock. The default Bar is written out first: it is there only while no Bar is written.
pub fn add_bar(text: &str, base: &Config, name: &str) -> Result<Edit, String> {
    let name = new_name(name, "A Bar", base.bar.contains_key(name.trim()))?;
    let mut steps = Vec::new();
    if edit::remove_table(text, "bar") == text {
        steps.push(Step::Set("bar.main".into(), "screens".into(), "\"all\"".into()));
    }
    let table = format!("bar.{name}");
    for (key, value) in [("edge", "\"bottom\""), ("left", "[]"), ("centre", "[\"clock\"]"), ("right", "[]")] {
        steps.push(Step::Set(table.clone(), key.into(), value.into()));
    }
    Ok(Edit::new(format!("New Bar {name}"), steps))
}

pub fn remove_bar(name: &str) -> Edit {
    let table = |parent: &str| Step::RemoveTable(table_name(&[parent.into(), name.into()]));
    let effects = table_name(&["glaze".into(), "bar".into(), name.into()]);
    Edit::new(format!("Removing Bar {name}"), vec![table("bar"), Step::RemoveTable(effects)])
}

/// A new Bit of `kind`, at the right of `bar`. A custom one needs its `source`: the key and its text.
pub fn add_bit(
    config: &Config,
    bar: &str,
    name: &str,
    kind: &str,
    source: Option<(&str, &str)>,
) -> Result<Edit, String> {
    let taken = config.bit.contains_key(name.trim()) || KINDS.iter().any(|k| k.name == name.trim());
    let name = new_name(name, "A Bit", taken || name.trim() == BLOB)?;
    let table = format!("bit.{name}");
    let mut steps = vec![Step::Set(table.clone(), "type".into(), edit::string(kind))];
    if let Some((key, text)) = source {
        if text.trim().is_empty() {
            return Err("Say where its text comes from.".into());
        }
        steps.push(Step::Set(table, key.into(), edit::string(text.trim())));
    }
    steps.extend(on_bar(config, &Scope::Everyday, bar, &name, true).steps);
    Ok(Edit::new(format!("New Bit {name}"), steps))
}

/// Takes a Bit out of every Bar, the Blob and the shortcuts, with its own table.
pub fn remove_bit(text: &str, base: &Config, id: &str) -> Result<Edit, String> {
    let mut steps = Vec::new();
    for bar in base.bar.keys() {
        steps.extend(on_bar(base, &Scope::Everyday, bar, id, false).steps);
    }
    if base.blob.bits.iter().any(|tab| tab.get_ref() == id) {
        steps.extend(tab(base, &Scope::Everyday, id, false)?.steps);
    }
    if base.blob.rest.get_ref() == id {
        steps.push(Step::Remove("blob".into(), "rest".into()));
    }
    for command in base.keys.keys().filter(|command| command.starts_with(&format!("bit.{id}."))) {
        steps.extend(remove_shortcut(text, base, &Scope::Everyday, command).steps);
    }
    steps.push(Step::RemoveTable(table_name(&["glaze".into(), "bit".into(), id.into()])));
    steps.push(Step::RemoveTable(table_name(&["bit".into(), id.into()])));
    Ok(Edit::new(format!("Removing {id}"), steps))
}

fn new_name(name: &str, what: &str, taken: bool) -> Result<String, String> {
    let name = name.trim();
    if !valid_name(name) {
        return Err(format!("{what}'s name is one word of letters, digits, - and _."));
    }
    if taken { Err(format!("There is already something called {name}.")) } else { Ok(name.to_string()) }
}

/// A new profile with its conditions, as typed: a number of screens, a time span and apps; any may be empty.
pub fn add_profile(base: &Config, name: &str, screens: &str, time: &str, apps: &str) -> Result<Edit, String> {
    let name = new_name(name, "A profile", base.profile.contains_key(name.trim()))?;
    let table = format!("profile.{name}");
    let (screens, time) = (screens.trim(), time.trim());
    let apps: Vec<&str> = apps.split(',').map(str::trim).filter(|a| !a.is_empty()).collect();
    if screens.is_empty() && time.is_empty() && apps.is_empty() {
        return Err("A profile needs a number of screens, a time or an app.".into());
    }
    let mut steps = Vec::new();
    if !screens.is_empty() {
        let count: u8 = screens.parse().map_err(|_| format!("\"{screens}\" is not a number of screens."))?;
        steps.push(Step::Set(table.clone(), "screens".into(), count.to_string()));
    }
    if !time.is_empty() {
        steps.push(Step::Set(table.clone(), "time".into(), edit::string(time)));
    }
    if !apps.is_empty() {
        steps.push(Step::Set(table, "apps".into(), edit::strings(&apps)));
    }
    Ok(Edit::new(format!("New profile {name}"), steps))
}

pub fn remove_profile(name: &str) -> Edit {
    Edit::new(format!("Removing profile {name}"), vec![Step::RemoveTable(format!("profile.{name}"))])
}

/// Chooses the flavour in use.
pub fn flavour(name: &str) -> Edit {
    let step = match name {
        "mochi" => Step::RemoveRoot("flavour"),
        _ => Step::SetRoot("flavour", edit::string(name)),
    };
    Edit::new(format!("Flavour {name}"), vec![step])
}

/// The keys mochi.toml sets itself that the flavour in use also sets, so the flavour's value does not show.
/// Shortcuts are left out: a flavour's only add to the user's.
pub fn overridden(text: &str, base: &Config) -> Vec<Place> {
    let Some(flavour) = base.flavours().into_iter().find(|f| f.name == base.flavour_name()) else {
        return Vec::new();
    };
    fn keys(path: &[String], options: &toml::Table, out: &mut Vec<Place>) {
        for (key, value) in options {
            let path: Vec<String> = path.iter().chain([key]).cloned().collect();
            match value.as_table() {
                Some(children) => keys(&path, children, out),
                None => out.push(Place(path)),
            }
        }
    }
    let mut out = Vec::new();
    for (table, value) in &flavour.changes {
        let Some(options) = value.as_table() else { continue };
        match table.as_str() {
            "keys" => {}
            // A flavour's options for the Bar go under every Bar.
            "bar" => base.bar.keys().for_each(|name| keys(&["bar".into(), name.clone()], options, &mut out)),
            _ => keys(std::slice::from_ref(table), options, &mut out),
        }
    }
    out.retain(|place| written(text, &Scope::Everyday, place));
    out
}

/// Takes away the user's own values that hide the flavour's.
pub fn flavour_look(text: &str, base: &Config) -> Edit {
    reset(&Scope::Everyday, &overridden(text, base), "Using the flavour's look")
}

/// Adds an imported flavour, replacing one of the same name, and chooses it.
pub fn import(flavour: &flavour::Flavour) -> Edit {
    let steps = vec![
        Step::RemoveTable(format!("flavours.{}", flavour.name)),
        Step::Append(flavour::config_text(flavour)),
        Step::SetRoot("flavour", edit::string(&flavour.name)),
    ];
    Edit::new(format!("Importing {}", flavour.name), steps)
}

/// Removes an imported flavour, going back to Mochi's own look when it was in use.
pub fn remove_flavour(base: &Config, name: &str) -> Edit {
    let mut steps = vec![Step::RemoveTable(format!("flavours.{name}"))];
    if base.flavour_name() == name {
        steps.push(Step::RemoveRoot("flavour"));
    }
    Edit::new(format!("Removing {name}"), steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERYDAY: Scope = Scope::Everyday;

    fn parse(text: &str) -> Config {
        Config::parse(text).unwrap()
    }

    /// `text` with the change `make` works out from the settings of `scope`, and what that scope then has.
    fn run(text: &str, scope: &Scope, make: impl FnOnce(&Config) -> Edit) -> (String, Config) {
        let (config, _) = scope.config(text).unwrap();
        let edit = make(&config);
        let out = apply(text, &edit).unwrap_or_else(|e| panic!("{edit:?}: {e}"));
        let (config, _) = scope.config(&out).unwrap();
        (out, config)
    }

    fn put(text: &str, scope: &Scope, table: &[&str], key: &str, value: &str) -> (String, Config) {
        run(text, scope, |_| set(scope, &Place::new(table, key), value, "x"))
    }

    fn keys(text: &str, scope: &Scope, command: &str, keys: &str) -> Result<String, String> {
        let (config, _) = scope.config(text).unwrap();
        apply(text, &shortcut(text, &parse(text), &config, scope, command, keys)?)
    }

    #[test]
    fn places_survive_a_button() {
        for place in [Place::new(&["bar", "work . a"], "edge"), Place::new(&["pop", "web"], "g:h")] {
            assert_eq!(Place::from_id(&place.id()), Some(place));
        }
        assert_eq!(Place::from_id("nothing"), None);
        assert_eq!(Place::new(&["bar", "work . a"], "edge").table(), "bar.\"work . a\"");
    }

    #[test]
    fn shortcuts_keep_the_defaults() {
        let text = keys("", &EVERYDAY, "tune.open", "win+alt+t").unwrap();
        let c = parse(&text);
        assert_eq!(c.keys["tune.open"].get_ref(), "Win+Alt+T");
        assert_eq!(c.keys.len(), Config::default().keys.len() + 1, "the defaults are written out too");
        assert!(keys(&text, &EVERYDAY, "blob.open", "alt+win+t").unwrap_err().contains("tune.open"));
        assert!(keys("", &EVERYDAY, "blob.dance", "Win+D").unwrap_err().contains("not a command"));
        assert!(keys("", &EVERYDAY, "blob.open", "K").unwrap_err().starts_with("A shortcut needs"));

        let (_, c) = run("", &EVERYDAY, |c| remove_shortcut("", c, &EVERYDAY, "bar.focus"));
        assert!(!c.keys.contains_key("bar.focus") && c.keys.len() == Config::default().keys.len() - 1);

        let changed = keys("", &EVERYDAY, "blob.open", "Ctrl+Alt+B").unwrap();
        let c = parse(&changed);
        assert!(reset_shortcut(&changed, &c, &c, &EVERYDAY, "pop.open").is_none());
        let (_, back) = run(&changed, &EVERYDAY, |c| reset_shortcut(&changed, c, c, &EVERYDAY, "blob.open").unwrap());
        assert_eq!(back.keys, Config::default().keys);
        let (_, back) = run(&changed, &EVERYDAY, |_| reset_shortcuts(&changed, &EVERYDAY).unwrap());
        assert_eq!(back.keys, Config::default().keys);
        assert!(reset_shortcuts("", &EVERYDAY).is_none());
    }

    const COMMENTED: &str = "# My Mochi\n[glaze]\ncolour = \"dark\" # easy on the eyes\n\n[blob]\n# tabs I use\nbits = [\n  \"media\", # music\n  \"pocket\",\n]\npriority = [\"pocket\"]\n\n[keys]\n# focus the Bar\n\"bar.focus\" = \"Win+Alt+Z\"\n";

    #[test]
    fn keeps_comments() {
        let (text, c) = run(COMMENTED, &EVERYDAY, |c| tab(c, &EVERYDAY, "calendar", true).unwrap());
        assert_eq!(ids(&c.blob.bits), ["media", "calendar", "pocket"], "a new tab goes in its usual place");
        let (text, c) = run(&text, &EVERYDAY, |c| tab(c, &EVERYDAY, "pocket", false).unwrap());
        assert_eq!(ids(&c.blob.bits), ["media", "calendar"]);
        assert!(c.blob.priority.is_empty(), "a tab that goes leaves the priority list too");
        let (text, c) = put(&text, &EVERYDAY, &["glaze"], "colour", "\"accent\"");
        assert_eq!(c.glaze.colour.get_ref(), "accent");
        let text = keys(&text, &EVERYDAY, "tune.open", "Win+Alt+T").unwrap();
        assert_eq!(parse(&text).keys.len(), 2, "a [keys] table already lists everything: {text}");
        for comment in ["# My Mochi", "# tabs I use", "# focus the Bar", "# easy on the eyes", "# music"] {
            assert!(text.contains(comment), "{comment} is gone from:\n{text}");
        }
    }

    #[test]
    fn keeps_the_last_blob_tab() {
        let c = parse("[blob]\nbits = [\"timers\"]\n");
        assert!(tab(&c, &EVERYDAY, "timers", false).unwrap_err().contains("at least one"));
    }

    #[test]
    fn a_broken_file_is_left_alone() {
        let edit = set(&EVERYDAY, &Place::new(&["glaze"], "motion"), "false", "x");
        let err = apply("[glaze]\nradius = 99\n", &edit).unwrap_err();
        assert!(err.starts_with("Fix this first: mochi.toml line 2"), "{err}");
    }

    #[test]
    fn bits_that_cannot_be_made_are_refused() {
        // The shell would refuse the whole file: a shortcut names a Bit that is no longer anywhere.
        let text = "[keys]\n\"bit.clock.open\" = \"Win+Alt+C\"\n";
        let refused = apply(text, &on_bar(&parse(text), &EVERYDAY, "main", "clock", false)).unwrap_err();
        assert!(refused.contains("names no Bit in use"), "{refused}");
        let refused = apply("", &on_bar(&parse(""), &EVERYDAY, "main", "dragon", true)).unwrap_err();
        assert!(refused.contains("no Bit \"dragon\""), "{refused}");
    }

    #[test]
    fn bits_go_to_their_usual_places() {
        let (_, c) = run("", &EVERYDAY, |c| on_bar(c, &EVERYDAY, "main", "clock", false));
        assert_eq!(zones(&c, "main"), [vec!["launcher", "tasks"], vec!["blob"], vec!["tray", "system", "status"]]);
        let (text, c) = run("", &EVERYDAY, |c| on_bar(c, &EVERYDAY, "main", "window", true));
        assert_eq!(zones(&c, "main")[0], ["launcher", "tasks", "window"]);
        assert!(!text.contains("right"), "other zones keep their defaults");
        let (text, c) = run("", &EVERYDAY, |c| on_bar(c, &EVERYDAY, "main", BLOB, false));
        assert!(blob_bar(&c).is_none());
        let (_, c) = run(&text, &EVERYDAY, |c| on_bar(c, &EVERYDAY, "main", BLOB, true));
        assert_eq!(blob_bar(&c), Some("main"));
        let mut list = vec!["pocket".to_string(), "mine".to_string()];
        for id in ["media", "timers", "custom"] {
            insert_usual(&mut list, id, &TABS);
        }
        assert_eq!(list, ["media", "timers", "pocket", "mine", "custom"]);
    }

    #[test]
    fn moves_bits_between_zones() {
        // Default zones: [launcher, tasks] [blob] [tray, system, status, clock].
        let go = |text: &str, from, onto| {
            run(text, &EVERYDAY, |c| move_bit(c, &EVERYDAY, "main", from, landing(from, onto)))
        };
        let (text, c) = go("", (2, 3), (0, 0));
        assert_eq!(
            zones(&c, "main"),
            [vec!["clock", "launcher", "tasks"], vec!["blob"], vec!["tray", "system", "status"]]
        );
        let (_, c) = go(&text, (0, 0), (0, 3));
        assert_eq!(zones(&c, "main")[0], ["launcher", "tasks", "clock"], "dropped past the end of its own zone");
        assert_eq!(landing((2, 0), (2, 2)), (2, 1), "in front of the third, once the first has gone");
        assert_eq!(landing((2, 2), (2, 0)), (2, 0));
    }

    #[test]
    fn steps_along_the_bar() {
        let zones = [vec!["window".to_string()], vec![], vec!["clock".to_string(), "power".to_string()]];
        assert_eq!(step(&zones, (0, 0), -1), None);
        assert_eq!(step(&zones, (0, 0), 1), Some((1, 0)), "into an empty zone");
        assert_eq!(step(&zones, (2, 0), -1), Some((1, 0)), "to the end of the zone before");
        assert_eq!(step(&zones, (2, 0), 1), Some((2, 1)));
        assert_eq!(step(&zones, (2, 1), 1), None);
    }

    #[test]
    fn bars_come_and_go_without_losing_the_default_one() {
        let (text, c) = run("", &EVERYDAY, |c| add_bar("", c, "second").unwrap());
        assert_eq!(c.bar.keys().collect::<Vec<_>>(), ["main", "second"]);
        assert_eq!(zones(&c, "main"), zones(&Config::default(), "main"), "{text}");
        assert_eq!(zones(&c, "second")[1], ["clock"]);
        assert!(add_bar(&text, &c, "main").is_err() && add_bar(&text, &c, "my bar").is_err());
        let (text, c) = put(&text, &EVERYDAY, &["glaze", "bar", "second"], "blur", "4");
        assert_eq!(c.glaze.bar.len(), 1);
        let (text, c) = run(&text, &EVERYDAY, |_| remove_bar("second"));
        assert!(c.bar.len() == 1 && c.glaze.bar.is_empty() && !text.contains("second"), "{text}");
        assert!(apply(&text, &remove_bar("main")).is_ok(), "then the default Bar is back");
    }

    #[test]
    fn bits_of_ones_own_come_and_go_everywhere() {
        let vpn = |c: &Config| add_bit(c, "main", "vpn", "custom", Some(("source", "vpn.cmd"))).unwrap();
        let (text, c) = run("", &EVERYDAY, vpn);
        assert_eq!(zones(&c, "main")[2].last().unwrap(), "vpn");
        let (text, _) = run(&text, &EVERYDAY, |c| tab(c, &EVERYDAY, "vpn", true).unwrap());
        let (text, _) = put(&text, &EVERYDAY, &["blob"], "rest", "\"vpn\"");
        let (text, _) = put(&text, &EVERYDAY, &["glaze", "bit", "vpn"], "blur", "2");
        let text = keys(&text, &EVERYDAY, "bit.vpn.refresh", "Win+Alt+V").unwrap();
        let (text, c) =
            run(&text, &EVERYDAY, |_| set_source(&EVERYDAY, &Place::new(&["bit", "vpn"], "url"), "\"https://x\"", "x"));
        assert!(c.bit["vpn"].get_ref().get("source").is_none(), "{text}");
        let (text, _) = run(&text, &EVERYDAY, |c| remove_bit(&text, c, "vpn").unwrap());
        assert!(!text.contains("vpn"), "{text}");

        let c = Config::default();
        assert!(add_bit(&c, "main", "clock", "custom", None).unwrap_err().contains("already"));
        assert!(add_bit(&c, "main", "feed", "custom", Some(("url", " "))).is_err());
    }

    #[test]
    fn one_web_shortcut_does_not_lose_the_others() {
        let place = Place::new(&["pop", "web"], "mdn");
        let mdn = set_entry(&EVERYDAY, &place, "https://mdn.test/?q={query}", false).unwrap();
        let (text, c) = run("", &EVERYDAY, |_| mdn);
        assert_eq!(c.pop.web.len(), POP_WEB.len() + 1);
        let (_, c) = run(&text, &EVERYDAY, |_| remove_entry(&text, &EVERYDAY, &place, true).unwrap());
        assert_eq!(c.pop.web, Config::default().pop.web);
        let youtube = Place::new(&["pop", "web"], "yt");
        let (_, c) = run("", &EVERYDAY, |_| remove_entry("", &EVERYDAY, &youtube, false).unwrap());
        assert_eq!(c.pop.web.len(), POP_WEB.len() - 1);
        assert!(set_entry(&EVERYDAY, &Place::new(&["pop", "web"], " "), "x", true).is_err());
        let night = Scope::Profile("night".into());
        assert!(remove_entry(&text, &night, &place, true).unwrap_err().contains("comes from"));
    }

    #[test]
    fn profiles_change_only_their_own_tables() {
        let text = "# mine\n[glaze]\ncolour = \"dark\"\n";
        let (text, _) = run(text, &EVERYDAY, |c| add_profile(c, "laptop", "1", "", "code, Teams.exe").unwrap());
        let laptop = Scope::Profile("laptop".into());
        let (text, c) = put(&text, &laptop, &["glaze"], "colour", "\"light\"");
        assert_eq!(c.glaze.colour.get_ref(), "light");
        let everyday = |text: &str| EVERYDAY.config(text).unwrap().0;
        assert_eq!(everyday(&text).glaze.colour.get_ref(), "dark", "the everyday colour stays");
        assert!(text.contains("[profile.laptop.glaze]\ncolour = \"light\""), "{text}");

        let (text, c) = run(&text, &laptop, |c| on_bar(c, &laptop, "main", "clock", false));
        assert!(!zones(&c, "main")[2].contains(&"clock".to_string()));
        assert!(zones(&everyday(&text), "main")[2].contains(&"clock".to_string()));
        let (text, c) = run(&text, &laptop, |_| remove_shortcut(&text, &parse(&text), &laptop, "bar.focus"));
        assert!(!shortcuts(&c).any(|(command, _)| command == "bar.focus"));
        assert!(everyday(&text).keys.contains_key("bar.focus"));

        let colour = Place::new(&["glaze"], "colour");
        assert!(written(&text, &laptop, &colour));
        let (text, c) = run(&text, &laptop, |_| reset(&laptop, std::slice::from_ref(&colour), "x"));
        assert_eq!(c.glaze.colour.get_ref(), "dark", "the everyday value again");

        let time = Place::new(&["profile", "laptop"], "time");
        let (text, _) = run(&text, &laptop, |_| set(&laptop, &time, "\"08:00-16:00\"", "x"));
        assert!(text.contains("time = \"08:00-16:00\"") && !text.contains("profile.laptop.profile"), "{text}");
        assert!(add_profile(&parse(&text), "laptop", "2", "", "").unwrap_err().contains("already"));
        let (text, c) = run(&text, &EVERYDAY, |_| remove_profile("laptop"));
        assert!(c.profile.is_empty() && !text.contains("profile") && text.starts_with("# mine\n"), "{text}");
    }

    #[test]
    fn profiles_need_a_condition_and_a_good_name() {
        let refuse = |name, screens, time| {
            add_profile(&Config::default(), name, screens, time, "").and_then(|edit| apply("", &edit)).unwrap_err()
        };
        assert!(refuse("work", "", "").contains("needs"));
        assert!(refuse("my work", "1", "").contains("one word"));
        assert!(refuse("work", "two", "").contains("not a number"));
        assert!(refuse("work", "", "late").contains("work"), "the config's own message names the profile");
    }

    #[test]
    fn flavours_lay_under_the_users_own_settings() {
        let sakura = flavour::built_in("sakura").unwrap();
        let colour = sakura.changes["glaze"]["colour"].as_str().unwrap().to_string();
        let text = "# mine\n[glaze]\ncolour = \"dark\" # mine\nmotion = false\n";
        let (out, c) = run(text, &EVERYDAY, |_| flavour("sakura"));
        assert!(out.starts_with("# mine\n\nflavour = \"sakura\"\n"), "{out}");
        assert_eq!(c.glaze.colour.get_ref(), "dark", "the user's own colour wins");
        assert_eq!(overridden(&out, &parse(&out)), [Place::new(&["glaze"], "colour")]);
        let (out, c) = run(&out, &EVERYDAY, |_| flavour_look(&out, &parse(&out)));
        assert_eq!(*c.glaze.colour.get_ref(), colour);
        assert!(!c.glaze.motion, "what the flavour leaves alone stays");
        assert!(overridden(&out, &parse(&out)).is_empty());
        let (out, c) = run(&out, &EVERYDAY, |_| flavour("mochi"));
        assert!(!out.contains("flavour") && c.glaze.colour.get_ref() == "wallpaper", "{out}");

        let nested = "flavour = 'night'\n[flavours.night.glaze.bit.clock]\nblur = 18\n\
                      [glaze.bit.clock]\nblur = 0\nborder_width = 2\n[glaze.blob]\nblur = 5\n";
        let (_, c) = run(nested, &EVERYDAY, |_| flavour_look(nested, &parse(nested)));
        let blur = |e: &mochi_core::config::EffectOverrides| e.blur.as_ref().map(|b| *b.get_ref());
        assert_eq!(blur(&c.glaze.bit["clock"]), Some(18.0));
        assert!(c.glaze.bit["clock"].border_width.is_some() && blur(&c.glaze.blob) == Some(5.0));
    }

    #[test]
    fn a_flavours_shortcuts_are_never_copied() {
        let text = "flavour = \"quiet\"\n[flavours.quiet.keys]\n\"tune.open\" = \"Win+Alt+T\"\n";
        assert!(keys(text, &EVERYDAY, "blob.open", "alt+win+t").unwrap_err().contains("tune.open"));
        let text = keys(text, &EVERYDAY, "blob.open", "Ctrl+Alt+B").unwrap();
        let (_, plain) = run(&text, &EVERYDAY, |_| flavour("mochi"));
        assert!(!plain.keys.contains_key("tune.open"));
        let (_, c) = run(&text, &EVERYDAY, |_| remove_shortcut(&text, &parse(&text), &EVERYDAY, "tune.open"));
        assert!(!shortcuts(&c).any(|(command, _)| command == "tune.open"));
        assert!(c.keys.contains_key("bar.focus"));
    }

    #[test]
    fn imported_flavours_replace_their_namesake() {
        let file = "name = \"night\"\ndescription = \"Dark and quiet\"\n[glaze]\ncolour = \"dark\"\n";
        let night = flavour::read_file(file).unwrap();
        let (out, c) = run("[glaze]\r\nmotion = false\r\n", &EVERYDAY, |_| import(&night));
        assert_eq!((c.glaze.colour.get_ref().as_str(), c.glaze.motion), ("dark", false));
        assert!(!out.replace("\r\n", "").contains('\n'), "the file keeps its line endings: {out:?}");
        let (out, _) = run(&out, &EVERYDAY, |_| import(&night));
        assert_eq!(out.matches("[flavours.night]").count(), 1, "{out}");
        let (out, c) = run(&out, &EVERYDAY, |_| remove_flavour(&parse(&out), "night"));
        assert!(!out.contains("night") && c.glaze.colour.get_ref() == "wallpaper", "{out}");
    }
}
