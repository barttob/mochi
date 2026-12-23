//! The changes Tune makes to mochi.toml: which key of which table to write, worked out from the parsed settings,
//! for the everyday settings or one profile's changes, and the edited text checked before anything is saved.

use mochi_bits::resolve::resolve;
use mochi_core::command::is_command;
use mochi_core::config::{BLOB, BarConfig, BlobStyle, Config, Edge, PuffPosition, Rail, Screens, Surface, UpdateCheck};
use mochi_core::edit;
use mochi_core::events::PuffKind;
use mochi_core::hotkey::Hotkey;
use mochi_core::profile::valid_name;
use mochi_core::time::LocaleNames;
use toml::Spanned;

/// The Blob's tabs Tune switches, in their usual order.
pub const TABS: [&str; 9] = ["home", "media", "calendar", "weather", "todo", "timers", "world", "clipboard", "pocket"];

/// The Bar Bits Tune switches: those that go at the left, then those at the right, in their usual order.
pub const BAR_BITS: [&str; 8] = ["launcher", "tasks", "window", "tray", "system", "status", "clock", "power"];
const LEFT_BITS: usize = 3;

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

/// One setting Tune changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    /// The Blob's place in the main Bar's centre.
    Blob(bool),
    /// Whether the rest look stays beside activities: `[blob] keep_rest`.
    KeepRest(bool),
    /// One of the Blob's tabs (`TABS`).
    Tab(String, bool),
    /// Puff's pop-ups: off is `show = []`; on brings the default list back.
    Puff(bool),
    /// Pop, the launcher: `[pop] enabled`.
    Pop(bool),
    /// Flip, the window switcher: `[flip] enabled`.
    Flip(bool),
    /// Box, the start menu: `[box] enabled`.
    Box(bool),
    /// Spread, the window overview: `[spread] enabled`.
    Spread(bool),
    /// Snap, the zones: `[snap] enabled`.
    Snap(bool),
    /// One of `BAR_BITS` on the main Bar.
    BarBit(String, bool),
    Choice(Choice, String),
    Motion(bool),
    /// `[fresh] check = "daily"` (true) or `"manual"`; the same in every profile.
    DailyCheck(bool),
    /// Sets the shortcut of a command, adding the entry when it is new.
    Shortcut {
        command: String,
        shortcut: String,
    },
    RemoveShortcut(String),
    /// Moves the entry at `from` (zone, index) of the main Bar to `to`, counted once it has left its place.
    Move {
        from: (usize, usize),
        to: (usize, usize),
    },
    /// Takes the entry at (zone, index) off the main Bar.
    Unplace(usize, usize),
    /// Puts a Bit (or the Blob) at the end of a zone of the main Bar.
    Place(String, usize),
    /// Gives a setting its default back, or in a profile, the everyday value.
    Reset(Setting),
    /// A new profile with its conditions, as typed: a number of screens, a time span and apps, any may be empty.
    AddProfile {
        name: String,
        screens: String,
        time: String,
        apps: String,
    },
    RemoveProfile(String),
    /// Chooses the flavour in use.
    Flavour(String),
    /// Takes away the user's own values that hide the flavour's (`overridden`).
    FlavourLook,
    /// Adds an imported flavour (its `[flavours.<name>]` text, `flavour::config_text`), replacing one of the same
    /// name, and chooses it.
    Import {
        name: String,
        text: String,
    },
    /// Removes an imported flavour, going back to Mochi's own look when it was in use.
    RemoveFlavour(String),
}

/// A setting that can be reset on its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Setting {
    /// The main Bar's zones: where the Blob and every Bit are.
    Zones,
    KeepRest,
    /// The Blob's tabs, with their priority and mute lists.
    Tabs,
    Puff,
    Pop,
    Flip,
    Box,
    Spread,
    Snap,
    Choice(Choice),
    Motion,
    DailyCheck,
    /// One command's shortcut.
    Shortcut(String),
    /// Every shortcut.
    Shortcuts,
}

/// The part of the shell being styled. A Bit's ID is shared by all Bars that display it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum EffectTarget {
    #[default]
    Global,
    Bar(String),
    Bit(String),
    Blob,
    Pop,
    Puff,
}

impl EffectTarget {
    pub fn available(&self, config: &Config) -> bool {
        match self {
            Self::Bar(name) => config.bar.contains_key(name),
            Self::Bit(id) => config.bar.values().flat_map(BarConfig::bit_ids).any(|bit| bit.get_ref() == id),
            _ => true,
        }
    }

    fn table(&self) -> String {
        match self {
            Self::Global => "glaze".into(),
            Self::Bar(name) => format!("glaze.{}", bar_table(name)),
            Self::Bit(id) => format!("glaze.bit.{}", key_name(id)),
            Self::Blob => "glaze.blob".into(),
            Self::Pop => "glaze.pop".into(),
            Self::Puff => "glaze.puff".into(),
        }
    }
}

/// A setting with a few named values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Colour,
    Surface,
    BlobStyle,
    Edge,
    BlobEdge,
    Screens,
    MaxWidth,
    Thickness,
    Margin,
    Radius,
    PuffPosition,
    Rail,
    Blur,
    TintOpacity,
    BorderWidth,
    BorderOpacity,
    BorderColour,
    PillRadius,
    Gap,
    FontSize,
}

impl Choice {
    pub const STYLE: [Self; 10] = [
        Self::Colour,
        Self::Surface,
        Self::BlobStyle,
        Self::Edge,
        Self::BlobEdge,
        Self::MaxWidth,
        Self::Thickness,
        Self::Margin,
        Self::Radius,
        Self::PuffPosition,
    ];

    pub const TARGETED: [Self; 5] =
        [Self::Blur, Self::TintOpacity, Self::BorderWidth, Self::BorderOpacity, Self::BorderColour];
    pub const GLOBAL_ONLY: [Self; 3] = [Self::PillRadius, Self::Gap, Self::FontSize];

    pub fn all() -> impl Iterator<Item = Self> {
        Self::STYLE.into_iter().chain([Self::Screens, Self::Rail]).chain(Self::TARGETED).chain(Self::GLOBAL_ONLY)
    }

    pub fn numeric(self) -> bool {
        matches!(
            self,
            Self::MaxWidth
                | Self::Thickness
                | Self::Margin
                | Self::Radius
                | Self::Blur
                | Self::TintOpacity
                | Self::BorderWidth
                | Self::BorderOpacity
                | Self::PillRadius
                | Self::Gap
                | Self::FontSize
        )
    }

    /// The values offered, with `full` standing for an uncapped width.
    pub fn options(self) -> &'static [&'static str] {
        match self {
            Self::Colour => &["system", "dark", "light", "accent", "wallpaper"],
            Self::Surface | Self::Rail => &["glass", "solid", "transparent"],
            Self::Blur => &["0", "10", "18", "36"],
            Self::TintOpacity => &["0", "40", "68", "100"],
            Self::BorderWidth => &["0", "1", "2", "4"],
            Self::BorderOpacity => &["0", "18", "50", "100"],
            Self::BorderColour => &["auto", "accent", "white", "black"],
            Self::PillRadius => &["0", "6", "10", "20"],
            Self::Gap => &["0", "4", "6", "12"],
            Self::FontSize => &["11", "13", "16", "20"],
            Self::BlobStyle => &["pill", "notch", "hidden"],
            Self::Edge => &["top", "bottom", "left", "right"],
            Self::BlobEdge => &["top", "bottom"],
            Self::Screens => &["all", "main"],
            Self::MaxWidth => &["full", "1200", "1440", "1920"],
            Self::Thickness => &["32", "36", "44", "52"],
            Self::Margin => &["0", "4", "8", "12"],
            Self::Radius => &["0", "6", "12", "18"],
            Self::PuffPosition => &PuffPosition::NAMES,
        }
    }

    /// The global value in use, which may not match any preset.
    pub fn current(self, config: &Config) -> String {
        self.current_for(config, &EffectTarget::Global)
    }

    /// The effective value after layering the flavour and profile, then inheriting unset fields from Global.
    pub fn current_for(self, config: &Config, target: &EffectTarget) -> String {
        let glaze = &config.glaze;
        let effects = match target {
            EffectTarget::Global => None,
            EffectTarget::Bar(name) => glaze.bar.get(name),
            EffectTarget::Bit(id) => glaze.bit.get(id),
            EffectTarget::Blob => Some(&glaze.blob),
            EffectTarget::Pop => Some(&glaze.pop),
            EffectTarget::Puff => Some(&glaze.puff),
        };
        let number =
            |value: Option<&Spanned<f32>>, global: &Spanned<f32>| value.unwrap_or(global).get_ref().to_string();
        match self {
            Self::Colour => glaze.colour.get_ref().clone(),
            Self::Blur => number(effects.and_then(|e| e.blur.as_ref()), &glaze.blur),
            Self::TintOpacity => number(effects.and_then(|e| e.tint_opacity.as_ref()), &glaze.tint_opacity),
            Self::BorderWidth => number(effects.and_then(|e| e.border_width.as_ref()), &glaze.border_width),
            Self::BorderOpacity => number(effects.and_then(|e| e.border_opacity.as_ref()), &glaze.border_opacity),
            Self::BorderColour => {
                effects.and_then(|e| e.border_colour.as_ref()).unwrap_or(&glaze.border_colour).get_ref().clone()
            }
            Self::PillRadius => glaze.radius.get_ref().to_string(),
            Self::Gap => glaze.gap.get_ref().to_string(),
            Self::FontSize => glaze.font_size.get_ref().to_string(),
            Self::Rail => {
                let EffectTarget::Bar(name) = target else { unreachable!("Only Bars have a rail") };
                match config.bar[name].rail {
                    Rail::Glass => "glass",
                    Rail::Solid => "solid",
                    Rail::Transparent => "transparent",
                }
                .into()
            }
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
            Self::BlobEdge => if *config.blob.edge.get_ref() == Edge::Bottom { "bottom" } else { "top" }.into(),
            Self::Screens => match main_bar(config).map_or(Screens::All, |(_, bar)| bar.screens) {
                Screens::All => "all",
                Screens::Main => "main",
            }
            .into(),
            Self::Edge => match main_bar(config).map_or(Edge::Top, |(_, bar)| bar.edge) {
                Edge::Top => "top",
                Edge::Bottom => "bottom",
                Edge::Left => "left",
                Edge::Right => "right",
            }
            .into(),
            Self::MaxWidth => match main_bar(config).map(|(_, bar)| *bar.max_width.get_ref()) {
                None | Some(0.0) => "full".into(),
                Some(width) => width.to_string(),
            },
            Self::Thickness => main_bar(config).map(|(_, bar)| bar.thickness.get_ref().to_string()).unwrap_or_default(),
            Self::Margin => main_bar(config).map(|(_, bar)| bar.margin.get_ref().to_string()).unwrap_or_default(),
            Self::Radius => main_bar(config)
                .and_then(|(_, bar)| bar.radius.as_ref())
                .map_or_else(|| "Auto".into(), |r| r.get_ref().to_string()),
            Self::PuffPosition => config.puff.position.get_ref().clone(),
        }
    }

    /// The table (in the everyday settings) and key it lives in.
    fn place(self, config: &Config, target: &EffectTarget) -> (String, &'static str) {
        match self {
            Self::Colour => ("glaze".into(), "colour"),
            Self::Blur => (target.table(), "blur"),
            Self::TintOpacity => (target.table(), "tint_opacity"),
            Self::BorderWidth => (target.table(), "border_width"),
            Self::BorderOpacity => (target.table(), "border_opacity"),
            Self::BorderColour => (target.table(), "border_colour"),
            Self::PillRadius => ("glaze".into(), "radius"),
            Self::Gap => ("glaze".into(), "gap"),
            Self::FontSize => ("glaze".into(), "font_size"),
            Self::Rail => {
                let EffectTarget::Bar(name) = target else { unreachable!("Only Bars have a rail") };
                (bar_table(name), "rail")
            }
            Self::Surface => ("glaze".into(), "surface"),
            Self::BlobStyle => ("blob".into(), "style"),
            Self::Edge => (main_table(config), "edge"),
            Self::Screens => (main_table(config), "screens"),
            Self::BlobEdge => ("blob".into(), "edge"),
            Self::MaxWidth => (main_table(config), "max_width"),
            Self::Thickness => (main_table(config), "thickness"),
            Self::Margin => (main_table(config), "margin"),
            Self::Radius => (main_table(config), "radius"),
            Self::PuffPosition => ("puff".into(), "position"),
        }
    }
}

/// The main Bar: `bar.main`, else the first one.
pub fn main_bar(config: &Config) -> Option<(&str, &BarConfig)> {
    config.bar.get_key_value("main").or_else(|| config.bar.iter().next()).map(|(name, bar)| (name.as_str(), bar))
}

/// The table of the main Bar (in the everyday settings), its name quoted when it is not a bare key.
fn main_table(config: &Config) -> String {
    bar_table(main_bar(config).map_or("main", |(name, _)| name))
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
    zones(config).iter().any(|ids| ids.iter().any(|i| i == id))
}

pub fn daily_check(config: &Config) -> bool {
    config.fresh.check == UpdateCheck::Daily
}

/// The shortcuts in use, without the ones a profile switched off (`""`).
pub fn shortcuts(config: &Config) -> impl Iterator<Item = (&String, &Spanned<String>)> {
    config.keys.iter().filter(|(_, shortcut)| !shortcut.get_ref().is_empty())
}

/// `text` with `change` made in `scope`, when the result is valid mochi.toml and every Bit in it can be made;
/// otherwise the message to show, and nothing may be written. A file that is already broken must be fixed first.
pub fn apply(text: &str, scope: &Scope, target: &EffectTarget, change: &Edit) -> Result<String, String> {
    let base = Config::parse(text).map_err(|e| format!("Fix this first: {e}"))?;
    let (config, _) = scope.config(text)?;
    let out = edited(text, &base, &config, scope, target, change)?;
    check(&out)?;
    Ok(out)
}

/// Whether `text` is mochi.toml the shell would take: it parses, and the Bits of the everyday settings (as written
/// and over their flavour) and of each profile can be made.
fn check(text: &str) -> Result<(), String> {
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

/// Whether `setting` is written in `scope`, so resetting it would change something. `config` is the scope's.
pub fn is_set(text: &str, config: &Config, scope: &Scope, target: &EffectTarget, setting: &Setting) -> bool {
    match (setting, scope) {
        (Setting::Shortcut(command), Scope::Everyday) => {
            let default = Config::default().keys.get(command).map(|s| s.get_ref().clone());
            default.is_some_and(|d| config.keys.get(command).map(|s| s.get_ref()) != Some(&d))
        }
        (Setting::Shortcuts, _) => edit::remove_table(text, &scope.table("keys")) != text,
        _ => owned(config, scope, target, setting).iter().any(|(table, key)| edit::remove(text, table, key) != text),
    }
}

/// The keys `setting` writes in `scope`, by table.
fn owned(config: &Config, scope: &Scope, target: &EffectTarget, setting: &Setting) -> Vec<(String, String)> {
    let one = |table: &str, key: &str| vec![(scope.table(table), key.to_string())];
    match setting {
        Setting::Zones => ZONES.iter().map(|z| (scope.table(&main_table(config)), z.to_string())).collect(),
        Setting::Tabs => ["bits", "priority", "mute"].iter().map(|k| (scope.table("blob"), k.to_string())).collect(),
        Setting::KeepRest => one("blob", "keep_rest"),
        Setting::Puff => one("puff", "show"),
        Setting::Pop => one("pop", "enabled"),
        Setting::Flip => one("flip", "enabled"),
        Setting::Box => one("box", "enabled"),
        Setting::Spread => one("spread", "enabled"),
        Setting::Snap => one("snap", "enabled"),
        Setting::Choice(choice) => {
            let (table, key) = choice.place(config, target);
            one(&table, key)
        }
        Setting::Motion => one("glaze", "motion"),
        Setting::DailyCheck => vec![("fresh".into(), "check".into())],
        Setting::Shortcut(command) => one("keys", &edit::string(command)),
        Setting::Shortcuts => Vec::new(),
    }
}

/// The keys mochi.toml sets itself (as `(table, key)`) that the flavour in use also sets, so the flavour's value
/// does not show. Shortcuts are left out: a flavour's only add to the user's.
pub fn overridden(text: &str, base: &Config) -> Vec<(String, String)> {
    let Some(flavour) = base.flavours().into_iter().find(|f| f.name == base.flavour_name()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut take = |table: String, key: &str| {
        if edit::remove(text, &table, key) != text {
            out.push((table, key.to_string()));
        }
    };
    fn glaze_keys(table: &str, options: &toml::Table, take: &mut impl FnMut(String, &str)) {
        for (key, value) in options {
            if let Some(children) = value.as_table() {
                glaze_keys(&format!("{table}.{}", key_name(key)), children, take);
            } else {
                take(table.to_string(), key);
            }
        }
    }
    for (table, value) in &flavour.changes {
        let Some(options) = value.as_table() else { continue };
        match table.as_str() {
            "keys" => {}
            "glaze" => glaze_keys(table, options, &mut take),
            "bar" => {
                for name in base.bar.keys() {
                    let table = bar_table(name);
                    options.keys().for_each(|key| take(table.clone(), key));
                }
            }
            "bit" => {
                for (id, bit) in options {
                    let table = format!("bit.{}", key_name(id));
                    bit.as_table().into_iter().flat_map(|b| b.keys()).for_each(|key| take(table.clone(), key));
                }
            }
            _ => options.keys().for_each(|key| take(table.clone(), key)),
        }
    }
    out
}

/// A table key as mochi.toml writes it: bare when it can be, else quoted.
fn key_name(name: &str) -> String {
    if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        name.to_string()
    } else {
        edit::string(name)
    }
}

fn bar_table(name: &str) -> String {
    format!("bar.{}", key_name(name))
}

/// The message with a capital first letter.
fn sentence(message: &str) -> String {
    let mut chars = message.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

fn ids(list: &[Spanned<String>]) -> Vec<String> {
    list.iter().map(|s| s.get_ref().clone()).collect()
}

/// The main Bar's zones (`ZONES`), with their ids; a default Bar's when there is none.
pub fn zones(config: &Config) -> [Vec<String>; 3] {
    let default = BarConfig::default();
    let bar = main_bar(config).map_or(&default, |(_, bar)| bar);
    [ids(&bar.left), ids(&bar.centre), ids(&bar.right)]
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

/// Writes the zones of the main Bar that differ from `before`.
fn write_zones(
    text: &str,
    config: &Config,
    scope: &Scope,
    before: &[Vec<String>; 3],
    after: &[Vec<String>; 3],
) -> String {
    let table = scope.table(&main_table(config));
    let mut out = text.to_string();
    for (i, key) in ZONES.iter().enumerate() {
        if before[i] != after[i] {
            out = edit::set_strings(&out, &table, key, &after[i]);
        }
    }
    out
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
/// end of zone `onto.0` when `onto.1` is past its end. Counted once it has left its place, as `Edit::Move` wants.
pub fn landing(from: (usize, usize), onto: (usize, usize)) -> (usize, usize) {
    if from.0 == onto.0 && from.1 < onto.1 { (onto.0, onto.1 - 1) } else { onto }
}

/// The edited text, not yet checked. `base` is the everyday settings, `config` the scope's.
fn edited(
    text: &str,
    base: &Config,
    config: &Config,
    scope: &Scope,
    target: &EffectTarget,
    change: &Edit,
) -> Result<String, String> {
    let everyday = *scope == Scope::Everyday;
    let mut zone_lists = zones(config);
    let before = zone_lists.clone();
    let set_list =
        |text: &str, table: &str, key: &str, list: &[String]| edit::set_strings(text, &scope.table(table), key, list);
    Ok(match change {
        Edit::Blob(true) if blob_on(config) => text.to_string(),
        Edit::Blob(true) => {
            insert_usual(&mut zone_lists[1], BLOB, &[BLOB]);
            write_zones(text, config, scope, &before, &zone_lists)
        }
        Edit::Blob(false) | Edit::BarBit(_, false) => {
            let id = match change {
                Edit::BarBit(id, _) => id.as_str(),
                _ => BLOB,
            };
            zone_lists.iter_mut().for_each(|list| list.retain(|i| i != id));
            write_zones(text, config, scope, &before, &zone_lists)
        }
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
        // Removing the key only turns a feature on if there is no other layer that could turn it off.
        Edit::Puff(true) if everyday && base.flavour_name() == "mochi" => edit::remove(text, "puff", "show"),
        Edit::Puff(true) => {
            let all: Vec<&str> = PuffKind::ALL.iter().map(|k| k.name()).collect();
            edit::set_strings(text, &scope.table("puff"), "show", &all)
        }
        Edit::Puff(false) => edit::set(text, &scope.table("puff"), "show", "[]"),
        Edit::Pop(on) if config.pop.enabled == *on => text.to_string(),
        Edit::Pop(true) if everyday && base.flavour_name() == "mochi" => edit::remove(text, "pop", "enabled"),
        Edit::Pop(on) => edit::set(text, &scope.table("pop"), "enabled", if *on { "true" } else { "false" }),
        Edit::Flip(on) if config.flip.enabled == *on => text.to_string(),
        Edit::Flip(true) if everyday && base.flavour_name() == "mochi" => edit::remove(text, "flip", "enabled"),
        Edit::Flip(on) => edit::set(text, &scope.table("flip"), "enabled", if *on { "true" } else { "false" }),
        Edit::Box(on) if config.start.enabled == *on => text.to_string(),
        Edit::Box(true) if everyday && base.flavour_name() == "mochi" => edit::remove(text, "box", "enabled"),
        Edit::Box(on) => edit::set(text, &scope.table("box"), "enabled", if *on { "true" } else { "false" }),
        Edit::Spread(on) if config.spread.enabled == *on => text.to_string(),
        Edit::Spread(true) if everyday && base.flavour_name() == "mochi" => edit::remove(text, "spread", "enabled"),
        Edit::Spread(on) => edit::set(text, &scope.table("spread"), "enabled", if *on { "true" } else { "false" }),
        Edit::Snap(on) if config.snap.enabled == *on => text.to_string(),
        Edit::Snap(true) if everyday && base.flavour_name() == "mochi" => edit::remove(text, "snap", "enabled"),
        Edit::Snap(on) => edit::set(text, &scope.table("snap"), "enabled", if *on { "true" } else { "false" }),
        Edit::BarBit(id, true) if bar_bit_on(config, id) => text.to_string(),
        Edit::BarBit(id, true) => {
            let (left, right) = BAR_BITS.split_at(LEFT_BITS);
            if left.contains(&id.as_str()) {
                insert_usual(&mut zone_lists[0], id, left);
            } else {
                insert_usual(&mut zone_lists[2], id, right);
            }
            write_zones(text, config, scope, &before, &zone_lists)
        }
        Edit::Choice(choice, value) => {
            let (table, key) = choice.place(config, target);
            let literal = match choice {
                Choice::MaxWidth if value == "full" => "0".into(),
                _ if choice.numeric() => value
                    .parse::<f32>()
                    .ok()
                    .filter(|n| n.is_finite())
                    .ok_or_else(|| format!("Enter a number for {key}."))?
                    .to_string(),
                _ => edit::string(value),
            };
            edit::set(text, &scope.table(&table), key, &literal)
        }
        Edit::KeepRest(on) => edit::set(text, &scope.table("blob"), "keep_rest", if *on { "true" } else { "false" }),
        Edit::Motion(on) => edit::set(text, &scope.table("glaze"), "motion", if *on { "true" } else { "false" }),
        Edit::DailyCheck(on) => edit::set(text, "fresh", "check", &edit::string(if *on { "daily" } else { "manual" })),
        Edit::Shortcut { command, shortcut } => {
            let command = command.trim();
            if !is_command(command) {
                return Err(format!("'{command}' is not a command. `mochi commands` lists them all."));
            }
            let hotkey = Hotkey::parse(shortcut).map_err(|e| sentence(&e))?;
            for (other, binding) in shortcuts(config) {
                if other != command && Hotkey::parse(binding.get_ref()) == Ok(hotkey) {
                    return Err(format!("{hotkey} is already assigned to {other}."));
                }
            }
            let out = if everyday { with_keys_written(text, base) } else { text.to_string() };
            edit::set(&out, &scope.table("keys"), &edit::string(command), &edit::string(&hotkey.to_string()))
        }
        Edit::RemoveShortcut(command) => {
            // Leaving it out would expose a binding inherited from the everyday settings or a flavour.
            let inherited = !everyday
                || base.flavours().iter().any(|f| {
                    f.name == base.flavour_name()
                        && f.changes.get("keys").and_then(|k| k.get(command.as_str())).is_some()
                });
            let out = if everyday { with_keys_written(text, base) } else { text.to_string() };
            let key = edit::string(command);
            if inherited {
                edit::set(&out, &scope.table("keys"), &key, "\"\"")
            } else {
                edit::remove(&out, "keys", &key)
            }
        }
        Edit::Move { from, to } => {
            let entry = zone_lists.get_mut(from.0).filter(|list| from.1 < list.len()).map(|list| list.remove(from.1));
            let Some(entry) = entry else { return Ok(text.to_string()) };
            let Some(list) = zone_lists.get_mut(to.0) else { return Ok(text.to_string()) };
            list.insert(to.1.min(list.len()), entry);
            write_zones(text, config, scope, &before, &zone_lists)
        }
        Edit::Unplace(zone, index) => {
            if let Some(list) = zone_lists.get_mut(*zone).filter(|list| *index < list.len()) {
                list.remove(*index);
            }
            write_zones(text, config, scope, &before, &zone_lists)
        }
        Edit::Place(id, zone) => {
            let Some(list) = zone_lists.get_mut(*zone) else { return Ok(text.to_string()) };
            list.push(id.clone());
            write_zones(text, config, scope, &before, &zone_lists)
        }
        Edit::Reset(Setting::Shortcut(command)) if everyday => {
            let Some(default) = Config::default().keys.get(command).map(|s| s.get_ref().clone()) else {
                return Ok(text.to_string());
            };
            edit::set(&with_keys_written(text, base), "keys", &edit::string(command), &edit::string(&default))
        }
        Edit::Reset(Setting::Shortcuts) => edit::remove_table(text, &scope.table("keys")),
        Edit::Reset(setting) => owned(config, scope, target, setting)
            .iter()
            .fold(text.to_string(), |out, (table, key)| edit::remove(&out, table, key)),
        Edit::AddProfile { name, screens, time, apps } => {
            let name = name.trim();
            if !valid_name(name) {
                return Err("A profile's name is one word of letters, digits, - and _.".into());
            }
            if base.profile.contains_key(name) {
                return Err(format!("There is already a profile \"{name}\"."));
            }
            let table = format!("profile.{name}");
            let (screens, time) = (screens.trim(), time.trim());
            let apps: Vec<&str> = apps.split(',').map(str::trim).filter(|a| !a.is_empty()).collect();
            if screens.is_empty() && time.is_empty() && apps.is_empty() {
                return Err("A profile needs a number of screens, a time or an app.".into());
            }
            let mut out = text.to_string();
            if !screens.is_empty() {
                let count: u8 = screens.parse().map_err(|_| format!("\"{screens}\" is not a number of screens."))?;
                out = edit::set(&out, &table, "screens", &count.to_string());
            }
            if !time.is_empty() {
                out = edit::set(&out, &table, "time", &edit::string(time));
            }
            if !apps.is_empty() {
                out = edit::set(&out, &table, "apps", &edit::strings(&apps));
            }
            out
        }
        Edit::RemoveProfile(name) => edit::remove_table(text, &format!("profile.{name}")),
        Edit::Flavour(name) if name == "mochi" => edit::remove_root(text, "flavour"),
        Edit::Flavour(name) => edit::set_root(text, "flavour", &edit::string(name)),
        Edit::FlavourLook => {
            overridden(text, base).iter().fold(text.to_string(), |out, (t, k)| edit::remove(&out, t, k))
        }
        Edit::Import { name, text: tables } => {
            let mut out = edit::remove_table(text, &format!("flavours.{name}"));
            let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
            if !out.is_empty() && !out.ends_with(&eol.repeat(2)) {
                out.push_str(eol);
            }
            if text.contains("\r\n") {
                out.push_str(&tables.replace("\r\n", "\n").replace('\n', "\r\n"));
            } else {
                out.push_str(tables);
            }
            edit::set_root(&out, "flavour", &edit::string(name))
        }
        Edit::RemoveFlavour(name) => {
            let out = edit::remove_table(text, &format!("flavours.{name}"));
            if base.flavour_name() == name { edit::remove_root(&out, "flavour") } else { out }
        }
    })
}

/// Without a `[keys]` table the defaults would vanish as soon as one entry is written. Write them from
/// the base config, never from a flavour or profile.
fn with_keys_written(text: &str, base: &Config) -> String {
    let mut out = text.to_string();
    if edit::remove_table(text, "keys") == text {
        for (command, shortcut) in &base.keys {
            out = edit::set(&out, "keys", &edit::string(command), &edit::string(shortcut.get_ref()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::EffectTarget::Global;
    use super::*;

    fn tab_ids(config: &Config) -> Vec<String> {
        ids(&config.blob.bits)
    }

    fn zone(config: &Config, key: &str) -> Vec<String> {
        let i = ZONES.iter().position(|z| *z == key).unwrap();
        zones(config)[i].clone()
    }

    /// Applies `edit` to the everyday settings and returns the text and what it parses to.
    fn run(text: &str, change: Edit) -> (String, Config) {
        run_in(text, &Scope::Everyday, change)
    }

    /// Applies `edit` in `scope` and returns the text and the scope's settings.
    fn run_in(text: &str, scope: &Scope, change: Edit) -> (String, Config) {
        let out = apply(text, scope, &Global, &change).unwrap_or_else(|e| panic!("{change:?}: {e}"));
        let (config, _) = scope.config(&out).unwrap();
        (out, config)
    }

    #[test]
    fn using_flavour_values_only_resets_overlapping_effect_fields() {
        let text = "flavour = 'night'\n[flavours.night.glaze.bit.clock]\nblur = 18\n\
                    [glaze.bit.clock]\nblur = 0\nborder_width = 2\n[glaze.blob]\nblur = 5\n";
        let (_, config) = run(text, Edit::FlavourLook);
        let clock = EffectTarget::Bit("clock".into());
        assert_eq!(Choice::Blur.current_for(&config, &clock), "18");
        assert_eq!(Choice::BorderWidth.current_for(&config, &clock), "2");
        assert_eq!(Choice::Blur.current_for(&config, &EffectTarget::Blob), "5");
    }

    #[test]
    fn from_an_empty_file() {
        let (_, c) = run("", Edit::Blob(false));
        assert!(!blob_on(&c));
        assert_eq!(zone(&c, "centre"), Vec::<String>::new());
        let (_, c) = run("", Edit::Tab("pocket".into(), false));
        assert_eq!(tab_ids(&c), ["home", "media", "calendar", "timers", "clipboard"]);
        let (text, c) = run("", Edit::Puff(false));
        assert!(!puff_on(&c));
        let (_, c) = run(&text, Edit::Puff(true));
        assert!(puff_on(&c) && c.puff == Config::default().puff, "removing the key brings the default back");
        let (text, c) = run("", Edit::Pop(false));
        assert!(!c.pop.enabled);
        let (_, c) = run(&text, Edit::Pop(true));
        assert_eq!(c.pop, Config::default().pop);
        let (text, c) = run("", Edit::Flip(false));
        assert!(!c.flip.enabled);
        let (_, c) = run(&text, Edit::Flip(true));
        assert_eq!(c.flip, Config::default().flip);
        let (text, c) = run("", Edit::Box(false));
        assert!(!c.start.enabled);
        let (_, c) = run(&text, Edit::Box(true));
        assert_eq!(c.start, Config::default().start);
        let (text, c) = run("", Edit::Spread(false));
        assert!(!c.spread.enabled);
        let (_, c) = run(&text, Edit::Spread(true));
        assert_eq!(c.spread, Config::default().spread);
        let (text, c) = run("", Edit::Snap(false));
        assert!(!c.snap.enabled);
        let (_, c) = run(&text, Edit::Snap(true));
        assert_eq!(c.snap, Config::default().snap);
        let (_, c) = run("", Edit::BarBit("clock".into(), false));
        assert_eq!(zone(&c, "right"), ["tray", "system", "status"]);
        assert_eq!(zone(&c, "left"), ["launcher", "tasks"], "other zones keep their defaults");
        let (_, c) = run("", Edit::Choice(Choice::Edge, "bottom".into()));
        assert_eq!(Choice::Edge.current(&c), "bottom");
        let (text, _) = run("", Edit::Choice(Choice::MaxWidth, "1440".into()));
        let (text, c) = run(&text, Edit::Choice(Choice::Thickness, "44".into()));
        assert_eq!(*c.bar["main"].max_width.get_ref(), 1440.0);
        assert_eq!(*c.bar["main"].thickness.get_ref(), 44.0);
        let (_, c) = run(&text, Edit::Choice(Choice::MaxWidth, "full".into()));
        assert_eq!(*c.bar["main"].max_width.get_ref(), 0.0);
        let (_, c) = run("", Edit::Choice(Choice::Surface, "solid".into()));
        assert_eq!(Choice::Surface.current(&c), "solid");
        let (_, c) = run("", Edit::Motion(false));
        assert!(!c.glaze.motion);
        let (text, c) = run("", Edit::KeepRest(true));
        assert!(c.blob.keep_rest);
        let (_, c) = run(&text, Edit::Reset(Setting::KeepRest));
        assert!(!c.blob.keep_rest);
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
        assert_eq!(
            c.keys.keys().collect::<Vec<_>>(),
            ["blob.open", "pop.open", "snap.down", "snap.left", "snap.right", "snap.up"]
        );

        let (_, c) = run("", Edit::Shortcut { command: "blob.open".into(), shortcut: "Ctrl+Alt+B".into() });
        assert_eq!(c.keys["blob.open"].get_ref(), "Ctrl+Alt+B");
        assert_eq!(c.keys.len(), Config::default().keys.len());

        let bad = Edit::Shortcut { command: "blob.dance".into(), shortcut: "Win+D".into() };
        assert!(apply("", &Scope::Everyday, &Global, &bad).unwrap_err().contains("not a command"));
        let bad = Edit::Shortcut { command: "blob.open".into(), shortcut: "K".into() };
        assert!(apply("", &Scope::Everyday, &Global, &bad).unwrap_err().starts_with("A shortcut needs"));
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
        for comment in ["# My Mochi", "# tabs I use", "# focus the Bar", "# easy on the eyes", "# music"] {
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
        assert!(!out.contains("[bar.main]") && out.contains("# just one Bar") && out.contains("# the time"), "{out}");
        assert_eq!(Choice::Edge.current(&c), "bottom");

        let (out, c) = run(&out, Edit::Choice(Choice::Edge, "left".into()));
        assert!(blob_on(&c));
        assert_eq!(Choice::BlobEdge.current(&c), "top");
        let (out, c) = run(&out, Edit::Choice(Choice::BlobEdge, "bottom".into()));
        assert_eq!(Choice::Edge.current(&c), "left");
        assert_eq!(Choice::BlobEdge.current(&c), "bottom");
        let (out, c) = run(&out, Edit::Blob(false));
        assert!(!blob_on(&c));
        let (_, c) = run(&out, Edit::Blob(true));
        assert!(blob_on(&c));
        assert_eq!(Choice::BlobEdge.current(&c), "bottom");
    }

    #[test]
    fn monitor_choice_changes_only_the_main_bar() {
        let text = "[bar.main]\nedge = \"left\"\n[bar.extra]\ncentre = []\n";
        let (text, c) = run(text, Edit::Choice(Choice::Screens, "main".into()));
        assert_eq!(c.bar["main"].screens, Screens::Main);
        assert_eq!(c.bar["extra"].screens, Screens::All);
        assert_eq!(c.bar["main"].edge, Edge::Left);
        let (_, c) = run(&text, Edit::Choice(Choice::Screens, "all".into()));
        assert_eq!(c.bar["main"].screens, Screens::All);
        let (_, c) = run(&text, Edit::Reset(Setting::Choice(Choice::Screens)));
        assert_eq!(c.bar["main"].screens, Screens::All);
    }

    #[test]
    fn keeps_the_last_blob_tab() {
        let text = "[blob]\nbits = [\"timers\"] # only timers\n";
        assert!(apply(text, &Scope::Everyday, &Global, &Edit::Tab("timers".into(), false)).is_err());
        let (out, c) = run(text, Edit::Tab("media".into(), true));
        assert_eq!(tab_ids(&c), ["media", "timers"]);
        let (out, c) = run(&out, Edit::Tab("timers".into(), false));
        assert_eq!(tab_ids(&c), ["media"]);
        let err = apply(&out, &Scope::Everyday, &Global, &Edit::Tab("media".into(), false)).unwrap_err();
        assert!(err.contains("at least one"));
    }

    #[test]
    fn a_broken_file_is_left_alone() {
        let err = apply("[glaze]\nradius = 99\n", &Scope::Everyday, &Global, &Edit::Motion(false)).unwrap_err();
        assert!(err.starts_with("Fix this first: mochi.toml line 2"), "{err}");
    }

    #[test]
    fn bits_that_cannot_be_made_are_refused() {
        // The shell would refuse the whole file: a shortcut names a Bit that is no longer anywhere.
        let text = "[keys]\n\"bit.clock.open\" = \"Win+Alt+C\"\n";
        let refused = apply(text, &Scope::Everyday, &Global, &Edit::BarBit("clock".into(), false)).unwrap_err();
        assert!(refused.contains("names no Bit in use"), "{refused}");
        let refused = apply("", &Scope::Everyday, &Global, &Edit::Place("dragon".into(), 0)).unwrap_err();
        assert!(refused.contains("no Bit \"dragon\""), "{refused}");
    }

    #[test]
    fn usual_places() {
        let mut list = vec!["pocket".to_string(), "mine".to_string()];
        insert_usual(&mut list, "media", &TABS);
        insert_usual(&mut list, "timers", &TABS);
        insert_usual(&mut list, "custom", &TABS);
        assert_eq!(list, ["media", "timers", "pocket", "mine", "custom"]);
    }

    #[test]
    fn moves_bits_between_zones() {
        // Default zones: [launcher, tasks] [blob] [tray, system, status, clock].
        let (text, c) = run("", Edit::Move { from: (2, 3), to: landing((2, 3), (0, 0)) });
        assert_eq!(zones(&c), [vec!["clock", "launcher", "tasks"], vec!["blob"], vec!["tray", "system", "status"]]);
        let (text, c) = run(&text, Edit::Move { from: (0, 0), to: landing((0, 0), (0, 3)) });
        assert_eq!(zone(&c, "left"), ["launcher", "tasks", "clock"], "dropped past the end of its own zone");
        let (text, c) = run(&text, Edit::Unplace(1, 0));
        assert!(!blob_on(&c));
        let (text, c) = run(&text, Edit::Place("blob".into(), 1));
        assert!(blob_on(&c));
        let (_, c) = run(&text, Edit::Place("media".into(), 2));
        assert_eq!(zone(&c, "right"), ["tray", "system", "status", "media"]);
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
    fn resets_one_setting() {
        let text = "[glaze]\ncolour = \"dark\"\nmotion = false\n";
        let (config, _) = Scope::Everyday.config(text).unwrap();
        let colour = Setting::Choice(Choice::Colour);
        assert!(is_set(text, &config, &Scope::Everyday, &Global, &colour));
        assert!(!is_set(text, &config, &Scope::Everyday, &Global, &Setting::Puff));
        let (text, c) = run(text, Edit::Reset(colour.clone()));
        assert_eq!(Choice::Colour.current(&c), "wallpaper");
        assert!(!c.glaze.motion, "the rest stays");
        assert!(!is_set(&text, &c, &Scope::Everyday, &Global, &colour));

        let (text, c) = run("", Edit::Shortcut { command: "blob.open".into(), shortcut: "Ctrl+Alt+B".into() });
        let one = Setting::Shortcut("blob.open".into());
        assert!(is_set(&text, &c, &Scope::Everyday, &Global, &one));
        assert!(!is_set(&text, &c, &Scope::Everyday, &Global, &Setting::Shortcut("pop.open".into())));
        let (text, c) = run(&text, Edit::Reset(one));
        assert_eq!(c.keys["blob.open"].get_ref(), "Win+Alt+O");
        let (text, c) = run(&text, Edit::Shortcut { command: "tune.open".into(), shortcut: "Win+Alt+T".into() });
        assert!(is_set(&text, &c, &Scope::Everyday, &Global, &Setting::Shortcuts));
        let (_, c) = run(&text, Edit::Reset(Setting::Shortcuts));
        assert_eq!(c.keys, Config::default().keys);

        let (text, _) = run("", Edit::BarBit("clock".into(), false));
        let (_, c) = run(&text, Edit::Reset(Setting::Zones));
        assert_eq!(zones(&c), zones(&Config::default()));
    }

    #[test]
    fn profiles_change_only_their_own_tables() {
        let add = Edit::AddProfile {
            name: "laptop".into(),
            screens: "1".into(),
            time: String::new(),
            apps: "code, Teams.exe".into(),
        };
        let (text, _) = run("# mine\n[glaze]\ncolour = \"dark\"\n", add);
        let laptop = Scope::Profile("laptop".into());
        let (text, c) = run_in(&text, &laptop, Edit::Choice(Choice::Colour, "light".into()));
        assert_eq!(Choice::Colour.current(&c), "light");
        let (everyday, _) = Scope::Everyday.config(&text).unwrap();
        assert_eq!(Choice::Colour.current(&everyday), "dark", "the everyday colour stays");
        assert!(text.contains("[profile.laptop.glaze]\ncolour = \"light\""), "{text}");

        // Turning Puff and Pop back on must say so, since leaving it out would keep the everyday value.
        let (text, _) = run(&text, Edit::Pop(false));
        let (text, c) = run_in(&text, &laptop, Edit::Pop(true));
        assert!(c.pop.enabled);
        let (text, c) = run_in(&text, &laptop, Edit::BarBit("clock".into(), false));
        assert!(!bar_bit_on(&c, "clock"));
        assert!(bar_bit_on(&Scope::Everyday.config(&text).unwrap().0, "clock"));
        let (text, c) = run_in(&text, &laptop, Edit::RemoveShortcut("bar.focus".into()));
        assert!(!shortcuts(&c).any(|(command, _)| command == "bar.focus"));
        assert!(Scope::Everyday.config(&text).unwrap().0.keys.contains_key("bar.focus"));

        // Reset in a profile gives back the everyday value.
        let colour = Setting::Choice(Choice::Colour);
        assert!(is_set(&text, &c, &laptop, &Global, &colour));
        let (text, c) = run_in(&text, &laptop, Edit::Reset(colour));
        assert_eq!(Choice::Colour.current(&c), "dark");

        let refused = apply(
            &text,
            &Scope::Everyday,
            &Global,
            &Edit::AddProfile { name: "laptop".into(), screens: "2".into(), time: String::new(), apps: String::new() },
        );
        assert!(refused.unwrap_err().contains("already"));
        let (text, _) = run(&text, Edit::RemoveProfile("laptop".into()));
        assert!(Config::parse(&text).unwrap().profile.is_empty() && !text.contains("profile"), "{text}");
        assert!(text.starts_with("# mine\n"), "{text}");
    }

    #[test]
    fn flavours_lay_under_the_users_own_settings() {
        let sakura = mochi_core::flavour::built_in("sakura").unwrap();
        let colour = sakura.changes["glaze"]["colour"].as_str().unwrap().to_string();
        let text = "# mine\n[glaze]\ncolour = \"dark\" # mine\nmotion = false\n";
        let (out, c) = run(text, Edit::Flavour("sakura".into()));
        assert!(out.starts_with("# mine\n\nflavour = \"sakura\"\n"), "{out}");
        assert_eq!(Choice::Colour.current(&c), "dark", "the user's own colour wins");
        let base = Config::parse(&out).unwrap();
        assert_eq!(overridden(&out, &base), [("glaze".to_string(), "colour".to_string())]);
        let (out, c) = run(&out, Edit::FlavourLook);
        assert_eq!(Choice::Colour.current(&c), colour);
        assert!(!c.glaze.motion, "what the flavour leaves alone stays");
        assert!(overridden(&out, &Config::parse(&out).unwrap()).is_empty());
        let (out, c) = run(&out, Edit::Flavour("mochi".into()));
        assert!(!out.contains("flavour") && Choice::Colour.current(&c) == "wallpaper", "{out}");
    }

    #[test]
    fn explicit_choices_override_a_flavour_without_copying_its_shortcuts() {
        let text = concat!(
            "flavour = \"quiet\"\n[flavours.quiet.pop]\nenabled = false\n",
            "[flavours.quiet.puff]\nshow = []\n[flavours.quiet.keys]\n\"tune.open\" = \"Win+Alt+T\"\n"
        );
        let (text, c) = run(text, Edit::Pop(true));
        assert!(c.pop.enabled);
        let (text, c) = run(&text, Edit::Puff(true));
        assert!(puff_on(&c));
        let conflict = Edit::Shortcut { command: "blob.open".into(), shortcut: "alt+win+t".into() };
        assert!(apply(&text, &Scope::Everyday, &Global, &conflict).unwrap_err().contains("tune.open"));
        let (text, _) = run(&text, Edit::Shortcut { command: "blob.open".into(), shortcut: "Ctrl+Alt+B".into() });
        let (_, plain) = run(&text, Edit::Flavour("mochi".into()));
        assert!(!plain.keys.contains_key("tune.open"));
        let (_, c) = run(&text, Edit::RemoveShortcut("tune.open".into()));
        assert!(!shortcuts(&c).any(|(command, _)| command == "tune.open"));
        assert!(c.keys.contains_key("bar.focus"));
    }

    #[test]
    fn imported_flavours_replace_their_namesake() {
        use mochi_core::flavour;
        let file = "name = \"night\"\ndescription = \"Dark and quiet\"\n[glaze]\ncolour = \"dark\"\n";
        let night = flavour::read_file(file).unwrap();
        let import = Edit::Import { name: night.name.clone(), text: flavour::config_text(&night) };
        let (out, c) = run("[glaze]\r\nmotion = false\r\n", import.clone());
        assert_eq!((Choice::Colour.current(&c), c.glaze.motion), ("dark".to_string(), false));
        assert!(!out.replace("\r\n", "").contains('\n'), "the file keeps its line endings: {out:?}");
        let (out, _) = run(&out, import);
        assert_eq!(out.matches("[flavours.night]").count(), 1, "{out}");
        let (out, c) = run(&out, Edit::RemoveFlavour("night".into()));
        assert!(!out.contains("night") && Choice::Colour.current(&c) == "wallpaper", "{out}");
    }

    #[test]
    fn profiles_need_a_condition_and_a_good_name() {
        let add = |name: &str, screens: &str, time: &str| Edit::AddProfile {
            name: name.into(),
            screens: screens.into(),
            time: time.into(),
            apps: String::new(),
        };
        let refuse = |edit: Edit| apply("", &Scope::Everyday, &Global, &edit).unwrap_err();
        assert!(refuse(add("work", "", "")).contains("needs"));
        assert!(refuse(add("my work", "1", "")).contains("one word"));
        assert!(refuse(add("work", "two", "")).contains("not a number"));
        assert!(refuse(add("work", "", "late")).contains("work"), "the config's own message names the profile");
        let (text, _) = run("", add("evening", "", "20:00-07:00"));
        assert_eq!(Config::parse(&text).unwrap().profiles()[0].name, "evening");
    }
}
