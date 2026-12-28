//! Mochi Tune's settings window: sections of settings drawn from the list of options (`fields`), which edit mochi.toml,
//! with search across all of them, undo, profiles, flavours, updates and crash reports.

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use mochi_bits::resolve::resolve;
use mochi_bits::{KINDS, needs_setup};
use mochi_core::backup::Backup;
use mochi_core::command::{Action, Invocation};
use mochi_core::config::{Config, GlazeConfig, TEMPLATE};
use mochi_core::edit;
use mochi_core::flavour::{self, Flavour};
use mochi_core::profile::{valid_name, value_text};
use mochi_core::time::LocaleNames;
use mochi_fresh::update::Manifest;
use mochi_fresh::{backup, crash, install, update};
use mochi_glaze::{Palette, Rgba, TextSize, Theme, dominants, templates};
use mochi_services::{mods, store};
use mochi_ui::layout::BUTTON_PAD;
use mochi_ui::{Align, HitTarget, Laid, ListItem, Mark, Measure, Node, Tone, glyph};
use mochi_windows::filewatch::FileWatch;
use mochi_windows::fonts::{self, Family};
use mochi_windows::shell;
use mochi_windows::window::{Modifiers, Waker};
use toml::{Spanned, Value};

use crate::dropdown::{Choice, Dropdown, Menu};
use crate::edits::{self, Edit, Place, Scope};
use crate::fields::{self, Field, Kind};
use crate::kit::{App, Flow, Focus, PAD, VK_ESCAPE, VK_TAB, lay_out};

mod page;
mod sections;

use page::{Group, Page};
use sections::{NEW_BITS, RUNS_PAGE, bit_name, shown, strings, word_literal};

/// The widest a line of text may be, DIPs; longer lines are cut.
const LINE: f32 = 640.0;
/// The widest a page gets, DIPs; a wider window leaves room at the right.
const PAGE: f32 = 780.0;
/// Changes Undo can take back.
const MAX_UNDO: usize = 50;
/// Between the parts of a button's argument.
const SEP: char = '\u{1f}';
const VK_F: u16 = 0x46;
const VK_Y: u16 = 0x59;
const VK_Z: u16 = 0x5A;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Section {
    General,
    Look,
    Effects,
    Flavours,
    Bar,
    Blob,
    Bits,
    Mods,
    Pop,
    Box,
    Windows,
    Puff,
    Shortcuts,
    Profiles,
}

impl Section {
    pub const ALL: [Self; 14] = [
        Self::General,
        Self::Look,
        Self::Effects,
        Self::Flavours,
        Self::Bar,
        Self::Blob,
        Self::Bits,
        Self::Mods,
        Self::Pop,
        Self::Box,
        Self::Windows,
        Self::Puff,
        Self::Shortcuts,
        Self::Profiles,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Look => "Look",
            Self::Effects => "Effects",
            Self::Flavours => "Flavours",
            Self::Bar => "Bar",
            Self::Blob => "Blob",
            Self::Bits => "Bits",
            Self::Mods => "Mods",
            Self::Pop => "Pop",
            Self::Box => "Box",
            Self::Windows => "Windows",
            Self::Puff => "Puff",
            Self::Shortcuts => "Shortcuts",
            Self::Profiles => "Profiles",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Self::General => "Starting, updates and the settings file",
            Self::Look => "Colours, shape, text and motion of everything",
            Self::Effects => "Blur, tint and borders, for everything or one part",
            Self::Flavours => "Whole looks, laid under your own settings",
            Self::Bar => "What is on the Bar, and where the Bar is",
            Self::Blob => "The island: its tabs, its shape and what it shows",
            Self::Bits => "The pieces on the Bar and in the Blob, each with its options",
            Self::Mods => "Bits from programs of other people's. None runs before you switch it on here",
            Self::Pop => "The launcher: apps, files, the web, snippets and scripts",
            Self::Box => "The start menu",
            Self::Windows => "Switching windows, seeing them all, and putting them in zones",
            Self::Puff => "What pops up for volume, brightness, Caps Lock and devices",
            Self::Shortcuts => "Keys that work anywhere. Type one, such as Win+Alt+T, and press Enter",
            Self::Profiles => "Settings that change by themselves, by screens, time or the app in front",
        }
    }

    fn icon(self) -> char {
        match self {
            Self::General => glyph::SETTINGS,
            Self::Look => glyph::COLOUR,
            Self::Effects => glyph::BRIGHTNESS,
            Self::Flavours => glyph::PICTURE,
            Self::Bar => glyph::TRAY,
            Self::Blob => glyph::POCKET,
            Self::Bits => glyph::ALL_APPS,
            Self::Mods => glyph::TERMINAL,
            Self::Pop => glyph::SEARCH,
            Self::Box => glyph::APP,
            Self::Windows => glyph::RESTORE,
            Self::Puff => glyph::VOLUME,
            Self::Shortcuts => glyph::KEYBOARD,
            Self::Profiles => glyph::PERSON,
        }
    }

    fn index(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    /// The section `step` places away, wrapping around.
    fn step(self, step: i32) -> Self {
        let count = Self::ALL.len() as i32;
        Self::ALL[(self.index() as i32 + step).rem_euclid(count) as usize]
    }

    /// Whether its settings belong to the scope being edited (the everyday ones or a profile's).
    fn scoped(self) -> bool {
        !matches!(self, Self::General | Self::Flavours | Self::Mods | Self::Profiles)
    }
}

/// The part of the shell whose effects show.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
    Everything,
    Bar(String),
    Blob,
    Pop,
    Puff,
    Bit(String),
}

impl Target {
    fn name(&self) -> String {
        match self {
            Self::Everything => "Everything".into(),
            Self::Bar(name) => format!("Bar {name}"),
            Self::Blob => "Blob".into(),
            Self::Pop => "Pop".into(),
            Self::Puff => "Puff".into(),
            Self::Bit(id) => bit_name(id),
        }
    }

    fn table(&self) -> Vec<String> {
        let names: &[&str] = match self {
            Self::Everything => &["glaze"],
            Self::Bar(name) => &["glaze", "bar", name],
            Self::Blob => &["glaze", "blob"],
            Self::Pop => &["glaze", "pop"],
            Self::Puff => &["glaze", "puff"],
            Self::Bit(id) => &["glaze", "bit", id],
        };
        names.iter().map(|name| name.to_string()).collect()
    }

    fn id(&self) -> String {
        self.table().join(&SEP.to_string())
    }

    fn from_id(id: &str) -> Self {
        match id.split(SEP).collect::<Vec<_>>()[..] {
            [_, "bar", name] => Self::Bar(name.into()),
            [_, "bit", id] => Self::Bit(id.into()),
            [_, "blob"] => Self::Blob,
            [_, "pop"] => Self::Pop,
            [_, "puff"] => Self::Puff,
            _ => Self::Everything,
        }
    }
}

/// An item that can be dragged: a Bit in a zone of the Bar shown, or a tab of the Blob. Past the last one is the end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Bar(usize, usize),
    Tab(usize),
}

impl Spot {
    fn key(self) -> String {
        match self {
            Self::Bar(zone, index) => format!("{zone}:{index}"),
            Self::Tab(index) => format!("tab:{index}"),
        }
    }

    fn parse(key: &str) -> Option<Self> {
        let (zone, index) = key.split_once(':')?;
        let index = index.parse().ok()?;
        if zone == "tab" { Some(Self::Tab(index)) } else { Some(Self::Bar(zone.parse().ok()?, index)) }
    }

    /// Whether the two are in the same list, so that one can move to the other.
    fn beside(self, other: Self) -> bool {
        matches!((self, other), (Self::Bar(..), Self::Bar(..)) | (Self::Tab(_), Self::Tab(_)))
    }

    fn is_end(self) -> bool {
        matches!(self, Self::Bar(_, usize::MAX) | Self::Tab(usize::MAX))
    }
}

/// Where looking for and fetching an update stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Updating {
    Idle,
    Checking,
    UpToDate,
    Failed(String),
    Found(Manifest),
    Downloading,
}

/// Results from background workers.
enum Done {
    Wallpaper(Option<[Rgba; 2]>),
    Checked(Result<Option<Manifest>, String>),
    Downloaded(Result<PathBuf, String>),
    /// The installed fonts, for the option at this place.
    Fonts(String, Result<Vec<Family>, String>),
    /// A Mod came, went or changed, or is doing better or worse.
    Mods,
    /// The backup the user chose, or none.
    Picked(Result<Option<Backup>, String>),
    /// Where the files a restored backup replaced are kept.
    Restored(Result<PathBuf, String>),
}

/// One saved change: mochi.toml before and after it, and what it was.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Step {
    label: String,
    before: String,
    after: String,
}

/// A flavour file opened for import, waiting for the user to say yes.
struct Review {
    flavour: Flavour,
    /// Every command it would run and address it would reach.
    runs: Vec<String>,
    /// Which page of `runs` shows.
    page: usize,
    /// An imported flavour of the same name is there already.
    replaces: bool,
}

/// A backup opened to restore: waiting for the user to say yes, or `working`.
struct Restoring {
    backup: Backup,
    /// Every command its settings would run and address they would reach.
    runs: Vec<String>,
    page: usize,
    working: bool,
}

/// The theme a `[glaze]` table gives with Windows' own colours and the wallpaper's, once known.
pub type ThemeFor = Box<dyn Fn(&GlazeConfig, Option<[Rgba; 2]>) -> Theme>;

/// Writes a new file, numbering it from 2 when the name is taken. Keep the exclusive handle until written.
fn new_file(folder: &Path, stem: &str, extension: &str, text: &str) -> io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    for n in 1.. {
        let name = if n == 1 { format!("{stem}.{extension}") } else { format!("{stem}-{n}.{extension}") };
        let path = folder.join(name);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                if let Err(e) = file.write_all(text.as_bytes()) {
                    drop(file);
                    let _ = std::fs::remove_file(path);
                    return Err(e);
                }
                return Ok(path);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    unreachable!("some number is free")
}

/// The names of the sets of windows Snap keeps.
fn saved_sets() -> Vec<String> {
    let text = store::state_dir().and_then(|dir| std::fs::read_to_string(dir.join("snap.txt"))).unwrap_or_default();
    mochi_core::snap::parse_workspaces(&text).into_iter().map(|set| set.name).collect()
}

/// Where Windows Terminal reads Mochi's colour scheme from: its fragments folder for other apps.
fn terminal_fragment() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(local).join("Microsoft\\Windows Terminal\\Fragments\\MochiShell\\mochi.json"))
}

/// `text` with its first letter capitalised.
fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// The paragraph cut into lines of at most `width` characters, at spaces.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    lines
}

fn command(name: &str, arg: impl Into<String>) -> Action {
    Action::Command(Invocation::with_arg(name, arg))
}

/// The parts of a button's argument as one text.
fn args(parts: &[&str]) -> String {
    parts.join(&SEP.to_string())
}

fn line(text: &str) -> Node {
    Node::text(text).max_width(LINE).into()
}

fn button(text: &str, action: Action, filled: bool) -> Node {
    let button =
        Node::Button { content: Box::new(Node::text(text).into()), action, label: text.into(), filled, on: None };
    if filled { button } else { Node::raised(button) }
}

/// A choice in a strip of a few (`Node::segments`): filled while it is the one in use.
fn segment(text: &str, label: String, action: Action, on: bool) -> Node {
    Node::Button { content: Box::new(Node::text(text).into()), action, label, filled: on, on: Some(on) }
}

/// A choice that stands on its own, with a back also while it is not the one in use.
fn chip(text: &str, label: String, action: Action, on: bool) -> Node {
    let chip = segment(text, label, action, on);
    if on { chip } else { Node::raised(chip) }
}

/// Between chips and tiles, DIPs.
const CHIPS: f32 = 6.0;

fn chips(children: Vec<Node>) -> Node {
    Node::Wrap { children, gap: Some(CHIPS) }
}

/// How wide each of many buttons is in `room`, so that they line up in columns.
fn tile_width(room: f32) -> f32 {
    let columns = ((room + CHIPS) / (150.0 + CHIPS)).floor().max(1.0);
    ((room - CHIPS * (columns - 1.0)) / columns).floor()
}

/// A button `width` DIPs wide with `content` at its left.
fn tile(width: f32, content: Node, label: String, action: Action, on: Option<bool>) -> Node {
    let content = Box::new(lane(width - 2.0 * BUTTON_PAD, content));
    let filled = on == Some(true);
    let button = Node::Button { content, action, label, filled, on };
    if filled { button } else { Node::raised(button) }
}

fn icon_button(icon: char, label: String, action: Action) -> Node {
    let (size, tone) =
        if icon == glyph::CLOSE { (TextSize::Caption, Tone::Muted) } else { (TextSize::Body, Tone::Normal) };
    Node::button(Node::icon_sized(icon, size, tone), label, action)
}

/// `node` in a column at least `width` wide, so the rows below each other line up.
fn lane(width: f32, node: Node) -> Node {
    let strut = Node::Row { children: vec![Node::Spacer(0.0), Node::Spacer(0.0)], gap: Some(width) };
    Node::Column { children: vec![strut, node], gap: Some(0.0), align: Align::Start }
}

/// The looks of the Bits of `config` (parsed from `text`), and of Mochi's other Bits, by id, with their sample data and
/// nothing in them to press. Bits that cannot be made are left out and shown by name.
fn looks(config: &Config, text: &str, locale: &LocaleNames) -> BTreeMap<String, Node> {
    let mut every = config.clone();
    if let Some(bar) = every.bar.values_mut().next() {
        let used: Vec<String> = config.bar.values().flat_map(|b| b.bit_ids()).map(|id| id.get_ref().clone()).collect();
        let spare = KINDS.iter().map(|kind| kind.name.to_string()).filter(|name| !needs_setup(name) && name != "home");
        let own = config.bit.keys().filter(|id| !KINDS.iter().any(|kind| kind.name == *id)).cloned();
        bar.right.extend(spare.chain(own).filter(|id| !used.contains(id)).map(|id| Spanned::new(0..0, id)));
    }
    let Ok(specs) = resolve(&every, text, locale).or_else(|_| resolve(config, text, locale)) else {
        return BTreeMap::new();
    };
    let mut looks = BTreeMap::new();
    for (id, spec) in &specs {
        let Ok(mut bit) = spec.create(locale) else { continue };
        for event in (spec.kind.sample)() {
            bit.update(&event);
        }
        let mut look = bit.closed().inert();
        if needs_setup(spec.kind.name) {
            // Nothing has run, so there is nothing to show but its name.
            look = Node::text(bit_name(id)).into();
        }
        if look.texts().is_empty() {
            // An icon alone, or nothing yet: say which Bit it is.
            look = Node::row([look, Node::text(bit_name(id)).tone(Tone::Muted).into()]);
        }
        looks.insert(id.clone(), look);
    }
    looks
}

pub(crate) struct Settings {
    path: PathBuf,
    /// mochi.toml's text when last read.
    text: String,
    /// The everyday settings, for the list of profiles.
    base: Config,
    /// The settings in the scope being edited.
    config: Config,
    /// The same as written, laid over the flavour and under the profile, so an option can be looked up by its place.
    values: toml::Table,
    scope: Scope,
    target: Target,
    /// The Bar whose options show.
    bar: String,
    /// The Bit whose page shows in Bits; None for the list of them all.
    bit: Option<String>,
    /// What a new Bit would be, one of `NEW_BITS`.
    new_kind: String,
    /// What is wrong with mochi.toml when it cannot be read or does not parse.
    broken: Option<String>,
    section: Section,
    /// The last change's problem, shown until the next change.
    message: Option<String>,
    /// Whether Mochi starts at sign-in; None when it is not installed.
    sign_in: Option<bool>,
    /// What is typed in text fields and not saved yet, by field.
    drafts: BTreeMap<String, String>,
    /// What the search field holds; while it is not empty, matching settings show instead of the section.
    query: String,
    focus: Option<Focus>,
    /// A list to drop down.
    menu: Option<Menu>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The item chosen in the Bar's layout or among the Blob's tabs, for moving it with buttons.
    selected: Option<Spot>,
    /// The end of the zone or the tabs that the Bits there still are can be added to; they show while it is set.
    adding: Option<Spot>,
    /// Each Bit's look, with sample data.
    looks: BTreeMap<String, Node>,
    locale: LocaleNames,
    themes: ThemeFor,
    window: Palette,
    wallpaper: Option<[Rgba; 2]>,
    sampling: bool,
    review: Option<Review>,
    restoring: Option<Restoring>,
    /// The backup made last, to show it in Explorer.
    backed_up: Option<PathBuf>,
    /// The last file Tune wrote for the user (an export, a colour template), to show in Explorer.
    saved: Option<PathBuf>,
    /// What the last action did, when there is more to say than the window shows.
    notice: Option<String>,
    updating: Updating,
    reports: Vec<crash::Report>,
    /// The names of the sets of windows saved with Snap.
    sets: Vec<String>,
    /// The Mods there are, and how those on screen are doing.
    mods: Vec<mods::Found>,
    running: Vec<mods::Report>,
    /// Follow both once the Mods have been looked at.
    watches: Vec<FileWatch>,
    waker: Option<Waker>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
}

impl Settings {
    /// Settings for mochi.toml at `path`, nothing read yet; Bits' looks use `locale`, previews and colour templates
    /// `themes`.
    pub fn new(path: PathBuf, locale: LocaleNames, themes: ThemeFor) -> Self {
        let (tx, rx) = mpsc::channel();
        let window = themes(&GlazeConfig::default(), None).palette;
        Self {
            path,
            window,
            themes,
            wallpaper: None,
            sampling: false,
            text: String::new(),
            base: Config::default(),
            config: Config::default(),
            values: toml::Table::new(),
            scope: Scope::Everyday,
            target: Target::Everything,
            bar: "main".into(),
            bit: None,
            new_kind: NEW_BITS[0].0.into(),
            broken: None,
            section: Section::General,
            message: None,
            sign_in: None,
            drafts: BTreeMap::new(),
            query: String::new(),
            focus: None,
            menu: None,
            undo: Vec::new(),
            redo: Vec::new(),
            selected: None,
            adding: None,
            looks: BTreeMap::new(),
            locale,
            review: None,
            restoring: None,
            backed_up: None,
            saved: None,
            notice: None,
            updating: Updating::Idle,
            reports: Vec::new(),
            sets: Vec::new(),
            mods: Vec::new(),
            running: Vec::new(),
            watches: Vec::new(),
            waker: None,
            tx,
            rx,
        }
    }

    /// mochi.toml's text; a missing file is the one an install would write.
    fn read(&self) -> Result<String, String> {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => Ok(text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(TEMPLATE.into()),
            Err(e) => Err(format!("Cannot read mochi.toml: {e}")),
        }
    }

    /// Switching away to look something up must not discard what is typed and not saved.
    fn reload(&mut self, initial: bool) {
        match self.read() {
            Ok(text) if initial || text != self.text => self.external(text),
            Ok(text) if self.broken.is_some() => self.take(text),
            Ok(_) => {}
            Err(e) => self.broken = Some(e),
        }
        self.sign_in = install::installed_exe().map(|_| install::start_at_sign_in());
        self.reports = crash::reports();
        self.sets = saved_sets();
        self.look_at_mods();
    }

    fn look_at_mods(&mut self) {
        self.mods = mods::find();
        self.running = mods::reports();
    }

    /// Follows the Mods folder and the Mods' reports from now on.
    fn watch_mods(&mut self) {
        let Some(waker) = self.waker.filter(|_| self.watches.is_empty()) else { return };
        for folder in [mods::folder(), mods::reports_folder()].into_iter().flatten() {
            let tx = self.tx.clone();
            let changed = move || {
                if tx.send(Done::Mods).is_ok() {
                    waker.wake();
                }
            };
            self.watches.extend(FileWatch::folder(&folder, changed));
        }
        self.look_at_mods();
    }

    /// The Mod called `name`, with the terms the window shows for it.
    fn terms_shown(&self, name: &str) -> Option<&mochi_core::mods::Terms> {
        let found = self.mods.iter().find(|found| found.name == name)?;
        found.manifest.as_ref().ok().map(|manifest| &manifest.terms)
    }

    /// Bits of the user's own that show the Mod `name`.
    fn bits_of(&self, name: &str) -> impl Iterator<Item = &String> {
        self.base.bit.iter().filter_map(move |(id, table)| {
            let is = |key: &str, text: &str| table.get_ref().get(key).and_then(Value::as_str) == Some(text);
            (is("type", "mod") && is("mod", name)).then_some(id)
        })
    }

    /// Positions, import warnings and undo steps only apply to the file they were shown for.
    fn external(&mut self, text: String) {
        self.undo.clear();
        self.redo.clear();
        self.review = None;
        self.take(text);
    }

    /// Shows the settings in `text`.
    fn take(&mut self, text: String) {
        self.selected = None;
        self.text = text;
        self.base = Config::default();
        self.config = Config::default();
        self.values.clear();
        match Config::parse(&self.text) {
            Ok(base) => self.base = base,
            Err(e) => {
                self.broken = Some(e.to_string());
                self.looks.clear();
                return;
            }
        }
        if let Scope::Profile(name) = &self.scope
            && !self.base.profile.contains_key(name)
        {
            self.scope = Scope::Everyday;
            self.drafts.clear();
        }
        match self.scope.config(&self.text) {
            Ok((config, scoped)) => {
                self.looks = looks(&config, &scoped, &self.locale);
                self.config = config;
                self.values = scoped.parse().unwrap_or_default();
                // The profiles' own conditions are not among the settings they change.
                let mut whole: toml::Table = self.text.parse().unwrap_or_default();
                self.values.extend(whole.remove("profile").map(|profiles| ("profile".to_string(), profiles)));
                self.broken = None;
            }
            Err(e) => {
                self.config = self.base.clone();
                self.broken = Some(e);
            }
        }
        // What was being looked at may be gone.
        if !self.config.bar.contains_key(&self.bar) {
            self.bar = edits::main_bar(&self.config);
        }
        if self.bit.as_ref().is_some_and(|bit| !self.bit_ids().any(|id| id == *bit)) {
            self.bit = None;
        }
        let gone = match &self.target {
            Target::Bar(name) => !self.config.bar.contains_key(name),
            Target::Bit(id) => !self.config.bar.values().any(|bar| bar.bit_ids().any(|other| other.get_ref() == id)),
            _ => false,
        };
        if gone {
            self.target = Target::Everything;
        }
        self.refresh_colours();
    }

    /// The kind of the Bit `id`.
    fn kind_of(&self, id: &str) -> String {
        self.values
            .get("bit")
            .and_then(|bits| bits.get(id)?.get("type")?.as_str())
            .map_or_else(|| id.to_string(), String::from)
    }

    fn written(&self, path: &[String]) -> Option<&Value> {
        let (first, rest) = path.split_first()?;
        rest.iter().try_fold(self.values.get(first)?, |value, name| value.get(name))
    }

    /// What `field` at `place` is now: as written, as everything else has it, or its default; None when it has none.
    fn value(&self, place: &Place, field: &Field) -> Option<Value> {
        if let Some(value) = self.written(&place.0) {
            return Some(value.clone());
        }
        if place.0[0] == "glaze" && place.0.len() > 2 {
            return self.value(&Place::new(&["glaze"], field.key), field);
        }
        let default = format!("value = {}", field.default);
        default.parse::<toml::Table>().ok()?.remove("value")
    }

    /// The names and texts of a table of the user's own.
    fn table(&self, path: &[String]) -> BTreeMap<String, String> {
        let table = self.written(path).and_then(Value::as_table);
        table.into_iter().flatten().map(|(name, value)| (name.clone(), shown(value))).collect()
    }

    /// The colours a `[glaze]` with this `colour` gives.
    fn palette_named(&self, colour: &str) -> Palette {
        self.palette_for(&GlazeConfig { colour: Spanned::new(0..0, colour.into()), ..GlazeConfig::default() })
    }

    fn palette_for(&self, glaze: &GlazeConfig) -> Palette {
        self.theme_for(glaze).palette
    }

    /// What the shell makes of `glaze`.
    fn theme_for(&self, glaze: &GlazeConfig) -> Theme {
        (self.themes)(glaze, self.wallpaper)
    }

    fn refresh_colours(&mut self) {
        let mode = self.config.glaze.colour.get_ref().as_str();
        if (mode == "wallpaper" || matches!(self.section, Section::Look | Section::Flavours))
            && self.wallpaper.is_none()
            && !self.sampling
            && let Some(waker) = self.waker
        {
            let tx = self.tx.clone();
            self.sampling = std::thread::Builder::new()
                .name("mochi-tune-wallpaper".into())
                .spawn(move || {
                    let colour = mochi_windows::colours::wallpaper_pixels().as_deref().and_then(dominants);
                    let _ = tx.send(Done::Wallpaper(colour));
                    waker.wake();
                })
                .is_ok();
        }
        let shell = self.palette_for(&self.config.glaze);
        self.window = if mode.starts_with('#') {
            let system = self.palette_for(&GlazeConfig::default());
            let window = Palette::toned(system.scheme, shell.surface.with_alpha(255));
            if self.config.glaze.accent.get_ref() == "auto" { window } else { window.with_accent(shell.accent) }
        } else {
            shell
        };
    }

    /// Makes a change to mochi.toml when the result is valid, else shows why not. Says whether it was made; one that
    /// changes the file can be undone.
    fn change(&mut self, edit: Result<Edit, String>) -> bool {
        let result = edit.and_then(|edit| {
            let before = self.read()?;
            if before != self.text {
                // In particular, a position on the Bar may now refer to a different Bit.
                self.external(before);
                return Err("mochi.toml changed outside Tune. Review the new settings and try again.".into());
            }
            let after = edits::apply(&before, &edit)?;
            if after != before {
                write_atomically(&self.path, &after).map_err(|e| format!("Cannot save mochi.toml: {e}"))?;
            }
            Ok((edit, before, after))
        });
        match result {
            Ok((edit, before, after)) => {
                self.message = None;
                self.notice = None;
                if before != after {
                    self.take(after.clone());
                    self.undo.push(Step { label: edit.label, before, after });
                    if self.undo.len() > MAX_UNDO {
                        self.undo.remove(0);
                    }
                    self.redo.clear();
                }
                true
            }
            Err(e) => {
                self.message = Some(e);
                false
            }
        }
    }

    /// Takes back the last change (or, with `redo`, makes the last one taken back again), as long as mochi.toml
    /// is still as Tune left it.
    fn restore(&mut self, redo: bool) {
        let history = if redo { &self.redo } else { &self.undo };
        let Some(step) = history.last() else { return };
        let (expected, wanted) = if redo { (&step.before, &step.after) } else { (&step.after, &step.before) };
        let current = match self.read() {
            Ok(current) => current,
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        if current != *expected {
            self.external(current);
            self.message = Some("Tune cannot undo or redo: mochi.toml was changed outside Tune.".into());
            return;
        }
        if let Err(e) = write_atomically(&self.path, wanted) {
            self.message = Some(format!("Cannot save mochi.toml: {e}"));
            return;
        }
        self.message = None;
        self.notice = None;
        self.review = None;
        self.take(wanted.clone());
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        to.push(from.pop().expect("history step just restored"));
    }

    fn open_section(&mut self, section: Section) {
        self.section = section;
        self.bit = None;
        self.selected = None;
        self.adding = None;
        self.focus = Some(Focus::Top);
        self.message = None;
        self.notice = None;
        self.query.clear();
        if section == Section::Look {
            self.refresh_colours();
        }
        if section == Section::Mods {
            self.watch_mods();
        }
        if section == Section::General {
            crash::mark_seen();
            self.reports = crash::reports();
        }
    }

    fn back_up(&mut self) {
        if self.broken.is_some() {
            self.message =
                Some("Correct the mistake in mochi.toml first: a backup of it could not be restored.".into());
            return;
        }
        match backup::make(&self.path) {
            Ok(path) => {
                self.notice = Some("Backed up. Take the file to the other PC and restore it there in Tune.".into());
                self.backed_up = Some(path);
                self.message = None;
            }
            Err(e) => self.message = Some(format!("Cannot back up: {e}")),
        }
    }

    /// Runs `work` away from the window and hears what came of it in `woke`.
    fn off_thread(&mut self, name: &str, work: impl FnOnce() -> Done + Send + 'static) -> bool {
        let (Some(waker), tx) = (self.waker, self.tx.clone()) else { return false };
        let spawned = std::thread::Builder::new().name(name.into()).spawn(move || {
            let _ = tx.send(work());
            waker.wake();
        });
        self.message = spawned.as_ref().err().map(|e| format!("Cannot do that now: {e}"));
        spawned.is_ok()
    }

    fn pick_backup(&mut self) {
        self.off_thread("mochi-tune-pick", || {
            let picked = shell::pick_file("Restore a backup of Mochi", "Mochi backup", "*.toml");
            Done::Picked(picked.map_err(|e| e.to_string()).and_then(|path| path.map(|p| backup::open(&p)).transpose()))
        });
    }

    fn picked(&mut self, picked: Result<Option<Backup>, String>) {
        self.notice = None;
        match picked {
            Ok(Some(backup)) => {
                self.message = None;
                self.restoring = Some(Restoring { runs: backup.runs(), backup, page: 0, working: false });
                self.open_section(Section::General);
            }
            Ok(None) => {}
            Err(e) => self.message = Some(format!("Cannot restore that file: {e}")),
        }
    }

    fn restore_backup(&mut self) {
        let Some(restoring) = self.restoring.as_mut().filter(|r| !r.working) else { return };
        restoring.working = true;
        let (config, chosen) = (self.path.clone(), restoring.backup.clone());
        if !self.off_thread("mochi-tune-restore", move || Done::Restored(backup::restore(&config, &chosen))) {
            self.restoring = None;
        }
    }

    fn restored(&mut self, restored: Result<PathBuf, String>) {
        self.restoring = None;
        self.reload(false);
        match restored {
            Ok(before) => {
                self.message = None;
                self.notice = Some(format!("Restored. What you had is in {}", before.display()));
            }
            Err(e) => self.message = Some(format!("Cannot restore: {e}")),
        }
    }

    fn check_for_updates(&mut self) {
        let (Some(waker), tx) = (self.waker, self.tx.clone()) else { return };
        self.updating = Updating::Checking;
        let spawned = std::thread::Builder::new().name("mochi-update-check".into()).spawn(move || {
            let _ = tx.send(Done::Checked(update::check()));
            waker.wake();
        });
        if let Err(e) = spawned {
            self.updating = Updating::Failed(e.to_string());
        }
    }

    /// Reads the installed fonts, to drop them down for the option at the place `id`.
    fn list_fonts(&mut self, id: String) {
        let (Some(waker), tx) = (self.waker, self.tx.clone()) else { return };
        let spawned = std::thread::Builder::new().name("mochi-tune-fonts".into()).spawn(move || {
            let _ = tx.send(Done::Fonts(id, fonts::installed().map_err(|e| e.to_string())));
            waker.wake();
        });
        self.message = spawned.err().map(|e| format!("Cannot list the fonts: {e}"));
    }

    /// The list of `families` for the option at the place `id`, each name in its own font.
    fn font_menu(&self, id: &str, families: Vec<Family>) -> Option<Menu> {
        let (place, field) = self.field_at(id)?;
        let now = self.value(&place, field).as_ref().map(shown).unwrap_or_default().to_lowercase();
        let chosen = families.iter().position(|family| family.name.to_lowercase() == now);
        let choices = families.into_iter().map(|Family { name, symbols }| Choice {
            action: command("pick", args(&[id, &name])),
            font: (!symbols).then(|| name.clone()),
            text: name,
        });
        Some(Menu { anchor: command("fonts", id), hint: "Type to find a font", choices: choices.collect(), chosen })
    }

    fn install_update(&mut self) {
        let Updating::Found(manifest) = &self.updating else { return };
        let (Some(waker), tx, manifest) = (self.waker, self.tx.clone(), manifest.clone()) else { return };
        self.updating = Updating::Downloading;
        let spawned = std::thread::Builder::new().name("mochi-update-download".into()).spawn(move || {
            let _ = tx.send(Done::Downloaded(update::download(&manifest)));
            waker.wake();
        });
        if let Err(e) = spawned {
            self.updating = Updating::Failed(e.to_string());
        }
    }

    fn folder(&self, name: &str) -> PathBuf {
        self.path.parent().unwrap_or(Path::new(".")).join(name)
    }

    /// What is typed in a field that adds something.
    fn typed(&self, key: &str) -> String {
        self.drafts.get(key).map(|text| text.trim().to_string()).unwrap_or_default()
    }

    fn field_at(&self, id: &str) -> Option<(Place, &'static Field)> {
        let place = Place::from_id(id)?;
        let field = fields::find(&place.0, |bit| self.kind_of(bit))?;
        Some((place, field))
    }

    /// Writes `text`, typed or chosen, at the place `id`.
    fn write(&mut self, id: &str, text: &str) {
        let Some((place, field)) = self.field_at(id) else { return };
        let text = text.trim();
        let label = format!("{}: {text}", field.name);
        let edit = match field.kind {
            _ if field == &fields::ENTRY || field == &fields::ZONE => {
                let web = self.written(place.path()).is_some();
                edits::set_entry(&self.scope, &place, text, web)
            }
            Kind::Text(_) | Kind::Number { zero: None, .. } if text.is_empty() => {
                Ok(edits::reset(&self.scope, &[place], format!("Reset {}", field.name)))
            }
            Kind::Text(_) if ["source", "file", "url"].contains(&field.key) => {
                Ok(edits::set_source(&self.scope, &place, &edit::string(text), label))
            }
            Kind::Switch => Ok(edits::set(&self.scope, &place, text, label)),
            Kind::Number { .. } => match if text.is_empty() { Ok(0.0) } else { text.parse::<f32>() } {
                Ok(number) if number.is_finite() => Ok(edits::set(&self.scope, &place, &number.to_string(), label)),
                _ => Err(format!("\"{text}\" is not a number.")),
            },
            _ => Ok(edits::set(&self.scope, &place, &edit::string(text), label)),
        };
        if self.change(edit) {
            self.drafts.remove(id);
        }
    }

    /// Puts `word` in the list at the place `id`, or takes it out; options with a usual order keep it.
    fn toggle(&mut self, id: &str, word: &str) {
        let (list, order): (Vec<String>, &[(&str, &str)]) = match self.field_at(id) {
            Some((place, field)) => match field.kind {
                Kind::Several(options) => (strings(self.value(&place, field).as_ref()), options),
                _ => return,
            },
            // The Blob's lists of tabs are in no list of options: its tabs show them.
            None if id == Place::new(&["blob"], "priority").id() => (edits::ids(&self.config.blob.priority), &[]),
            None => (edits::ids(&self.config.blob.mute), &[]),
        };
        let Some(place) = Place::from_id(id) else { return };
        let mut now: Vec<String> = list.iter().filter(|other| *other != word).cloned().collect();
        let label = format!("{} {}", capital(word), if now.len() < list.len() { "off" } else { "on" });
        if now.len() == list.len() {
            let order: Vec<&str> = order.iter().map(|(word, _)| *word).collect();
            edits::insert_usual(&mut now, word, &order);
        }
        let selected = self.selected;
        self.change(Ok(edits::set_strings(&self.scope, &place, now, label)));
        self.selected = selected;
    }

    /// Writes a list that is not only texts, such as places with names or the Panel's tiles.
    fn write_list(&mut self, id: &str, change: impl FnOnce(&mut Vec<String>), label: &str) -> bool {
        let Some((place, field)) = self.field_at(id) else { return false };
        let value = self.value(&place, field);
        let mut items: Vec<String> =
            value.as_ref().and_then(Value::as_array).into_iter().flatten().map(value_text).collect();
        change(&mut items);
        self.change(Ok(edits::set(&self.scope, &place, &format!("[{}]", items.join(", ")), label)))
    }

    /// Adds the tile typed in the form of the Panel's own tiles.
    fn add_tile(&mut self, id: &str) {
        let keys = ["name", "glyph", "on", "off", "check", "every"];
        let pairs: Vec<String> = keys
            .iter()
            .map(|key| (key, self.typed(&args(&["tile", key]))))
            .filter(|(_, text)| !text.is_empty())
            .map(|(key, text)| format!("{key} = {}", edit::string(&text)))
            .collect();
        let tile = format!("{{ {} }}", pairs.join(", "));
        if self.write_list(id, |tiles| tiles.push(tile), "New tile") {
            self.drafts.retain(|key, _| !key.starts_with(&args(&["tile", ""])));
        }
    }

    /// Enter in the field `key`, or its button.
    fn submit(&mut self, key: &str) {
        if let Some((what, rest)) = key.split_once(SEP) {
            match what {
                "add" => {
                    let text = self.typed(key);
                    let Some(place) = Place::from_id(rest).filter(|_| !text.is_empty()) else { return };
                    let item = word_literal(&place, &text);
                    if self.write_list(rest, |items| items.push(item), &format!("Adding {text}")) {
                        self.drafts.remove(key);
                    }
                }
                "mapkey" | "maptext" => {
                    let (name, text) = (args(&["mapkey", rest]), args(&["maptext", rest]));
                    let Some(mut place) = Place::from_id(rest) else { return };
                    let web = self.written(&place.0).is_some();
                    place.0.push(self.typed(&name));
                    let edit = edits::set_entry(&self.scope, &place, &self.typed(&text), web);
                    if self.change(edit) {
                        self.drafts.remove(&name);
                        self.drafts.remove(&text);
                    }
                }
                "key" => {
                    let keys = self.typed(key);
                    let edit = edits::shortcut(&self.text, &self.base, &self.config, &self.scope, rest, &keys);
                    if self.drafts.contains_key(key) && self.change(edit) {
                        self.drafts.remove(key);
                    }
                }
                "tile" => {
                    let bit = self.bit.as_deref().unwrap_or("status");
                    self.add_tile(&Place::new(&["bit", bit], "custom").id());
                }
                _ => {}
            }
            return;
        }
        let (edit, fields): (_, &[&str]) = match key {
            "export" => return self.export(),
            "import" => return self.open_import(),
            "new-bar" => (edits::add_bar(&self.text, &self.base, &self.typed("new-bar")), &["new-bar"]),
            "new-bit" | "new-source" => {
                let source = self.typed("new-source");
                let source = ["source", "file", "url"].contains(&self.new_kind.as_str()).then_some(source);
                let kind = if source.is_some() { "custom" } else { &self.new_kind };
                let source = source.as_deref().map(|text| (self.new_kind.as_str(), text));
                let edit = edits::add_bit(&self.config, &self.bar, &self.typed("new-bit"), kind, source);
                (edit, &["new-bit", "new-source"])
            }
            "new-command" | "new-keys" => {
                let (name, keys) = (self.typed("new-command"), self.typed("new-keys"));
                let edit = edits::shortcut(&self.text, &self.base, &self.config, &self.scope, &name, &keys);
                (edit, &["new-command", "new-keys"])
            }
            "profile-name" | "profile-screens" | "profile-time" | "profile-apps" => {
                let fields = &["profile-name", "profile-screens", "profile-time", "profile-apps"];
                let [name, screens, time, apps] = fields.map(|field| self.typed(field));
                (edits::add_profile(&self.base, &name, &screens, &time, &apps), fields)
            }
            "zone-layout" | "zone-name" | "zone-place" => {
                let layout = self.typed("zone-layout");
                let place = Place::new(&["snap", "layouts", &layout], &self.typed("zone-name"));
                let edit = if valid_name(&layout) {
                    edits::set_entry(&self.scope, &place, &self.typed("zone-place"), true)
                } else {
                    Err("A layout's name is one word of letters, digits, - and _.".into())
                };
                // The layout's name stays: the next zone is likely one of the same.
                (edit, &["zone-name", "zone-place"])
            }
            id => {
                if let Some(text) = self.drafts.get(id).cloned() {
                    self.write(id, &text);
                }
                return;
            }
        };
        let (bar, bit) = (self.typed("new-bar"), self.typed("new-bit"));
        if self.change(edit) {
            fields.iter().for_each(|field| drop(self.drafts.remove(*field)));
            match key {
                "new-bar" => self.bar = bar,
                "new-bit" | "new-source" => self.bit = Some(bit),
                _ => {}
            }
        }
    }

    fn open_import(&mut self) {
        let path = self.typed("import");
        let path = path.trim_matches('"');
        if path.is_empty() {
            self.message = Some("Type the path of a flavour file first.".into());
            return;
        }
        let read = std::fs::read_to_string(path).map_err(|e| format!("Cannot read {path}: {e}"));
        match read.and_then(|text| {
            flavour::read_file(&text)
                .map_err(|e| format!("{path}: {}", e.to_string().replacen("mochi.toml", "flavour file", 1)))
        }) {
            Ok(f) => {
                let replaces = self.base.flavours.contains_key(&f.name);
                self.open_section(Section::Flavours);
                self.review = Some(Review { runs: flavour::runs(&f), flavour: f, page: 0, replaces });
                self.message = None;
                self.notice = None;
            }
            Err(e) => self.message = Some(e),
        }
    }

    /// Writes the current look to a new flavour file next to mochi.toml.
    fn export(&mut self) {
        let name = self.typed("export");
        if !valid_name(&name) || flavour::BUILT_IN.contains(&name.as_str()) {
            self.message =
                Some("Name it with one word of letters, digits, - and _, not a built-in flavour's name.".into());
            return;
        }
        let saved = flavour::export(&self.text, &name, "A look exported from Mochi Tune")
            .map_err(|e| e.to_string())
            .and_then(|f| {
                new_file(&self.folder("flavours"), &name, "toml", &flavour::file_text(&f)).map_err(|e| e.to_string())
            });
        match saved {
            Ok(path) => {
                self.notice = Some(format!("Saved {}: anyone can import it in Tune.", path.display()));
                self.saved = Some(path);
                self.drafts.remove("export");
                self.message = None;
            }
            Err(e) => self.message = Some(format!("Cannot export: {e}")),
        }
    }

    /// Writes the colours in use as a colour scheme for Windows Terminal, or settings for VS Code.
    fn template(&mut self, terminal: bool) {
        let palette = self.palette_for(&self.config.glaze);
        let written = if terminal {
            terminal_fragment().ok_or_else(|| "Cannot find the local app data folder".to_string()).and_then(|path| {
                write_atomically(&path, &templates::windows_terminal("Mochi Shell", &palette))
                    .map(|()| path)
                    .map_err(|e| e.to_string())
            })
        } else {
            new_file(&self.folder("templates"), "vscode-colours", "json", &templates::vscode(&palette))
                .map_err(|e| e.to_string())
        };
        match written {
            Ok(path) => {
                self.notice = Some(if terminal {
                    "Windows Terminal now has a colour scheme called Mochi Shell: choose it in a profile's \
                     Appearance (restart Terminal if it is open)."
                        .into()
                } else {
                    format!("Copy the colours in {} into VS Code's settings.json.", path.display())
                });
                self.saved = Some(path);
                self.message = None;
            }
            Err(e) => self.message = Some(format!("Cannot write the colours: {e}")),
        }
    }

    /// The settings matching the search, each under its section's name.
    fn results(&self, room: f32) -> Vec<Group> {
        let query = self.query.to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        let mut out = Vec::new();
        for section in Section::ALL {
            let groups = if section == Section::Bits {
                self.bit_ids().flat_map(|id| self.bit_groups(&id, room)).collect()
            } else {
                self.groups(section, room)
            };
            for mut group in groups {
                let under = format!("{} {}", section.name(), group.title).to_lowercase();
                group.rows.retain(|row| words.iter().all(|word| under.contains(word) || row.matches(word)));
                group.title = match group.title.as_str() {
                    "" => section.name().into(),
                    title if title == section.name() => title.into(),
                    title => format!("{}  ›  {title}", section.name()),
                };
                if !group.rows.is_empty() {
                    out.push(group);
                }
            }
        }
        out
    }

    /// Which settings changes go to, when there are profiles to choose from.
    fn scopes(&self) -> Option<Node> {
        if self.base.profile.is_empty() {
            return None;
        }
        let everyday =
            chip("Everyday", "Edit the everyday settings".into(), command("scope", ""), self.scope == Scope::Everyday);
        let mut children = vec![Node::text("Settings for").tone(Tone::Muted).into(), Node::Spacer(0.0), everyday];
        children.extend(self.base.profiles().iter().map(|profile| {
            let on = self.scope == Scope::Profile(profile.name.clone());
            chip(
                &capital(&profile.name),
                format!("Edit the profile {}", profile.name),
                command("scope", &profile.name),
                on,
            )
        }));
        Some(chips(children))
    }

    /// Moves the item at `from` to where `onto` is.
    fn move_to(&mut self, from: Spot, onto: Spot) {
        let (edit, now) = match (from, onto) {
            (Spot::Bar(zone, index), Spot::Bar(to_zone, to_index)) => {
                let zones = edits::zones(&self.config, &self.bar);
                let Some(end) = zones.get(to_zone).map(Vec::len) else { return };
                let to = edits::landing((zone, index), (to_zone, to_index.min(end)));
                let edit = edits::move_bit(&self.config, &self.scope, &self.bar, (zone, index), to);
                (Ok(edit), Spot::Bar(to.0, to.1))
            }
            (Spot::Tab(index), Spot::Tab(to)) => {
                let mut tabs = edits::ids(&self.config.blob.bits);
                if index >= tabs.len() {
                    return;
                }
                let to = edits::landing((0, index), (0, to.min(tabs.len()))).1;
                let tab = tabs.remove(index);
                tabs.insert(to, tab);
                (edits::set_tabs(&self.config, &self.scope, tabs, "Moving a tab"), Spot::Tab(to))
            }
            _ => return,
        };
        if self.change(edit) {
            self.selected = Some(now);
        }
    }

    /// Moves the chosen item one place.
    fn step(&mut self, direction: i32) {
        match self.selected {
            Some(Spot::Bar(zone, index)) => {
                let zones = edits::zones(&self.config, &self.bar);
                let Some(to) = edits::step(&zones, (zone, index), direction) else { return };
                if self.change(Ok(edits::move_bit(&self.config, &self.scope, &self.bar, (zone, index), to))) {
                    self.selected = Some(Spot::Bar(to.0, to.1));
                }
            }
            // Past the tab after it, or in front of the one before.
            Some(Spot::Tab(index)) if direction > 0 => self.move_to(Spot::Tab(index), Spot::Tab(index + 2)),
            Some(Spot::Tab(index)) if index > 0 => self.move_to(Spot::Tab(index), Spot::Tab(index - 1)),
            _ => {}
        }
    }

    /// Adds the Bit `id` where `adding` says.
    fn put(&mut self, id: &str) {
        let edit = match self.adding {
            Some(Spot::Bar(zone, _)) => {
                let mut zones = edits::zones(&self.config, &self.bar);
                zones[zone].push(id.to_string());
                Ok(edits::set_zones(&self.config, &self.scope, &self.bar, &zones, format!("Adding {id} to the Bar")))
            }
            Some(Spot::Tab(_)) => {
                let mut tabs = edits::ids(&self.config.blob.bits);
                tabs.push(id.to_string());
                edits::set_tabs(&self.config, &self.scope, tabs, format!("{id} tab on"))
            }
            None => return,
        };
        self.change(edit);
    }

    fn unplace(&mut self) {
        let edit = match self.selected {
            Some(Spot::Bar(zone, index)) => {
                let mut zones = edits::zones(&self.config, &self.bar);
                if index >= zones[zone].len() {
                    return;
                }
                let id = zones[zone].remove(index);
                Ok(edits::set_zones(&self.config, &self.scope, &self.bar, &zones, format!("Taking {id} off the Bar")))
            }
            Some(Spot::Tab(index)) => {
                let Some(id) = edits::ids(&self.config.blob.bits).get(index).cloned() else { return };
                edits::tab(&self.config, &self.scope, &id, false)
            }
            None => return,
        };
        self.change(edit);
    }
}

/// Settings with something in every section, laid out as the window shows them, for `mochi render tune`: the size of
/// the window's content with its margins, and each section's name and look.
pub fn samples(themes: ThemeFor, theme: &Theme, measure: &dyn Measure) -> (f32, Vec<(String, Laid)>) {
    let mut settings = Settings::new(PathBuf::from("mochi.toml"), LocaleNames::english(), themes);
    settings.sign_in = Some(true);
    settings.take(SAMPLE.into());
    settings.selected = Some(Spot::Bar(2, 1));
    (settings.mods, settings.running) = sections::sample_mods();
    let (width, height) = (crate::TUNE.width - 2.0 * PAD, crate::TUNE.height - 2.0 * PAD);
    let look = |settings: &Settings| {
        let (laid, _) = lay_out(settings, width, height, theme, measure);
        lay_out(settings, width, laid.height.max(height), theme, measure).0
    };
    let mut out = Vec::new();
    for section in Section::ALL {
        settings.section = section;
        settings.adding = (section == Section::Blob).then_some(Spot::Tab(usize::MAX));
        out.push((section.name().to_lowercase(), look(&settings)));
    }
    (settings.section, settings.bit) = (Section::Bits, Some("clock".into()));
    out.push(("bit".into(), look(&settings)));
    settings.section = Section::Look;
    let mut laid = look(&settings);
    let families = ["Arial", "Bahnschrift", "Consolas", "Georgia", "Segoe UI", "Segoe UI Variable Text", "Verdana"];
    let families = families.map(|name| Family { name: name.into(), symbols: false }).into();
    if let Some(menu) = settings.font_menu(&Place::new(&["glaze"], "font").id(), families)
        && let Some(button) = laid.hits.iter().find(|hit| hit.target == HitTarget::Action(menu.anchor.clone()))
    {
        let mut list = Dropdown::new(menu);
        list.place(button.rect, laid.height.max(height));
        laid.ops.extend(list.ops(theme, measure));
    }
    out.push(("fonts".into(), laid));
    settings.query = "border".into();
    out.push(("search".into(), look(&settings)));
    (PAD, out)
}

const SAMPLE: &str = r#"
[bar.main]
right = ["tray", "system", "status", "vpn", "clock"]
[bar.second]
edge = "bottom"
left = []
right = []
centre = ["clock"]
[blob]
mute = ["pocket"]
priority = ["timers"]
[bit.vpn]
type = "custom"
source = "pwsh -File vpn-status.ps1"
[bit.clock]
format = "HH:mm:ss"
[bit.builds]
type = "mod"
mod = "builds"
[pop.snippets]
regards = "Kind regards, Ana"
[snap.layouts.coding]
editor = "0 0 65 100"
terminal = "65 0 35 100"
[profile.evening]
time = "20:00-07:00"
"#;

impl App for Settings {
    fn window_palette(&self) -> Option<Palette> {
        Some(self.window)
    }

    fn sidebar(&self) -> Option<Node> {
        let section = |s: Section| {
            let selected = s == self.section && self.query.trim().is_empty();
            let tone = if selected { Tone::Accent } else { Tone::Muted };
            let name = Node::text(s.name());
            ListItem {
                content: Node::Row {
                    children: vec![
                        Node::icon_sized(s.icon(), TextSize::Body, tone),
                        lane(120.0, if selected { name.bold().into() } else { name.into() }),
                        Node::Spacer(22.0),
                    ],
                    gap: Some(9.0),
                },
                action: Some(command("section", s.index().to_string())),
                label: s.name().into(),
                selected,
            }
        };
        let group = |items: &[Section]| Node::List(items.iter().copied().map(section).collect());
        let children = vec![
            Node::row([
                Node::Mark { mark: Mark::Mochi, size: TextSize::Title },
                Node::text("Tune").size(TextSize::Title).heading().into(),
            ]),
            Node::Spacer(4.0),
            Node::input(&self.query, "Search    Ctrl+F", "search", 176.0).on_submit("search-results"),
            Node::Spacer(8.0),
            group(&Section::ALL[..4]),
            Node::Spacer(8.0),
            group(&Section::ALL[4..8]),
            Node::Spacer(8.0),
            group(&Section::ALL[8..12]),
            Node::Spacer(8.0),
            group(&Section::ALL[12..]),
        ];
        Some(Node::Column { children, gap: Some(2.0), align: Align::Start })
    }

    fn body(&self, width: f32, theme: &Theme, measure: &dyn Measure) -> Laid {
        let width = width.min(PAGE);
        let mut page = Page::new(width, theme, measure);
        let searching = !self.query.trim().is_empty();
        let mut history = Vec::new();
        if let Some(step) = self.undo.last() {
            history.push(icon_button(glyph::UNDO, format!("Undo: {}", step.label), Action::command("undo")));
        }
        if let Some(step) = self.redo.last() {
            history.push(icon_button(glyph::REDO, format!("Redo: {}", step.label), Action::command("redo")));
        }
        let found = if searching { self.results(Page::room(width)) } else { Vec::new() };
        let bit = self.bit.as_deref().filter(|_| !searching && self.section == Section::Bits);
        let (title, about) = match (searching, found.is_empty()) {
            (true, true) => ("Search".into(), format!("No setting matches \"{}\".", self.query.trim())),
            (true, false) => ("Search".into(), String::new()),
            _ if bit.is_some() => (bit.map(sections::bit_name).unwrap_or_default(), String::new()),
            _ => (self.section.name().to_string(), self.section.about().to_string()),
        };
        if bit.is_some() {
            let face = Node::row([
                Node::icon_sized(glyph::CHEVRON_LEFT, TextSize::Caption, Tone::Accent),
                Node::text("All Bits").tone(Tone::Accent).into(),
            ]);
            page.top(&Node::button(face, "All Bits", command("bit", "")));
        }
        page.header(&title, &about, Node::row(history));
        if let Some(problem) = &self.broken {
            page.line(&Node::row([
                Node::icon_sized(glyph::WARNING, TextSize::Body, Tone::Warning),
                Node::text(problem).tone(Tone::Warning).max_width(width - 30.0).into(),
            ]));
        }
        if (searching || self.section.scoped())
            && let Some(scopes) = self.scopes()
        {
            page.line(&scopes);
        }
        let groups = if searching { found } else { self.groups(self.section, Page::room(width)) };
        groups.iter().for_each(|group| page.group(group));
        page.finish()
    }

    fn footer(&self) -> Option<Node> {
        let (icon, tone, text) = match (&self.message, &self.notice) {
            (Some(message), _) => (glyph::WARNING, Tone::Warning, message),
            (None, Some(notice)) => (glyph::INFO, Tone::Accent, notice),
            _ => return None,
        };
        let lines = wrap(&capital(text), 76);
        Some(Node::row([
            Node::icon_sized(icon, TextSize::Body, tone),
            Node::column(lines.iter().map(|l| Node::text(l).max_width(LINE).into())),
        ]))
    }

    fn started(&mut self, waker: Waker) {
        self.waker = Some(waker);
        self.reload(true);
        crash::mark_seen();
    }

    fn activated(&mut self) {
        self.reload(false);
    }

    fn woke(&mut self) -> Flow {
        let mut flow = Flow::Stay;
        while let Ok(done) = self.rx.try_recv() {
            match done {
                Done::Wallpaper(colour) => {
                    self.sampling = false;
                    self.wallpaper = colour;
                    if colour.is_some() && self.config.glaze.colour.get_ref() == "wallpaper" {
                        self.refresh_colours();
                    }
                }
                Done::Fonts(id, Ok(families)) => self.menu = self.font_menu(&id, families),
                Done::Mods => self.look_at_mods(),
                Done::Picked(picked) => self.picked(picked),
                Done::Restored(restored) => self.restored(restored),
                Done::Fonts(_, Err(e)) => self.message = Some(format!("Cannot list the fonts: {e}")),
                Done::Checked(Ok(Some(manifest))) => self.updating = Updating::Found(manifest),
                Done::Checked(Ok(None)) => self.updating = Updating::UpToDate,
                Done::Checked(Err(e)) | Done::Downloaded(Err(e)) => self.updating = Updating::Failed(e),
                Done::Downloaded(Ok(setup)) => match update::launch(&setup) {
                    Ok(()) => flow = Flow::Close,
                    Err(e) => self.updating = Updating::Failed(e),
                },
            }
        }
        flow
    }

    fn key(&mut self, vk: u16, modifiers: Modifiers, focused: Option<&HitTarget>) -> Option<Flow> {
        if modifiers.ctrl && !modifiers.alt {
            match vk {
                VK_TAB => {
                    self.open_section(self.section.step(if modifiers.shift { -1 } else { 1 }));
                    self.focus = Some(Focus::Content);
                }
                VK_F => self.focus = Some(Focus::Field("search".into())),
                VK_Z if modifiers.shift => self.restore(true),
                VK_Z => self.restore(false),
                VK_Y => self.restore(true),
                _ => return None,
            }
            return Some(Flow::Stay);
        }
        if vk != VK_ESCAPE {
            return None;
        }
        if let Some(HitTarget::Input { on_change, .. }) = focused {
            let key = on_change.strip_prefix("draft:")?;
            self.drafts.remove(key);
        } else if !self.query.is_empty() {
            self.query.clear();
            self.focus = Some(Focus::Field("search".into()));
        } else if self.section == Section::General && self.restoring.as_ref().is_some_and(|r| !r.working) {
            self.restoring = None;
        } else if self.section == Section::Flavours && self.review.is_some() {
            self.review = None;
            self.focus = Some(Focus::Field("draft:import".into()));
        } else if self.selected.is_some() {
            self.selected = None;
        } else if self.adding.is_some() {
            self.adding = None;
        } else if self.section == Section::Bits && self.bit.is_some() {
            self.open_section(Section::Bits);
        } else {
            return None;
        }
        self.message = None;
        Some(Flow::Stay)
    }

    fn item(&mut self, key: &str) -> Flow {
        self.message = None;
        let spot = Spot::parse(key);
        match (spot, self.selected.filter(|now| spot.is_none_or(|spot| now.beside(spot)))) {
            // The end of a zone moves the chosen item there.
            (Some(spot), Some(selected)) if spot.is_end() => self.move_to(selected, spot),
            // With nothing chosen, it offers what can be added there.
            (Some(spot), None) if spot.is_end() => {
                self.adding = (self.adding != Some(spot)).then_some(spot);
                self.selected = None;
            }
            (Some(spot), Some(selected)) if spot == selected => self.selected = None,
            (spot, _) => {
                self.selected = spot;
                self.adding = None;
            }
        }
        Flow::Stay
    }

    fn dropped(&mut self, key: &str, onto: &str) -> Flow {
        if let (Some(from), Some(onto)) = (Spot::parse(key).filter(|spot| !spot.is_end()), Spot::parse(onto)) {
            self.move_to(from, onto);
        }
        Flow::Stay
    }

    fn take_menu(&mut self) -> Option<Menu> {
        self.menu.take()
    }

    fn take_focus(&mut self) -> Option<Focus> {
        self.focus.take()
    }

    fn act(&mut self, invocation: Invocation) -> Flow {
        let arg = invocation.arg.unwrap_or_default();
        let name = invocation.name.as_str();
        if let Some(key) = name.strip_prefix("draft:") {
            self.message = None;
            self.drafts.insert(key.into(), arg);
            return Flow::Stay;
        }
        if let Some(key) = name.strip_prefix("save:") {
            self.submit(key);
            return Flow::Stay;
        }
        // The place or name an action is about, and the value or name that goes with it.
        let (first, second) = arg.split_once(SEP).unwrap_or((&arg, ""));
        match name {
            "section" => {
                let section = arg.parse().ok().and_then(|i: usize| Section::ALL.get(i).copied());
                self.open_section(section.unwrap_or(Section::General));
            }
            "search" => {
                self.query = arg;
                self.message = None;
                self.notice = None;
                self.focus = Some(Focus::Field("search".into()));
            }
            "search-results" => self.focus = Some(Focus::Content),
            "undo" => self.restore(false),
            "redo" => self.restore(true),
            "scope" => {
                let scope = if arg.is_empty() { Scope::Everyday } else { Scope::Profile(arg) };
                if scope != self.scope {
                    self.scope = scope;
                    self.drafts.clear();
                    let text = std::mem::take(&mut self.text);
                    self.take(text);
                }
                if !self.section.scoped() && self.query.is_empty() {
                    self.open_section(Section::Look);
                }
            }
            "target" => self.target = Target::from_id(&arg),
            "bar" => {
                self.bar = arg;
                self.selected = None;
                self.adding = None;
            }
            "bit" => {
                self.open_section(Section::Bits);
                self.bit = (!arg.is_empty()).then_some(arg);
            }
            "new-kind" => self.new_kind = arg,
            "pick" => self.write(first, second),
            "fonts" => self.list_fonts(arg),
            "toggle" | "member" => self.toggle(first, second),
            "drop" => {
                let index = second.parse().unwrap_or(usize::MAX);
                let drop = |items: &mut Vec<String>| {
                    if index < items.len() {
                        items.remove(index);
                    }
                };
                self.write_list(first, drop, "Removing an entry");
            }
            "unmap" => {
                if let Some(place) = Place::from_id(&arg) {
                    let web = self.written(place.path()).is_some();
                    self.change(edits::remove_entry(&self.text, &self.scope, &place, web));
                }
            }
            "add-tile" => self.add_tile(&arg),
            "reset" => {
                let places: Vec<Place> = arg.split(SEP).filter_map(Place::from_id).collect();
                if let Some(place) = places.first() {
                    let label = format!("Reset {}", place.key().replace('_', " "));
                    if self.change(Ok(edits::reset(&self.scope, &places, label))) {
                        self.drafts.remove(&arg);
                    }
                }
            }
            "unkey" => {
                self.change(Ok(edits::remove_shortcut(&self.text, &self.base, &self.scope, &arg)));
                self.drafts.remove(&args(&["key", &arg]));
            }
            "reset-key" => {
                let edit = edits::reset_shortcut(&self.text, &self.base, &self.config, &self.scope, &arg);
                if let Some(edit) = edit
                    && self.change(Ok(edit))
                {
                    self.drafts.remove(&args(&["key", &arg]));
                }
            }
            "reset-keys" => {
                if let Some(edit) = edits::reset_shortcuts(&self.text, &self.scope)
                    && self.change(Ok(edit))
                {
                    self.drafts.retain(|key, _| !key.starts_with(&args(&["key", ""])));
                }
            }
            "place" => {
                // The Blob has one place, so it goes from whichever Bar it is on.
                let bar = edits::blob_bar(&self.config).filter(|_| first == mochi_core::config::BLOB);
                let bar = bar.unwrap_or(&self.bar).to_string();
                self.change(Ok(edits::on_bar(&self.config, &self.scope, &bar, first, second == "on")));
            }
            "tab" => {
                self.change(edits::tab(&self.config, &self.scope, first, second == "on"));
            }
            "put" => self.put(&arg),
            "added" => self.adding = None,
            "unplace" => self.unplace(),
            "step" => self.step(arg.parse().unwrap_or(0)),
            "remove-bar" => {
                self.change(Ok(edits::remove_bar(&arg)));
            }
            "remove-bit" => {
                self.change(edits::remove_bit(&self.text, &self.base, &arg));
            }
            "unprofile" => {
                self.change(Ok(edits::remove_profile(&arg)));
            }
            "flavour" => {
                self.change(Ok(edits::flavour(&arg)));
            }
            "unflavour" => {
                self.change(Ok(edits::remove_flavour(&self.base, &arg)));
            }
            "flavour-look" => {
                self.change(Ok(edits::flavour_look(&self.text, &self.base)));
            }
            "review-next" => {
                if let Some(review) = &mut self.review {
                    review.page = (review.page + 1) % review.runs.len().div_ceil(RUNS_PAGE).max(1);
                }
            }
            "import-yes" => {
                if let Some(review) = &self.review {
                    let name = capital(&review.flavour.name);
                    if self.change(Ok(edits::import(&review.flavour))) {
                        self.review = None;
                        self.drafts.remove("import");
                        self.notice = Some(format!("{name} is imported and in use."));
                    }
                }
            }
            "import-no" => {
                self.review = None;
                self.message = None;
                self.focus = Some(Focus::Field("draft:import".into()));
            }
            "show-saved" => {
                if let Some(path) = &self.saved {
                    self.message = shell::reveal(&path.to_string_lossy()).err().map(|e| format!("Cannot show it: {e}"));
                }
            }
            "backup" => self.back_up(),
            "backup-show" => {
                if let Some(path) = &self.backed_up {
                    self.message = shell::reveal(&path.to_string_lossy()).err().map(|e| format!("Cannot show it: {e}"));
                }
            }
            "restore" => self.pick_backup(),
            "restore-next" => {
                if let Some(restoring) = &mut self.restoring {
                    restoring.page = (restoring.page + 1) % restoring.runs.len().div_ceil(RUNS_PAGE).max(1);
                }
            }
            "restore-yes" => self.restore_backup(),
            "restore-no" => self.restoring = None,
            "template-terminal" => self.template(true),
            "template-vscode" => self.template(false),
            "sign-in" => match install::set_start_at_sign_in(arg == "on") {
                Ok(()) => self.sign_in = Some(install::start_at_sign_in()),
                Err(e) => self.message = Some(e),
            },
            "edit-file" => {
                let created = install::create_config(&self.path);
                let opened = created
                    .map_err(|e| e.to_string())
                    .and_then(|()| shell::open(&self.path.to_string_lossy()).map_err(|e| e.to_string()));
                self.message = opened.err().map(|e| format!("Cannot open mochi.toml: {e}"));
            }
            "mod-allow" => {
                // Exactly what was on screen: mod.toml may say something else by now, which is asked about again.
                let Some(terms) = self.terms_shown(&arg).cloned() else { return Flow::Stay };
                self.message = mods::allow(&arg, &terms).err().map(|e| format!("Cannot switch it on: {e}"));
                self.look_at_mods();
            }
            "mod-refuse" => {
                self.message = mods::refuse(&arg).err().map(|e| format!("Cannot switch it off: {e}"));
                self.look_at_mods();
            }
            "mod-add" => {
                let taken = |id: &str| self.base.bit.contains_key(id) || KINDS.iter().any(|kind| kind.name == id);
                let id = if taken(&arg) { format!("{arg}-mod") } else { arg.clone() };
                self.change(edits::add_bit(&self.config, &self.bar, &id, "mod", Some(("mod", &arg))));
            }
            "mod-log" | "mod-folder" => {
                let path = if name == "mod-log" { mods::log_file(&arg) } else { mods::folder() };
                let opened = path
                    .map_err(|e| e.to_string())
                    .and_then(|path| shell::open(&path.to_string_lossy()).map_err(|e| e.to_string()));
                self.message = opened.err().map(|e| format!("Cannot open it: {e}"));
            }
            "update-check" => self.check_for_updates(),
            "update-install" => self.install_update(),
            "crash-send" | "crash-delete" => {
                let Some(report) = arg.parse::<usize>().ok().and_then(|i| self.reports.get(i)) else {
                    return Flow::Stay;
                };
                let done = if name == "crash-send" {
                    shell::open(&crash::issue_url(report)).map_err(|e| e.to_string())
                } else {
                    crash::delete(&report.path).map_err(|e| e.to_string())
                };
                self.message = done.err();
                self.reports = crash::reports();
            }
            "release-notes" => {
                let opened = shell::open(&mochi_fresh::update::notes_url());
                self.message = opened.err().map(|e| format!("Cannot open the release notes: {e}"));
            }
            "crash-folder" => {
                let opened = crash::folder()
                    .map_err(|e| e.to_string())
                    .and_then(|f| shell::open(&f.to_string_lossy()).map_err(|e| e.to_string()));
                self.message = opened.err().map(|e| format!("Cannot open the folder: {e}"));
            }
            _ => {}
        }
        Flow::Stay
    }
}

/// Writes `text` to `path` through a temporary file, so a reader never sees half a file.
fn write_atomically(path: &Path, text: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(format!(".{}.tune", std::process::id()));
    let temporary = PathBuf::from(temporary);
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temporary)?;
    let written = file.write_all(text.as_bytes());
    drop(file);
    let result = written.and_then(|()| std::fs::rename(&temporary, path));
    if result.is_err() {
        let _ = std::fs::remove_file(temporary);
    }
    result
}

#[cfg(test)]
mod tests;
