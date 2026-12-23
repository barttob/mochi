//! Mochi Tune's settings window: sections of switches and choices that edit mochi.toml, the Bar's layout with a
//! live preview, flavours with their import, export and colour templates, shortcuts, profiles, search across every
//! setting, undo, updates and crash reports.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use mochi_bits::resolve::resolve;
use mochi_bits::{Bit, KINDS};
use mochi_core::command::{Action, BUILT_IN, Invocation};
use mochi_core::config::{BLOB, Config, GlazeConfig, TEMPLATE};
use mochi_core::flavour::{self, Flavour};
use mochi_core::profile::valid_name;
use mochi_core::time::LocaleNames;
use mochi_fresh::update::Manifest;
use mochi_fresh::{crash, install, update};
use mochi_glaze::{Palette, Rgba, TextSize, Theme, dominant, templates};
use mochi_ui::{Align, HitTarget, ItemState, Laid, ListItem, Measure, Node, Tone, glyph};
use mochi_windows::shell;
use mochi_windows::window::{Modifiers, Waker};

use crate::edits::{self, BAR_BITS, Choice, Edit, EffectTarget, Scope, Setting, TABS, ZONES};
use crate::kit::{App, Flow, Focus, VK_ESCAPE, VK_TAB};

mod page;

/// The widest a line of text may be, DIPs; longer lines are cut.
const LINE: f32 = 500.0;
/// Crash reports listed; the rest stay in the folder.
const MAX_REPORTS: usize = 6;
/// Settings a search shows at once, so they fit the window.
const MAX_RESULTS: usize = 4;
/// Changes Undo can take back.
const MAX_UNDO: usize = 50;
/// Lines of what an imported flavour would run, shown at once; Next shows the rest.
const RUNS_PAGE: usize = 8;
const VK_F: u16 = 0x46;
const VK_Y: u16 = 0x59;
const VK_Z: u16 = 0x5A;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Section {
    General,
    Elements,
    Layout,
    Style,
    Effects,
    Flavours,
    Shortcuts,
    Profiles,
    Updates,
    Crashes,
}

impl Section {
    pub const ALL: [Self; 10] = [
        Self::General,
        Self::Elements,
        Self::Layout,
        Self::Style,
        Self::Effects,
        Self::Flavours,
        Self::Shortcuts,
        Self::Profiles,
        Self::Updates,
        Self::Crashes,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Elements => "Elements",
            Self::Layout => "Bar layout",
            Self::Style => "Style",
            Self::Effects => "Effects",
            Self::Flavours => "Flavours",
            Self::Shortcuts => "Shortcuts",
            Self::Profiles => "Profiles",
            Self::Updates => "Updates",
            Self::Crashes => "Crash reports",
        }
    }

    fn icon(self) -> char {
        match self {
            Self::General => glyph::SETTINGS,
            Self::Elements => glyph::APP,
            Self::Layout => glyph::TRAY,
            Self::Style => glyph::COLOUR,
            Self::Effects => glyph::RESTORE,
            Self::Flavours => glyph::PICTURE,
            Self::Shortcuts => glyph::KEYBOARD,
            Self::Profiles => glyph::PERSON,
            Self::Updates => glyph::DOWNLOAD,
            Self::Crashes => glyph::HISTORY,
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
        matches!(self, Self::Elements | Self::Layout | Self::Style | Self::Effects | Self::Shortcuts)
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
    Wallpaper(Option<Rgba>),
    Checked(Result<Option<Manifest>, String>),
    Downloaded(Result<PathBuf, String>),
}

/// One saved change: mochi.toml before and after it, and what it was.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Step {
    label: String,
    before: String,
    after: String,
}

/// One setting as a section and a search show it.
struct Entry {
    /// What a search for it may match, in lower case.
    words: String,
    node: Node,
    /// Too tall to show among search results: a search offers to open its section instead.
    tall: Option<&'static str>,
}

impl Entry {
    fn new(words: &str, node: Node) -> Self {
        Self { words: words.to_lowercase(), node, tall: None }
    }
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

/// The colours of the theme a `[glaze]` table gives, with Windows' own colours, for the colour templates.
pub type PaletteFor = Box<dyn Fn(&GlazeConfig) -> Palette>;

/// `text` with its first letter capitalised, for a flavour's name.
fn title(name: &str) -> String {
    capital(name)
}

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

/// Where Windows Terminal reads Mochi's colour scheme from: its fragments folder for other apps.
fn terminal_fragment() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(local).join("Microsoft\\Windows Terminal\\Fragments\\MochiShell\\mochi.json"))
}

/// The profile being typed in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct NewProfile {
    name: String,
    screens: String,
    time: String,
    apps: String,
}

/// The edit a "set" button carries, as text in its command's argument.
fn encode(edit: &Edit) -> String {
    let on = |on: &bool| if *on { "on" } else { "off" };
    match edit {
        Edit::Blob(v) => format!("blob:{}", on(v)),
        Edit::KeepRest(v) => format!("keep-rest:{}", on(v)),
        Edit::Tab(id, v) => format!("tab:{id}:{}", on(v)),
        Edit::Puff(v) => format!("puff:{}", on(v)),
        Edit::Pop(v) => format!("pop:{}", on(v)),
        Edit::Flip(v) => format!("flip:{}", on(v)),
        Edit::Box(v) => format!("box:{}", on(v)),
        Edit::Spread(v) => format!("spread:{}", on(v)),
        Edit::Snap(v) => format!("snap:{}", on(v)),
        Edit::BarBit(id, v) => format!("bar:{id}:{}", on(v)),
        Edit::Choice(choice, value) => format!("choice:{}:{value}", choice_id(*choice)),
        Edit::Motion(v) => format!("motion:{}", on(v)),
        Edit::DailyCheck(v) => format!("daily:{}", on(v)),
        Edit::Shortcut { command, shortcut } => format!("key:{command}:{shortcut}"),
        Edit::RemoveShortcut(command) => format!("unkey:{command}"),
        Edit::Move { from, to } => format!("move:{}:{}:{}:{}", from.0, from.1, to.0, to.1),
        Edit::Unplace(zone, index) => format!("unplace:{zone}:{index}"),
        Edit::Place(id, zone) => format!("place:{zone}:{id}"),
        Edit::Reset(setting) => format!("reset:{}", setting_id(setting)),
        Edit::AddProfile { name, screens, time, apps } => {
            format!("profile:{name}\u{1f}{screens}\u{1f}{time}\u{1f}{apps}")
        }
        Edit::RemoveProfile(name) => format!("unprofile:{name}"),
        Edit::Flavour(name) => format!("flavour:{name}"),
        Edit::FlavourLook => "flavour-look:".into(),
        Edit::Import { name, text } => format!("import:{name}\u{1f}{text}"),
        Edit::RemoveFlavour(name) => format!("unflavour:{name}"),
    }
}

/// The edit `encode` wrote, or None for text it does not write.
fn decode(text: &str) -> Option<Edit> {
    let on = |v: &str| match v {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    };
    let numbers = |text: &str| -> Option<Vec<usize>> { text.split(':').map(|n| n.parse().ok()).collect() };
    let (kind, rest) = text.split_once(':')?;
    Some(match kind {
        "blob" => Edit::Blob(on(rest)?),
        "keep-rest" => Edit::KeepRest(on(rest)?),
        "puff" => Edit::Puff(on(rest)?),
        "pop" => Edit::Pop(on(rest)?),
        "flip" => Edit::Flip(on(rest)?),
        "box" => Edit::Box(on(rest)?),
        "spread" => Edit::Spread(on(rest)?),
        "snap" => Edit::Snap(on(rest)?),
        "motion" => Edit::Motion(on(rest)?),
        "daily" => Edit::DailyCheck(on(rest)?),
        "unkey" => Edit::RemoveShortcut(rest.into()),
        "tab" | "bar" => {
            let (id, v) = rest.rsplit_once(':')?;
            if kind == "tab" { Edit::Tab(id.into(), on(v)?) } else { Edit::BarBit(id.into(), on(v)?) }
        }
        "choice" => {
            let (id, value) = rest.split_once(':')?;
            Edit::Choice(choice_by_id(id)?, value.into())
        }
        // A command has no colon in it; a shortcut has none either.
        "key" => {
            let (command, shortcut) = rest.split_once(':')?;
            Edit::Shortcut { command: command.into(), shortcut: shortcut.into() }
        }
        "move" => match numbers(rest)?[..] {
            [a, b, c, d] => Edit::Move { from: (a, b), to: (c, d) },
            _ => return None,
        },
        "unplace" => match numbers(rest)?[..] {
            [zone, index] => Edit::Unplace(zone, index),
            _ => return None,
        },
        "place" => {
            let (zone, id) = rest.split_once(':')?;
            Edit::Place(id.into(), zone.parse().ok()?)
        }
        "reset" => Edit::Reset(setting_by_id(rest)?),
        "profile" => {
            let mut parts = rest.split('\u{1f}').map(str::to_string);
            let (name, screens, time, apps) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
            Edit::AddProfile { name, screens, time, apps }
        }
        "unprofile" => Edit::RemoveProfile(rest.into()),
        "flavour" => Edit::Flavour(rest.into()),
        "flavour-look" if rest.is_empty() => Edit::FlavourLook,
        "import" => {
            let (name, text) = rest.split_once('\u{1f}')?;
            Edit::Import { name: name.into(), text: text.into() }
        }
        "unflavour" => Edit::RemoveFlavour(rest.into()),
        _ => return None,
    })
}

fn setting_id(setting: &Setting) -> String {
    match setting {
        Setting::Zones => "zones".into(),
        Setting::KeepRest => "keep-rest".into(),
        Setting::Tabs => "tabs".into(),
        Setting::Puff => "puff".into(),
        Setting::Pop => "pop".into(),
        Setting::Flip => "flip".into(),
        Setting::Box => "box".into(),
        Setting::Spread => "spread".into(),
        Setting::Snap => "snap".into(),
        Setting::Choice(choice) => format!("choice:{}", choice_id(*choice)),
        Setting::Motion => "motion".into(),
        Setting::DailyCheck => "daily".into(),
        Setting::Shortcut(command) => format!("key:{command}"),
        Setting::Shortcuts => "keys".into(),
    }
}

fn setting_by_id(id: &str) -> Option<Setting> {
    Some(match id {
        "zones" => Setting::Zones,
        "keep-rest" => Setting::KeepRest,
        "tabs" => Setting::Tabs,
        "puff" => Setting::Puff,
        "pop" => Setting::Pop,
        "flip" => Setting::Flip,
        "box" => Setting::Box,
        "spread" => Setting::Spread,
        "snap" => Setting::Snap,
        "motion" => Setting::Motion,
        "daily" => Setting::DailyCheck,
        "keys" => Setting::Shortcuts,
        _ => match id.split_once(':')? {
            ("choice", choice) => Setting::Choice(choice_by_id(choice)?),
            ("key", command) => Setting::Shortcut(command.into()),
            _ => return None,
        },
    })
}

fn choice_id(choice: Choice) -> &'static str {
    match choice {
        Choice::Colour => "colour",
        Choice::Surface => "surface",
        Choice::Rail => "rail",
        Choice::Blur => "blur",
        Choice::TintOpacity => "tint-opacity",
        Choice::BorderWidth => "border-width",
        Choice::BorderOpacity => "border-opacity",
        Choice::BorderColour => "border-colour",
        Choice::PillRadius => "pill-radius",
        Choice::Gap => "gap",
        Choice::FontSize => "font-size",
        Choice::BlobStyle => "blob-style",
        Choice::Edge => "edge",
        Choice::Screens => "screens",
        Choice::BlobEdge => "blob-edge",
        Choice::MaxWidth => "max-width",
        Choice::Thickness => "thickness",
        Choice::Margin => "margin",
        Choice::Radius => "radius",
        Choice::PuffPosition => "puff-position",
    }
}

fn choice_by_id(id: &str) -> Option<Choice> {
    Choice::all().find(|c| choice_id(*c) == id)
}

fn choice_label(choice: Choice) -> &'static str {
    match choice {
        Choice::Colour => "Colour",
        Choice::Surface => "Surface",
        Choice::Rail => "Bar rail",
        Choice::Blur => "Glass blur",
        Choice::TintOpacity => "Tint (%)",
        Choice::BorderWidth => "Border width",
        Choice::BorderOpacity => "Border (%)",
        Choice::BorderColour => "Border colour",
        Choice::PillRadius => "Pill radius",
        Choice::Gap => "Pill gap",
        Choice::FontSize => "Font size",
        Choice::BlobStyle => "Blob style",
        Choice::Edge => "Bar edge",
        Choice::Screens => "Bar monitors",
        Choice::BlobEdge => "Blob edge",
        Choice::MaxWidth => "Max width",
        Choice::Thickness => "Bar height",
        Choice::Margin => "Bar margin",
        Choice::Radius => "Bar radius",
        Choice::PuffPosition => "Puff position",
    }
}

/// What a change was, for the Undo and Redo buttons.
fn describe(edit: &Edit) -> String {
    let on = |on: &bool| if *on { "on" } else { "off" };
    match edit {
        Edit::Blob(v) => format!("Blob {}", on(v)),
        Edit::KeepRest(v) => format!("Rest look beside activities {}", on(v)),
        Edit::Tab(id, v) => format!("{} tab {}", capital(id), on(v)),
        Edit::Puff(v) => format!("Puff {}", on(v)),
        Edit::Pop(v) => format!("Pop {}", on(v)),
        Edit::Flip(v) => format!("Flip {}", on(v)),
        Edit::Box(v) => format!("Box {}", on(v)),
        Edit::Spread(v) => format!("Spread {}", on(v)),
        Edit::Snap(v) => format!("Snap {}", on(v)),
        Edit::BarBit(id, v) => format!("{} {}", capital(id), on(v)),
        Edit::Choice(choice, value) => format!("{}: {value}", choice_label(*choice)),
        Edit::Motion(v) => format!("Motion {}", on(v)),
        Edit::DailyCheck(v) => format!("Daily update check {}", on(v)),
        Edit::Shortcut { command, .. } => format!("Shortcut for {command}"),
        Edit::RemoveShortcut(command) => format!("No shortcut for {command}"),
        Edit::Move { .. } => "Moving a Bit".into(),
        Edit::Unplace(..) => "Removing a Bit".into(),
        Edit::Place(id, _) => format!("Adding {}", capital(id)),
        Edit::Reset(setting) => format!("Reset {}", setting_name(setting)),
        Edit::AddProfile { name, .. } => format!("New profile {name}"),
        Edit::RemoveProfile(name) => format!("Removing profile {name}"),
        Edit::Flavour(name) => format!("Flavour {}", title(name)),
        Edit::FlavourLook => "Using the flavour's look".into(),
        Edit::Import { name, .. } => format!("Importing {}", title(name)),
        Edit::RemoveFlavour(name) => format!("Removing {}", title(name)),
    }
}

fn setting_name(setting: &Setting) -> String {
    match setting {
        Setting::Zones => "the Bar layout".into(),
        Setting::KeepRest => "the rest look beside activities".into(),
        Setting::Tabs => "the Blob's tabs".into(),
        Setting::Puff => "Puff".into(),
        Setting::Pop => "Pop".into(),
        Setting::Flip => "Flip".into(),
        Setting::Box => "Box".into(),
        Setting::Spread => "Spread".into(),
        Setting::Snap => "Snap".into(),
        Setting::Choice(choice) => choice_label(*choice).to_lowercase(),
        Setting::Motion => "motion".into(),
        Setting::DailyCheck => "update checks".into(),
        Setting::Shortcut(command) => format!("the shortcut for {command}"),
        Setting::Shortcuts => "every shortcut".into(),
    }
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

fn set(edit: &Edit) -> Action {
    command("set", encode(edit))
}

fn heading(text: &str) -> Node {
    Node::text(text).size(TextSize::Title).bold().into()
}

fn label(text: &str) -> Node {
    Node::text(text).tone(Tone::Muted).max_width(LINE).into()
}

fn caption(text: &str) -> Node {
    Node::text(text).size(TextSize::Caption).tone(Tone::Muted).max_width(LINE).into()
}

fn line(text: &str) -> Node {
    Node::text(text).max_width(LINE).into()
}

fn button(text: &str, action: Action, filled: bool) -> Node {
    Node::Button { content: Box::new(Node::text(text).into()), action, label: text.into(), filled }
}

fn labelled_button(text: &str, label: String, action: Action, filled: bool) -> Node {
    Node::Button { content: Box::new(Node::text(text).into()), action, label, filled }
}

/// Keep Reset beside the label so even a full row of options gets the whole width.
fn titled(name: &str, controls: Vec<Node>, reset: Option<&Setting>) -> Node {
    let title = Node::text(name).bold().max_width(if reset.is_some() { 330.0 } else { LINE }).into();
    let mut children = vec![match reset {
        Some(setting) => Node::row([
            title,
            Node::button(
                Node::text("Reset").size(TextSize::Caption).tone(Tone::Accent).into(),
                format!("Reset {}", setting_name(setting)),
                set(&Edit::Reset(setting.clone())),
            ),
        ]),
        None => title,
    }];
    if !controls.is_empty() {
        children.push(Node::Wrap { children: controls, gap: Some(4.0) });
    }
    Node::Column { children, gap: Some(3.0), align: Align::Start }
}

/// Two settings side by side.
fn pair(left: Node, right: Node) -> Node {
    // An empty row as wide as half a line keeps the right one in its column.
    let strut = Node::Row { children: vec![Node::Spacer(0.0), Node::Spacer(0.0)], gap: Some(LINE / 2.0) };
    let left = Node::Column { children: vec![strut, left], gap: Some(0.0), align: Align::Start };
    Node::Row { children: vec![left, right], gap: Some(0.0) }
}

/// On and Off buttons, the current one filled.
fn on_off(name: &str, on: bool, set: impl Fn(bool) -> Action) -> Vec<Node> {
    let choice = |value: bool, text: &str| {
        labelled_button(text, format!("{name}: {}", text.to_lowercase()), set(value), on == value)
    };
    vec![choice(true, "On"), choice(false, "Off")]
}

/// Buttons that each switch one thing; the ones that are on are filled.
fn toggles<'a>(items: impl IntoIterator<Item = (&'a str, bool, Action)>) -> Vec<Node> {
    items
        .into_iter()
        .map(|(id, on, action)| {
            labelled_button(&capital(id), format!("{}: {}", capital(id), if on { "on" } else { "off" }), action, on)
        })
        .collect()
}

/// A Bit's closed look with its sample data, as a picture: nothing in it reacts.
fn sample_look(bit: &mut dyn Bit, kind: &mochi_bits::Kind) -> Node {
    for event in (kind.sample)() {
        bit.update(&event);
    }
    bit.closed().inert()
}

/// The looks of the Bits on the main Bar of `config` (parsed from `text`), by id; Bits that cannot be made are
/// left out and shown by name.
fn bar_looks(config: &Config, text: &str, locale: &LocaleNames) -> BTreeMap<String, Node> {
    let Ok(specs) = resolve(config, text, locale) else { return BTreeMap::new() };
    let mut looks = BTreeMap::new();
    for id in edits::zones(config).iter().flatten() {
        if looks.contains_key(id) {
            continue;
        }
        let Some(spec) = specs.get(id) else { continue };
        let Ok(mut bit) = spec.create(locale) else { continue };
        let mut look = sample_look(bit.as_mut(), spec.kind);
        if look.texts().is_empty() {
            // An icon alone, or nothing yet: say which Bit it is.
            look = Node::row([look, Node::text(capital(id)).tone(Tone::Muted).into()]);
        }
        looks.insert(id.clone(), look);
    }
    looks
}

impl EffectTarget {
    fn label(&self) -> String {
        match self {
            Self::Global => "Global".into(),
            Self::Bar(name) => format!("Bar rail: {name}"),
            Self::Bit(id) => format!("Bit: {id}"),
            Self::Blob => "Blob".into(),
            Self::Pop => "Pop".into(),
            Self::Puff => "Puff".into(),
        }
    }
}

pub(crate) struct Settings {
    path: PathBuf,
    /// mochi.toml's text when last read.
    text: String,
    /// The everyday settings, for the list of profiles.
    base: Config,
    /// The settings in the scope being edited.
    config: Config,
    scope: Scope,
    effect: EffectTarget,
    /// Some while the searchable target list is open.
    effect_filter: Option<String>,
    /// What is wrong with mochi.toml when it cannot be read or does not parse.
    broken: Option<String>,
    section: Section,
    /// The last change's problem, shown until the next change.
    message: Option<String>,
    /// Whether Mochi starts at sign-in; None when it is not installed.
    sign_in: Option<bool>,
    /// Unsubmitted shortcut edits, by command.
    drafts: BTreeMap<String, String>,
    size_drafts: BTreeMap<&'static str, String>,
    new_command: String,
    new_shortcut: String,
    new_profile: NewProfile,
    /// What the search field holds; while it is not empty, matching settings show instead of the section.
    query: String,
    focus: Option<Focus>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The Bar entry chosen in the layout (zone, index), for moving it with buttons.
    selected: Option<(usize, usize)>,
    /// Each Bit's look on the main Bar, with sample data.
    looks: BTreeMap<String, Node>,
    locale: LocaleNames,
    palette: PaletteFor,
    window: Palette,
    wallpaper: Option<Rgba>,
    sampling: bool,
    /// The name typed for an export.
    export_name: String,
    /// The path typed for an import.
    import_path: String,
    review: Option<Review>,
    /// The last file Tune wrote for the user (an export, a colour template), to show in Explorer.
    saved: Option<PathBuf>,
    /// What the last action did, when there is more to say than the window shows.
    notice: Option<String>,
    updating: Updating,
    reports: Vec<crash::Report>,
    waker: Option<Waker>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
}

impl Settings {
    /// Settings for mochi.toml at `path`, nothing read yet; Bits' looks use `locale`, colour templates `palette`.
    pub fn new(path: PathBuf, locale: LocaleNames, palette: PaletteFor) -> Self {
        let (tx, rx) = mpsc::channel();
        let window = palette(&GlazeConfig::default());
        Self {
            path,
            window,
            wallpaper: None,
            sampling: false,
            text: String::new(),
            base: Config::default(),
            config: Config::default(),
            scope: Scope::Everyday,
            effect: EffectTarget::Global,
            effect_filter: None,
            broken: None,
            section: Section::General,
            message: None,
            sign_in: None,
            drafts: BTreeMap::new(),
            size_drafts: BTreeMap::new(),
            new_command: String::new(),
            new_shortcut: String::new(),
            new_profile: NewProfile::default(),
            query: String::new(),
            focus: None,
            undo: Vec::new(),
            redo: Vec::new(),
            selected: None,
            looks: BTreeMap::new(),
            locale,
            palette,
            export_name: String::new(),
            import_path: String::new(),
            review: None,
            saved: None,
            notice: None,
            updating: Updating::Idle,
            reports: Vec::new(),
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

    /// Switching away to look up a shortcut must not discard unfinished edits.
    fn reload(&mut self, initial: bool) {
        match self.read() {
            Ok(text) if initial || text != self.text => self.external(text),
            Ok(text) if self.broken.is_some() => self.take(text),
            Ok(_) => {}
            Err(e) => self.broken = Some(e),
        }
        self.sign_in = install::installed_exe().map(|_| install::start_at_sign_in());
        self.reports = crash::reports();
    }

    /// Bar positions, import warnings and undo steps only apply to the file they were shown for.
    fn external(&mut self, text: String) {
        self.size_drafts.clear();
        self.undo.clear();
        self.redo.clear();
        self.review = None;
        self.take(text);
    }

    /// Shows the settings in `text`.
    fn take(&mut self, text: String) {
        self.selected = None;
        let old_keys = std::mem::take(&mut self.config.keys);
        self.base = match Config::parse(&text) {
            Ok(base) => base,
            Err(e) => {
                self.base = Config::default();
                self.config = Config::default();
                self.broken = Some(e.to_string());
                self.effect = EffectTarget::Global;
                self.size_drafts.clear();
                self.looks.clear();
                self.drafts.clear();
                self.text = text;
                return;
            }
        };
        if let Scope::Profile(name) = &self.scope
            && !self.base.profile.contains_key(name)
        {
            self.scope = Scope::Everyday;
            self.size_drafts.clear();
            self.drafts.clear();
        }
        match self.scope.config(&text) {
            Ok((config, scoped)) => {
                self.looks = bar_looks(&config, &scoped, &self.locale);
                self.config = config;
                self.broken = None;
            }
            Err(e) => {
                self.config = self.base.clone();
                self.broken = Some(e);
            }
        }
        if !self.effect.available(&self.config) {
            self.select_effect(EffectTarget::Global);
        }
        self.refresh_colours();
        // Keep only drafts whose underlying shortcut has not changed.
        self.drafts.retain(|name, _| {
            old_keys.get(name).is_some_and(|old| {
                self.config
                    .keys
                    .get(name)
                    .is_some_and(|new| !new.get_ref().is_empty() && old.get_ref() == new.get_ref())
            })
        });
        self.text = text;
    }

    fn palette_for(&self, glaze: &GlazeConfig) -> Palette {
        if glaze.colour.get_ref() == "wallpaper"
            && let Some(base) = self.wallpaper
        {
            return Palette::toned((self.palette)(&GlazeConfig::default()).scheme, base);
        }
        (self.palette)(glaze)
    }

    fn refresh_colours(&mut self) {
        let mode = self.config.glaze.colour.get_ref().as_str();
        if (mode == "wallpaper" || self.section == Section::Style)
            && self.wallpaper.is_none()
            && !self.sampling
            && let Some(waker) = self.waker
        {
            let tx = self.tx.clone();
            self.sampling = std::thread::Builder::new()
                .name("mochi-tune-wallpaper".into())
                .spawn(move || {
                    let colour = mochi_windows::colours::wallpaper_pixels().as_deref().and_then(dominant);
                    let _ = tx.send(Done::Wallpaper(colour));
                    waker.wake();
                })
                .is_ok();
        }
        let shell = self.palette_for(&self.config.glaze);
        self.window = if mode.starts_with('#') {
            let system = (self.palette)(&GlazeConfig::default());
            Palette::toned(system.scheme, shell.surface.with_alpha(255))
        } else {
            shell
        };
    }

    /// Makes `edit` to mochi.toml when the result is valid, else shows why not. A change that changes the file can
    /// be undone.
    fn change(&mut self, edit: &Edit) {
        let result = self.read().and_then(|before| {
            if before != self.text {
                // In particular, a position on the Bar may now refer to a different Bit.
                self.external(before);
                return Err("mochi.toml changed outside Tune. Review the new settings and try again.".into());
            }
            let after = edits::apply(&before, &self.scope, &self.effect, edit)?;
            if after != before {
                write_atomically(&self.path, &after).map_err(|e| format!("Cannot save mochi.toml: {e}"))?;
            }
            Ok((before, after))
        });
        match result {
            Ok((before, after)) => {
                self.message = None;
                self.notice = None;
                match edit {
                    Edit::Shortcut { command, .. } | Edit::Reset(Setting::Shortcut(command)) => {
                        self.drafts.remove(command.trim());
                    }
                    Edit::Reset(Setting::Shortcuts) => self.drafts.clear(),
                    Edit::Choice(choice, _) | Edit::Reset(Setting::Choice(choice)) => {
                        self.size_drafts.remove(choice_id(*choice));
                    }
                    _ => {}
                }
                if before != after {
                    self.take(after.clone());
                    self.undo.push(Step { label: describe(edit), before, after });
                    if self.undo.len() > MAX_UNDO {
                        self.undo.remove(0);
                    }
                    self.redo.clear();
                }
            }
            Err(e) => self.message = Some(e),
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
        self.size_drafts.clear();
        self.take(wanted.clone());
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        to.push(from.pop().expect("history step just restored"));
    }

    fn open_section(&mut self, section: Section) {
        self.section = section;
        self.effect_filter = None;
        self.focus = Some(Focus::Top);
        self.message = None;
        self.notice = None;
        self.query.clear();
        if section == Section::Style {
            self.refresh_colours();
        }
        if section == Section::Crashes {
            crash::mark_seen();
            self.reports = crash::reports();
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

    /// A Reset button for `setting` when it is written in the scope being edited.
    fn reset(&self, setting: Setting) -> Option<Setting> {
        edits::is_set(&self.text, &self.config, &self.scope, &self.effect, &setting).then_some(setting)
    }

    fn general(&self) -> Vec<Entry> {
        let sign_in = match self.sign_in {
            Some(on) => titled(
                "Start Mochi when I sign in",
                on_off("Start Mochi when I sign in", on, |v| command("sign-in", if v { "on" } else { "off" })),
                None,
            ),
            None => Node::column([
                label("Start Mochi when I sign in"),
                line("Mochi is not installed, so it cannot start by itself."),
            ]),
        };
        let daily = edits::daily_check(&self.base);
        // Update checks are the same in every profile, so this reads and resets the everyday settings.
        let reset = edits::is_set(&self.text, &self.base, &Scope::Everyday, &self.effect, &Setting::DailyCheck);
        vec![
            Entry::new("start sign in login startup windows", sign_in),
            Entry::new(
                "look for updates once a day daily check",
                titled(
                    "Look for updates once a day",
                    on_off("Look for updates once a day", daily, |v| set(&Edit::DailyCheck(v))),
                    reset.then_some(&Setting::DailyCheck),
                ),
            ),
            Entry::new(
                "version edit mochi.toml file text",
                Node::column([
                    label(&format!("Mochi Shell  ·  Version {}", mochi_fresh::VERSION)),
                    line("Changes are saved automatically to mochi.toml."),
                    button("Edit mochi.toml", Action::command("edit-file"), false),
                ]),
            ),
        ]
    }

    fn elements(&self) -> Vec<Entry> {
        let c = &self.config;
        let zones = self.reset(Setting::Zones);
        vec![
            Entry::new(
                "blob island keep rest look date time clock beside activities media song playing",
                pair(
                    titled("Blob", on_off("Blob", edits::blob_on(c), |v| set(&Edit::Blob(v))), zones.as_ref()),
                    titled(
                        "Rest look beside activities",
                        on_off("Rest look beside activities", c.blob.keep_rest, |v| set(&Edit::KeepRest(v))),
                        self.reset(Setting::KeepRest).as_ref(),
                    ),
                ),
            ),
            Entry::new(
                "blob tabs home media calendar weather todo to-do timers world clock clipboard pocket",
                titled(
                    "Blob tabs",
                    toggles(TABS.iter().map(|id| {
                        let on = edits::tab_on(c, id);
                        (*id, on, set(&Edit::Tab(id.to_string(), !on)))
                    })),
                    self.reset(Setting::Tabs).as_ref(),
                ),
            ),
            Entry::new(
                "puff pop-ups volume brightness microphone caps lock battery osd pop launcher search apps",
                pair(
                    titled(
                        "Puff: volume and other pop-ups",
                        on_off("Puff", edits::puff_on(c), |v| set(&Edit::Puff(v))),
                        self.reset(Setting::Puff).as_ref(),
                    ),
                    titled(
                        "Pop: the launcher",
                        on_off("Pop", c.pop.enabled, |v| set(&Edit::Pop(v))),
                        self.reset(Setting::Pop).as_ref(),
                    ),
                ),
            ),
            Entry::new(
                "flip alt tab switcher windows box start menu win key pinned apps recent files",
                pair(
                    titled(
                        "Flip: switcher on Alt+Tab",
                        on_off("Flip", c.flip.enabled, |v| set(&Edit::Flip(v))),
                        self.reset(Setting::Flip).as_ref(),
                    ),
                    titled(
                        "Box: start menu on Win",
                        on_off("Box", c.start.enabled, |v| set(&Edit::Box(v))),
                        self.reset(Setting::Box).as_ref(),
                    ),
                ),
            ),
            Entry::new(
                "spread overview task view virtual desktops win tab snap zones layout tile windows sets shift drag",
                pair(
                    titled(
                        "Spread: overview on Win+Tab",
                        on_off("Spread", c.spread.enabled, |v| set(&Edit::Spread(v))),
                        self.reset(Setting::Spread).as_ref(),
                    ),
                    titled(
                        "Snap: zones for windows",
                        on_off("Snap", c.snap.enabled, |v| set(&Edit::Snap(v))),
                        self.reset(Setting::Snap).as_ref(),
                    ),
                ),
            ),
            Entry::new(
                "bar bits window system clock power",
                titled(
                    "Bar",
                    toggles(BAR_BITS.iter().map(|id| {
                        let on = edits::bar_bit_on(c, id);
                        (*id, on, set(&Edit::BarBit(id.to_string(), !on)))
                    })),
                    zones.as_ref(),
                ),
            ),
        ]
    }

    /// The look of an entry on the Bar, `id` being a Bit's or the Blob's place.
    fn look(&self, id: &str) -> Node {
        if id == BLOB {
            return Node::row([Node::icon_sized(glyph::MORE, TextSize::Body, Tone::Muted), Node::text("Blob").into()]);
        }
        self.looks.get(id).cloned().unwrap_or_else(|| Node::text(capital(id)).into())
    }

    fn layout(&self) -> Vec<Entry> {
        let zones = edits::zones(&self.config);
        let mut out = vec![label("Drag a Bit to another place, or select it to move or remove it.")];
        for (z, ids) in zones.iter().enumerate() {
            let mut row = vec![Node::text(capital(ZONES[z])).tone(Tone::Muted).into()];
            let place = zone_place(z);
            row.extend(ids.iter().enumerate().map(|(i, id)| {
                let state = if self.selected == Some((z, i)) { ItemState::Attention } else { ItemState::Active };
                Node::item(self.look(id), format!("{z}:{i}"), format!("{} {place}", capital(id)), state)
            }));
            row.push(Node::item(
                Node::icon_sized(glyph::ADD, TextSize::Caption, Tone::Muted),
                format!("end:{z}"),
                format!("End of the {} zone", ZONES[z]),
                ItemState::Plain,
            ));
            out.push(Node::Wrap { children: row, gap: None });
        }
        if let Some((z, i)) = self.selected {
            let id = &zones[z][i];
            let mut row = vec![Node::text(format!("{} {}", capital(id), zone_place(z))).max_width(200.0).into()];
            for (direction, icon, word) in [(-1, glyph::CHEVRON_LEFT, "left"), (1, glyph::CHEVRON_RIGHT, "right")] {
                if let Some(to) = edits::step(&zones, (z, i), direction) {
                    let label = format!("Move {id} {word}");
                    row.push(Node::icon_button(icon, label, set(&Edit::Move { from: (z, i), to })));
                }
            }
            row.push(labelled_button("Remove", format!("Remove {id} from the Bar"), set(&Edit::Unplace(z, i)), false));
            out.push(Node::row(row));
        }
        let placed: Vec<&String> = zones.iter().flatten().collect();
        let mut offered: Vec<String> = Vec::new();
        let candidates = std::iter::once(BLOB)
            .chain(KINDS.iter().map(|k| k.name).filter(|name| !matches!(*name, "custom" | "home")))
            .chain(self.config.bit.keys().map(String::as_str));
        for id in candidates {
            if !placed.iter().any(|p| *p == id) && !offered.iter().any(|o| o == id) {
                offered.push(id.to_string());
            }
        }
        if !offered.is_empty() {
            out.push(label("Add to the Bar:"));
            let cells = offered.iter().map(|id| {
                let zone = if id == BLOB { 1 } else { 2 };
                labelled_button(
                    &capital(id),
                    format!("Add {id} to the Bar"),
                    set(&Edit::Place(id.clone(), zone)),
                    false,
                )
            });
            out.push(Node::Grid { columns: 5, cells: cells.collect() });
        }
        if let Some(reset) = self.reset(Setting::Zones) {
            out.push(titled("Bar layout", Vec::new(), Some(&reset)));
        }
        let node = Node::Column { children: out, gap: Some(8.0), align: mochi_ui::Align::Start };
        let monitors = Choice::Screens;
        let current = monitors.current(&self.config);
        let mut row = vec![Node::text(choice_label(monitors)).bold().into()];
        for &value in monitors.options() {
            let label = if value == "main" { "Main only" } else { "All" };
            row.push(labelled_button(
                label,
                format!("Bar monitors: {label}"),
                set(&Edit::Choice(monitors, value.into())),
                current == value,
            ));
        }
        if let Some(reset) = self.reset(Setting::Choice(monitors)) {
            row.push(button("Reset", set(&Edit::Reset(reset)), false));
        }
        vec![
            Entry::new("bar monitors screens displays primary main only all", Node::row(row)),
            Entry {
                words: "bar layout zones left centre right drag move add remove bits preview order".into(),
                node,
                tall: Some("Bar layout"),
            },
        ]
    }

    fn effect_targets(&self, filter: &str) -> impl Iterator<Item = (EffectTarget, String)> {
        let query = filter.trim().to_lowercase();
        let bars = self.config.bar.keys().cloned().map(EffectTarget::Bar);
        let bits: BTreeSet<_> = self.config.bar.values().flat_map(|bar| bar.bit_ids().map(|id| id.get_ref())).collect();
        [EffectTarget::Global, EffectTarget::Blob, EffectTarget::Pop, EffectTarget::Puff]
            .into_iter()
            .chain(bars)
            .chain(bits.into_iter().cloned().map(EffectTarget::Bit))
            .filter_map(move |target| {
                let label = target.label();
                (query.is_empty() || label.to_lowercase().contains(&query)).then_some((target, label))
            })
    }

    fn select_effect(&mut self, target: EffectTarget) {
        if self.effect != target {
            self.effect = target;
            for choice in Choice::TARGETED {
                self.size_drafts.remove(choice_id(choice));
            }
            self.message = None;
        }
    }

    fn effect_picker(&self, page: &mut page::Page<'_>, filter: &str) {
        page.line(Node::row([
            Node::input(filter, "Find a Bar, Bit or panel", "effect-filter", 240.0).on_submit("effect-first"),
            button("Cancel", Action::command("effect-cancel"), false),
        ]));
        let items: Vec<_> = self
            .effect_targets(filter)
            .map(|(target, label)| ListItem {
                content: Node::text(&label).max_width(LINE).into(),
                action: Some(command("effect-target", &label)),
                label,
                selected: target == self.effect,
            })
            .collect();
        if items.is_empty() {
            page.line(caption("No matching targets."));
        } else {
            page.line(Node::List(items));
        }
    }

    fn effects(&self, page: &mut page::Page<'_>) {
        if let Some(filter) = &self.effect_filter {
            self.effect_picker(page, filter);
            return;
        }
        page.line(Node::row([
            labelled_button("Change target", "Change effects target".into(), Action::command("effect-pick"), false),
            Node::text(self.effect.label()).bold().max_width(300.0).into(),
        ]));
        page.line(caption(if self.effect == EffectTarget::Global {
            "Blur and tint affect glass. Set border width to 0 to hide borders."
        } else {
            "Unset effects inherit Global. Blur and tint affect glass only."
        }));
        if matches!(self.effect, EffectTarget::Bar(_)) {
            page.choices(self, &[Choice::Rail]);
        }
        page.choices(self, &Choice::TARGETED);
        if self.effect == EffectTarget::Global {
            page.choices(self, &Choice::GLOBAL_ONLY);
        }
    }

    fn choice_editor(&self, choice: Choice, current: &str) -> Option<Node> {
        let hex = choice == Choice::BorderColour;
        if !choice.numeric() && !hex {
            return None;
        }
        let id = choice_id(choice);
        let draft = self.size_drafts.get(id).map_or("", String::as_str);
        let hint = if !choice.options().contains(&current) {
            current
        } else if hex {
            "#rrggbb"
        } else {
            "Custom"
        };
        let save = format!("size-save:{id}");
        let width = if hex { 88.0 } else { 76.0 };
        let input = Node::input(draft, hint, format!("size-edit:{id}"), width).on_submit(save.clone());
        let apply = labelled_button("Apply", format!("Apply {}", choice_label(choice)), Action::command(save), false);
        Some(Node::Row { children: vec![input, apply], gap: Some(4.0) })
    }

    fn shows_choice(&self, choice: Choice) -> bool {
        choice != Choice::BlobEdge || self.config.bar.values().any(|bar| bar.has_blob() && bar.edge.is_vertical())
    }

    fn choices(&self, choices: &[Choice]) -> Vec<Entry> {
        let mut out = Vec::new();
        for &choice in choices {
            if !self.shows_choice(choice) {
                continue;
            }
            let current = choice.current_for(&self.config, &self.effect);
            let buttons: Vec<Node> = choice
                .options()
                .iter()
                .map(|value| {
                    let label = format!("{}: {value}", choice_label(choice));
                    labelled_button(
                        &capital(value),
                        label,
                        set(&Edit::Choice(choice, value.to_string())),
                        current == *value,
                    )
                })
                .collect();
            let reset = self.reset(Setting::Choice(choice));
            let mut controls =
                if buttons.len() > 5 { vec![Node::Grid { columns: 4, cells: buttons }] } else { buttons };
            let mut words = format!("{} {} style look", choice_label(choice), choice.options().join(" "));
            words.push_str(match choice {
                Choice::Rail => " background track",
                Choice::Blur => " acrylic backdrop",
                Choice::TintOpacity => " glass acrylic opacity transparency",
                Choice::BorderOpacity => " opacity transparency outline",
                Choice::BorderWidth => " thickness outline",
                Choice::BorderColour => " color hex outline",
                Choice::Radius | Choice::PillRadius => " corner rounded",
                Choice::Gap => " spacing",
                Choice::FontSize => " text",
                _ => "",
            });
            if let Some(editor) = self.choice_editor(choice, &current) {
                words.push_str(" custom");
                if Choice::STYLE.contains(&choice) {
                    words.push_str(" bar size");
                }
                controls.push(editor);
            }
            let name = choice_label(choice);
            let mut name = if current.starts_with('#') { format!("{name}  ·  {current}") } else { name.to_string() };
            if !Choice::STYLE.contains(&choice) {
                let target = if Choice::TARGETED.contains(&choice) || choice == Choice::Rail {
                    self.effect.label()
                } else {
                    EffectTarget::Global.label()
                };
                words.push_str(&format!(" {target}"));
                name = format!("{name}  ·  {target}");
            }
            out.push(Entry::new(&words, titled(&name, controls, reset.as_ref())));
        }
        out
    }

    fn style(&self) -> Vec<Entry> {
        let mut out = self.choices(&Choice::STYLE);
        out.push(Entry::new(
            "motion animation animations",
            titled(
                "Motion",
                on_off("Motion", self.config.glaze.motion, |v| set(&Edit::Motion(v))),
                self.reset(Setting::Motion).as_ref(),
            ),
        ));
        out
    }

    fn shortcuts(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        for (name, saved) in edits::shortcuts(&self.config) {
            let draft = self.drafts.get(name).unwrap_or_else(|| saved.get_ref());
            let description = BUILT_IN.iter().find(|(n, _)| n == name).map_or(name.as_str(), |(_, d)| d);
            let mut row = vec![
                Node::column([
                    Node::text(description).max_width(180.0).into(),
                    Node::text(name).size(TextSize::Caption).tone(Tone::Muted).max_width(180.0).into(),
                ]),
                Node::input(draft, "Shortcut", format!("key-edit:{name}"), 150.0).on_submit(format!("key-save:{name}")),
            ];
            if let Some(reset) = self.reset(Setting::Shortcut(name.clone())) {
                let action = set(&Edit::Reset(reset));
                row.push(Node::icon_button(glyph::REFRESH, format!("Reset the shortcut for {name}"), action));
            }
            row.push(Node::icon_button(
                glyph::CLOSE,
                format!("Remove the shortcut for {name}"),
                set(&Edit::RemoveShortcut(name.clone())),
            ));
            // Search the saved keys: editing a matching field must not make its own row vanish.
            let words = format!("shortcut keys hotkey {description} {name} {}", saved.get_ref());
            out.push(Entry::new(&words, Node::Wrap { children: row, gap: Some(6.0) }));
        }
        if out.is_empty() {
            out.push(Entry::new("shortcut keys hotkey", line("No shortcuts.")));
        }
        out.push(Entry::new(
            "add shortcut keys hotkey command",
            Node::column([
                label("Add a command and shortcut, e.g. Win+Alt+T"),
                Node::row([
                    Node::input(&self.new_command, "Command, e.g. tune.open", "new-command", 200.0)
                        .on_submit("key-add"),
                    Node::input(&self.new_shortcut, "Shortcut", "new-shortcut", 150.0).on_submit("key-add"),
                    button("Add", Action::command("key-add"), false),
                ]),
            ]),
        ));
        if let Some(reset) = self.reset(Setting::Shortcuts) {
            let text = if self.scope == Scope::Everyday {
                "Every shortcut back to the defaults"
            } else {
                "No changes to shortcuts"
            };
            out.push(Entry::new("reset shortcuts keys hotkey defaults", titled(text, Vec::new(), Some(&reset))));
        }
        out
    }

    fn profiles(&self) -> Vec<Entry> {
        let mut out = vec![Entry::new(
            "profiles profile everyday",
            Node::column([
                line("A profile changes settings while its conditions hold: a number of"),
                line("screens, a time of day, or an app in front."),
                labelled_button(
                    "Everyday settings",
                    "Edit the everyday settings".into(),
                    command("scope", ""),
                    self.scope == Scope::Everyday,
                ),
            ]),
        )];
        for profile in self.base.profiles() {
            let editing = self.scope == Scope::Profile(profile.name.clone());
            let summary = profile.summary();
            out.push(Entry::new(
                &format!("profile {} {summary}", profile.name),
                Node::row([
                    labelled_button(
                        "Edit",
                        format!("Edit the settings of profile {}", profile.name),
                        command("scope", &profile.name),
                        editing,
                    ),
                    Node::icon_button(
                        glyph::CLOSE,
                        format!("Remove profile {}", profile.name),
                        set(&Edit::RemoveProfile(profile.name.clone())),
                    ),
                    Node::column([
                        Node::text(&profile.name).bold().max_width(300.0).into(),
                        Node::text(summary).size(TextSize::Caption).tone(Tone::Muted).max_width(300.0).into(),
                    ]),
                ]),
            ));
        }
        let p = &self.new_profile;
        out.push(Entry::new(
            "add profile screens time apps",
            Node::column([
                label("New profile: fill in only the conditions it needs"),
                Node::row([
                    Node::input(&p.name, "Name, e.g. laptop", "profile-name", 140.0).on_submit("profile-add"),
                    Node::input(&p.screens, "Screens", "profile-screens", 80.0).on_submit("profile-add"),
                    Node::input(&p.time, "Time, 09:00-17:00", "profile-time", 140.0).on_submit("profile-add"),
                ]),
                Node::row([
                    Node::input(&p.apps, "Apps, e.g. code, teams", "profile-apps", 240.0).on_submit("profile-add"),
                    button("Add", Action::command("profile-add"), false),
                ]),
            ]),
        ));
        out
    }

    fn updates(&self) -> Vec<Entry> {
        let mut out = vec![
            line("Updates come from github.com/barttob/mochi and are signed,"),
            line("so only Mochi's own releases install."),
            label(&format!("This is version {}.", mochi_fresh::VERSION)),
        ];
        let busy = matches!(self.updating, Updating::Checking | Updating::Downloading);
        if !busy {
            out.push(button("Check for updates", Action::command("update-check"), false));
        }
        match &self.updating {
            Updating::Idle => {}
            Updating::Checking => out.push(line("Looking for updates…")),
            Updating::Downloading => out.push(line("Downloading…")),
            Updating::UpToDate => out.push(line("Mochi is up to date.")),
            Updating::Failed(e) => out.push(Node::text(capital(e)).tone(Tone::Warning).max_width(LINE).into()),
            Updating::Found(m) => {
                out.push(Node::text(format!("Version {} is available", m.version)).bold().into());
                out.extend(wrap(&m.notes, 70).iter().take(4).map(|l| line(l)));
                out.push(button(&format!("Install version {}", m.version), Action::command("update-install"), true));
            }
        }
        let node = Node::Column { children: out, gap: Some(14.0), align: mochi_ui::Align::Start };
        vec![Entry { words: "updates check install version new fresh".into(), node, tall: Some("Updates") }]
    }

    fn crashes(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        if self.reports.is_empty() {
            out.push(line("No crash reports"));
        }
        for (i, report) in self.reports.iter().enumerate().take(MAX_REPORTS) {
            // Buttons first, so they line up whatever the summaries' widths.
            out.push(Node::row([
                button("Send", command("crash-send", i.to_string()), false),
                button("Delete", command("crash-delete", i.to_string()), false),
                Node::column([
                    Node::text(&report.when).size(TextSize::Caption).tone(Tone::Muted).into(),
                    Node::text(&report.summary).max_width(320.0).into(),
                ]),
            ]));
        }
        if self.reports.len() > MAX_REPORTS {
            out.push(label(&format!("{} more in the folder", self.reports.len() - MAX_REPORTS)));
        }
        out.push(Node::Column {
            children: vec![
                caption("Send opens GitHub with the report in the link. GitHub receives it then."),
                caption("Only submit the issue if you want to make the report public."),
            ],
            gap: Some(3.0),
            align: Align::Start,
        });
        out.push(button("Open folder", Action::command("crash-folder"), false));
        let node = Node::Column { children: out, gap: Some(14.0), align: mochi_ui::Align::Start };
        vec![Entry { words: "crash reports errors send delete folder".into(), node, tall: Some("Crash reports") }]
    }

    /// The folder next to mochi.toml where Tune puts what it writes for the user.
    fn folder(&self, name: &str) -> PathBuf {
        self.path.parent().map_or_else(|| PathBuf::from(name), |dir| dir.join(name))
    }

    fn flavours(&self) -> Vec<Entry> {
        if let Some(review) = &self.review {
            return vec![self.review_entry(review)];
        }
        let base = &self.base;
        let current = base.flavour_name();
        let all = base.flavours();
        let buttons = all
            .iter()
            .map(|f| {
                let name = title(&f.name);
                labelled_button(
                    &name,
                    format!("Flavour: {name}"),
                    set(&Edit::Flavour(f.name.clone())),
                    f.name == current,
                )
            })
            .collect();
        let mut look =
            vec![label("Flavour: a look laid under your own settings"), Node::Grid { columns: 5, cells: buttons }];
        if let Some(chosen) = all.iter().find(|f| f.name == current) {
            let lines = wrap(&chosen.description, 50).into_iter().map(|l| Node::text(l).tone(Tone::Muted).into());
            let mut row =
                vec![Node::Column { children: lines.collect(), gap: Some(0.0), align: mochi_ui::Align::Start }];
            if !flavour::BUILT_IN.contains(&chosen.name.as_str()) {
                let action = set(&Edit::RemoveFlavour(chosen.name.clone()));
                row.push(labelled_button("Remove", format!("Remove the flavour {}", chosen.name), action, false));
            }
            look.push(Node::row(row));
        }
        let hidden = edits::overridden(&self.text, base);
        if !hidden.is_empty() {
            // The key, and its table when that is not obvious: `colour`, `style (blob)`, `edge (bar.main)`.
            let keys: Vec<String> = hidden
                .iter()
                .map(|(table, key)| if table == "glaze" { key.clone() } else { format!("{key} ({table})") })
                .collect();
            let sentence = format!("Your own settings hide some of {}'s: {}", title(current), keys.join(", "));
            look.extend(wrap(&sentence, 64).iter().map(|l| line(l)));
            look.push(labelled_button(
                &format!("Use {}'s", title(current)),
                format!("Remove your own {} so {}'s show", keys.join(", "), title(current)),
                set(&Edit::FlavourLook),
                false,
            ));
        }
        let names: Vec<String> = all.iter().map(|f| f.name.clone()).collect();
        let mut export = vec![
            label("Share this look as a file"),
            Node::row([
                Node::input(&self.export_name, "Name, e.g. my-look", "export-name", 180.0).on_submit("export"),
                button("Export", Action::command("export"), false),
            ]),
        ];
        if let Some(saved) = &self.saved {
            export.push(Node::row([
                Node::text(saved.to_string_lossy()).size(TextSize::Caption).tone(Tone::Muted).max_width(300.0).into(),
                button("Show it", Action::command("show-saved"), false),
            ]));
        }
        vec![
            Entry::new(&format!("flavour flavours look theme {}", names.join(" ")), Node::column(look)),
            Entry::new("export share flavour file look", Node::column(export)),
            Entry::new(
                "import open flavour file",
                Node::column([
                    label("Import a flavour file: Tune shows what it would run first"),
                    Node::row([
                        Node::input(&self.import_path, "Path to a .toml file", "import-path", 280.0)
                            .on_submit("import-open"),
                        button("Open", Action::command("import-open"), false),
                    ]),
                ]),
            ),
            Entry::new(
                "colours colors templates windows terminal vs code vscode theme scheme",
                Node::column([
                    label("These colours in other apps"),
                    Node::row([
                        button("Windows Terminal", Action::command("template-terminal"), false),
                        button("VS Code", Action::command("template-vscode"), false),
                    ]),
                ]),
            ),
        ]
    }

    /// What an opened flavour file would change and run, with Import and Cancel.
    fn review_entry(&self, review: &Review) -> Entry {
        let f = &review.flavour;
        let mut out = vec![
            Node::text(format!("Import the flavour {}?", title(&f.name))).bold().max_width(LINE).into(),
            line(&f.description),
        ];
        let tables: Vec<&str> = f.changes.keys().map(String::as_str).collect();
        out.push(label(&if tables.is_empty() {
            "It changes nothing.".to_string()
        } else {
            format!("It changes: {}", tables.join(", "))
        }));
        if review.runs.is_empty() {
            out.push(line("It runs no commands and reaches no addresses."));
        } else {
            let pages = review.runs.len().div_ceil(RUNS_PAGE);
            out.push(label(&format!("Everything it would run or reach ({}):", review.runs.len())));
            out.extend(review.runs.iter().skip(review.page * RUNS_PAGE).take(RUNS_PAGE).map(|run| line(run)));
            if pages > 1 {
                out.push(Node::row([
                    caption(&format!("Page {} of {pages}", review.page + 1)),
                    button("Next", Action::command("review-next"), false),
                ]));
            }
        }
        if review.replaces {
            out.push(
                Node::text(format!("It replaces the flavour {} you have.", title(&f.name))).tone(Tone::Warning).into(),
            );
        }
        out.push(Node::row([
            labelled_button(
                "Import and use",
                format!("Import and use {}", f.name),
                Action::command("import-yes"),
                true,
            ),
            button("Cancel", Action::command("import-no"), false),
        ]));
        let node = Node::Column { children: out, gap: Some(8.0), align: mochi_ui::Align::Start };
        Entry::new("import flavour", node)
    }

    /// Opens the flavour file typed for import and shows what it would do.
    fn open_import(&mut self) {
        let path = self.import_path.trim().trim_matches('"');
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
        let name = self.export_name.trim().to_string();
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
                self.export_name.clear();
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

    fn entries(&self, section: Section) -> Vec<Entry> {
        match section {
            Section::General => self.general(),
            Section::Elements => self.elements(),
            Section::Layout => self.layout(),
            Section::Style => self.style(),
            Section::Effects => {
                let mut entries = self.choices(&Choice::TARGETED);
                if matches!(self.effect, EffectTarget::Bar(_)) {
                    entries.extend(self.choices(&[Choice::Rail]));
                }
                entries.extend(self.choices(&Choice::GLOBAL_ONLY));
                entries.push(Entry::new(
                    "change target global bar rail background track bit blob pop puff",
                    button("Change effects target", Action::command("effect-pick"), false),
                ));
                entries
            }
            Section::Shortcuts => self.shortcuts(),
            Section::Profiles => self.profiles(),
            Section::Flavours => self.flavours(),
            Section::Updates => self.updates(),
            Section::Crashes => self.crashes(),
        }
    }

    /// The settings matching the search, each under its section's name; a tall one as a button to its section.
    fn results(&self) -> Vec<Node> {
        let query = self.query.to_lowercase();
        let mut out = Vec::new();
        let mut more = 0;
        for section in Section::ALL {
            let name = section.name().to_lowercase();
            for entry in self.entries(section) {
                if !query.split_whitespace().all(|word| entry.words.contains(word) || name.contains(word)) {
                    continue;
                }
                if out.len() >= MAX_RESULTS {
                    more += 1;
                    continue;
                }
                let node = match entry.tall {
                    Some(name) => labelled_button(
                        &format!("Open {name}"),
                        format!("Open the {name} section"),
                        command("section", section.index().to_string()),
                        false,
                    ),
                    None => entry.node,
                };
                out.push(Node::Column {
                    children: vec![caption(section.name()), node],
                    gap: Some(4.0),
                    align: Align::Start,
                });
            }
        }
        if out.is_empty() {
            out.push(line(&format!("No setting matches \"{}\".", self.query)));
        } else if more > 0 {
            out.push(label(&format!("{more} more: type more words to narrow it down")));
        }
        out
    }

    /// Which settings changes go to, while a profile is being edited.
    fn scope_banner(&self) -> Option<Node> {
        let Scope::Profile(name) = &self.scope else { return None };
        Some(Node::row([
            Node::icon_sized(glyph::INFO, TextSize::Body, Tone::Accent),
            Node::text(format!("Editing profile \"{name}\"")).max_width(270.0).into(),
            labelled_button("Everyday settings", "Edit the everyday settings".into(), command("scope", ""), false),
        ]))
    }

    fn drop_on(&mut self, from: (usize, usize), onto: &str) {
        let zones = edits::zones(&self.config);
        let target = match onto.split_once(':') {
            Some(("end", zone)) => zone.parse::<usize>().ok().filter(|z| *z < zones.len()).map(|z| (z, zones[z].len())),
            _ => parse_place(onto),
        };
        let Some(target) = target else { return };
        let to = edits::landing(from, target);
        self.change(&Edit::Move { from, to });
        if self.message.is_none() {
            self.selected = Some(to);
        }
    }
}

/// Where zone `zone` is, as a sentence ends: "on the left", "in the centre".
fn zone_place(zone: usize) -> &'static str {
    match zone {
        0 => "on the left",
        1 => "in the centre",
        _ => "on the right",
    }
}

/// The (zone, index) of a Bar entry's item key.
fn parse_place(key: &str) -> Option<(usize, usize)> {
    let (zone, index) = key.split_once(':')?;
    Some((zone.parse().ok()?, index.parse().ok()?))
}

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
                        Node::icon_sized(s.icon(), TextSize::Subtitle, tone),
                        if selected { name.bold().into() } else { name.into() },
                        Node::Spacer(28.0),
                    ],
                    gap: Some(9.0),
                },
                action: Some(command("section", s.index().to_string())),
                label: s.name().into(),
                selected,
            }
        };
        let group = |items: &[Section]| Node::List(items.iter().copied().map(section).collect());
        let mut children = vec![
            Node::row([Node::icon_sized(glyph::SETTINGS, TextSize::Title, Tone::Accent), heading("Tune")]),
            Node::Spacer(5.0),
            Node::input(&self.query, "Search settings    Ctrl+F", "search", 176.0).on_submit("search-results"),
            Node::Spacer(10.0),
            group(&Section::ALL[..6]),
            Node::Spacer(8.0),
            group(&Section::ALL[6..8]),
            Node::Spacer(8.0),
            group(&Section::ALL[8..]),
        ];
        let mut history = Vec::new();
        if let Some(step) = self.undo.last() {
            history.push(labelled_button("Undo", format!("Undo: {}", step.label), Action::command("undo"), false));
        }
        if let Some(step) = self.redo.last() {
            history.push(labelled_button("Redo", format!("Redo: {}", step.label), Action::command("redo"), false));
        }
        if !history.is_empty() {
            children.push(Node::Spacer(8.0));
            children.push(Node::row(history));
        }
        Some(Node::Column { children, gap: Some(4.0), align: mochi_ui::Align::Start })
    }

    fn body(&self, width: f32, theme: &Theme, measure: &dyn Measure) -> Laid {
        let mut page = page::Page::new(width, theme, measure);
        let searching = !self.query.trim().is_empty();
        page.line(heading(if searching { "Search" } else { self.section.name() }));
        let mut out = Vec::new();
        if let Some(problem) = &self.broken {
            out.push(Node::row([
                Node::icon_sized(glyph::WARNING, TextSize::Body, Tone::Warning),
                Node::text(problem).tone(Tone::Warning).max_width(LINE - 30.0).into(),
            ]));
        }
        if !searching && self.section == Section::Shortcuts {
            out.push(caption("Enter to save a shortcut  ·  Esc to cancel"));
        }
        if searching || self.section.scoped() {
            out.extend(self.scope_banner());
        }
        for item in out.drain(..) {
            page.line(item);
        }
        if searching {
            page.entries(self.results(), false);
        } else if self.section == Section::Style {
            page.style(self);
        } else if self.section == Section::Effects {
            self.effects(&mut page);
        } else {
            let cards = matches!(self.section, Section::General | Section::Updates | Section::Profiles);
            page.entries(self.entries(self.section).into_iter().map(|e| e.node), cards);
        }
        if let Some(notice) = self.notice.as_ref().filter(|_| self.message.is_none()) {
            out.push(Node::row([
                Node::icon_sized(glyph::INFO, TextSize::Body, Tone::Accent),
                Node::column(wrap(notice, 70).iter().map(|l| Node::text(l).max_width(LINE - 30.0).into())),
            ]));
        }
        if let Some(message) = &self.message {
            out.push(Node::row([
                Node::icon_sized(glyph::WARNING, TextSize::Body, Tone::Warning),
                Node::text(capital(message)).tone(Tone::Warning).max_width(LINE - 30.0).into(),
            ]));
        }
        for item in out {
            page.line(item);
        }
        page.finish()
    }

    fn started(&mut self, waker: Waker) {
        self.waker = Some(waker);
        self.reload(true);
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
                VK_F => self.focus = Some(Focus::Field("search")),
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
        if self.effect_filter.is_some() && self.query.is_empty() {
            self.open_section(Section::Effects);
            self.focus = Some(Focus::Content);
            return Some(Flow::Stay);
        }
        if let Some(HitTarget::Input { on_change, .. }) = focused {
            if let Some(id) = on_change.strip_prefix("size-edit:") {
                self.size_drafts.remove(id);
                self.message = None;
                return Some(Flow::Stay);
            }
            if let Some(command) = on_change.strip_prefix("key-edit:") {
                self.drafts.remove(command);
                self.message = None;
                return Some(Flow::Stay);
            }
            return None;
        }
        if !self.query.is_empty() {
            self.query.clear();
            self.focus = Some(Focus::Field("search"));
        } else if self.section == Section::Flavours && self.review.is_some() {
            self.review = None;
            self.focus = Some(Focus::Field("import-path"));
        } else if self.section == Section::Layout && self.selected.is_some() {
            self.selected = None;
        } else {
            return None;
        }
        self.message = None;
        Some(Flow::Stay)
    }

    fn item(&mut self, key: &str) -> Flow {
        self.message = None;
        match (parse_place(key), self.selected) {
            (Some(place), Some(selected)) if place == selected => self.selected = None,
            (Some(place), _) => self.selected = Some(place),
            // The end of a zone moves the selected entry there.
            (None, Some(selected)) => self.drop_on(selected, key),
            (None, None) => {}
        }
        Flow::Stay
    }

    fn dropped(&mut self, key: &str, onto: &str) -> Flow {
        if let Some(from) = parse_place(key) {
            self.drop_on(from, onto);
        }
        Flow::Stay
    }

    fn take_focus(&mut self) -> Option<Focus> {
        self.focus.take()
    }

    fn act(&mut self, invocation: Invocation) -> Flow {
        let arg = invocation.arg.unwrap_or_default();
        let name = invocation.name.as_str();
        match name {
            "section" => {
                let section = arg.parse().ok().and_then(|i: usize| Section::ALL.get(i).copied());
                self.open_section(section.unwrap_or(Section::General));
            }
            "search" => {
                self.query = arg;
                self.message = None;
                self.notice = None;
                self.focus = Some(Focus::Field("search"));
            }
            "search-results" => self.focus = Some(Focus::Content),
            "effect-pick" => {
                self.open_section(Section::Effects);
                self.effect_filter = Some(String::new());
                self.focus = Some(Focus::Field("effect-filter"));
            }
            "effect-filter" => {
                self.effect_filter = Some(arg);
                self.focus = Some(Focus::Field("effect-filter"));
            }
            "effect-target" | "effect-first" | "effect-cancel" => {
                if name != "effect-cancel" {
                    let found = if name == "effect-first" {
                        self.effect_targets(&arg).next()
                    } else {
                        self.effect_targets("").find(|(_, label)| *label == arg)
                    };
                    let Some((target, _)) = found else { return Flow::Stay };
                    self.select_effect(target);
                }
                self.open_section(Section::Effects);
                self.focus = Some(Focus::Content);
            }
            "set" => match decode(&arg) {
                Some(edit) => {
                    self.change(&edit);
                    if let (Edit::Move { to, .. }, None) = (&edit, &self.message) {
                        self.selected = Some(*to);
                    }
                }
                None => self.message = Some(format!("Unknown setting: {arg}")),
            },
            "undo" => self.restore(false),
            "redo" => self.restore(true),
            "scope" => {
                let scope = if arg.is_empty() { Scope::Everyday } else { Scope::Profile(arg) };
                if scope != self.scope {
                    self.scope = scope;
                    self.drafts.clear();
                    self.size_drafts.clear();
                    let text = std::mem::take(&mut self.text);
                    self.take(text);
                }
                self.open_section(if self.section.scoped() { self.section } else { Section::Elements });
            }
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
            "new-command" => self.new_command = arg,
            "new-shortcut" => self.new_shortcut = arg,
            "key-add" => {
                let edit = Edit::Shortcut { command: self.new_command.clone(), shortcut: self.new_shortcut.clone() };
                self.change(&edit);
                if self.message.is_none() {
                    self.new_command.clear();
                    self.new_shortcut.clear();
                }
            }
            "profile-name" => self.new_profile.name = arg,
            "profile-screens" => self.new_profile.screens = arg,
            "profile-time" => self.new_profile.time = arg,
            "profile-apps" => self.new_profile.apps = arg,
            "export-name" => self.export_name = arg,
            "import-path" => self.import_path = arg,
            "export" => self.export(),
            "import-open" => self.open_import(),
            "review-next" => {
                if let Some(review) = &mut self.review {
                    review.page = (review.page + 1) % review.runs.len().div_ceil(RUNS_PAGE).max(1);
                }
            }
            "import-yes" => {
                if let Some(review) = &self.review {
                    let name = review.flavour.name.clone();
                    self.change(&Edit::Import { name: name.clone(), text: flavour::config_text(&review.flavour) });
                    if self.message.is_none() {
                        self.review = None;
                        self.import_path.clear();
                        self.notice = Some(format!("{} is imported and in use.", title(&name)));
                    }
                }
            }
            "import-no" => {
                self.review = None;
                self.message = None;
                self.focus = Some(Focus::Field("import-path"));
            }
            "show-saved" => {
                if let Some(path) = &self.saved {
                    self.message = shell::reveal(&path.to_string_lossy()).err().map(|e| format!("Cannot show it: {e}"));
                }
            }
            "template-terminal" => self.template(true),
            "template-vscode" => self.template(false),
            "profile-add" => {
                let p = self.new_profile.clone();
                self.change(&Edit::AddProfile { name: p.name, screens: p.screens, time: p.time, apps: p.apps });
                if self.message.is_none() {
                    self.new_profile = NewProfile::default();
                }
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
            "crash-folder" => {
                let opened = crash::folder()
                    .map_err(|e| e.to_string())
                    .and_then(|f| shell::open(&f.to_string_lossy()).map_err(|e| e.to_string()));
                self.message = opened.err().map(|e| format!("Cannot open the folder: {e}"));
            }
            _ => {
                if let Some(choice) = name.strip_prefix("size-edit:").and_then(choice_by_id) {
                    self.size_drafts.insert(choice_id(choice), arg);
                    self.message = None;
                } else if let Some(choice) = name.strip_prefix("size-save:").and_then(choice_by_id) {
                    if let Some(value) = self.size_drafts.get(choice_id(choice)) {
                        self.change(&Edit::Choice(choice, value.trim().into()));
                    }
                } else if let Some(command) = name.strip_prefix("key-edit:") {
                    self.drafts.insert(command.to_string(), arg);
                } else if let Some(command) = name.strip_prefix("key-save:") {
                    self.change(&Edit::Shortcut { command: command.to_string(), shortcut: arg });
                }
            }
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
mod tests {
    use mochi_glaze::Theme;
    use mochi_ui::{Font, Laid, Measure};

    use super::*;
    use crate::kit::{PAD, lay_out};

    /// Every character is half the font size wide, as in mochi-ui's layout tests; lines are 1.3 times the size.
    struct FixedMeasure;

    impl Measure for FixedMeasure {
        fn text(&self, text: &str, font: &Font) -> (f32, f32) {
            (text.chars().count() as f32 * font.size * 0.5, font.size * 1.3)
        }
    }

    /// A Tune on its own mochi.toml in a fresh temporary folder.
    fn on_file(name: &str, text: &str) -> Settings {
        let dir = std::env::temp_dir().join(format!("mochi-tune-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("mochi.toml");
        std::fs::write(&path, text).unwrap();
        let mut s = Settings::new(
            path,
            LocaleNames::english(),
            Box::new(|_| Palette::new(mochi_glaze::Scheme::Dark, mochi_glaze::Rgba::rgb(76, 194, 255))),
        );
        s.take(text.to_string());
        s
    }

    #[test]
    fn wallpaper_preview_matches_the_window() {
        let mut settings = on_file("wallpaper", "[glaze]\ncolour = \"wallpaper\"");
        settings.wallpaper = Some(Rgba::rgb(234, 65, 24));
        settings.refresh_colours();
        assert_eq!(settings.window, settings.palette_for(&settings.config.glaze));
        assert!(settings.window.surface.r.abs_diff(settings.window.surface.b) < 25);
        assert!(settings.window.accent.r > settings.window.accent.b);
        let _ = std::fs::remove_dir_all(settings.path.parent().unwrap());
    }

    fn file(s: &Settings) -> String {
        std::fs::read_to_string(&s.path).unwrap()
    }

    #[test]
    fn the_first_change_writes_a_commented_file() {
        let mut s = on_file("first", "");
        std::fs::remove_file(&s.path).unwrap();
        s.reload(true);
        s.change(&Edit::Motion(false));
        s.change(&Edit::Shortcut { command: "tune.open".into(), shortcut: "Win+Alt+T".into() });
        assert_eq!(s.message, None);
        let text = file(&s);
        assert!(text.contains("animations off\nmotion = false\n"), "{text}");
        let config = Config::parse(&text).unwrap();
        assert!(!config.glaze.motion);
        assert_eq!(config.keys.len(), Config::default().keys.len() + 1, "the default shortcuts stay");
        s.change(&Edit::Reset(Setting::Shortcuts));
        assert_eq!(Config::parse(&file(&s)).unwrap().keys, Config::default().keys);
        assert!(file(&s).contains("# [bit.pings]"));
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn edits_survive_a_button() {
        let mut all = vec![
            Edit::Blob(true),
            Edit::Blob(false),
            Edit::KeepRest(true),
            Edit::Tab("clipboard".into(), false),
            Edit::Puff(true),
            Edit::Flip(false),
            Edit::Box(false),
            Edit::Spread(false),
            Edit::Snap(true),
            Edit::BarBit("clock".into(), false),
            Edit::Motion(false),
            Edit::DailyCheck(true),
            Edit::Shortcut { command: "tune.open".into(), shortcut: "Win+Alt+T".into() },
            Edit::RemoveShortcut("bar.focus".into()),
            Edit::Move { from: (2, 1), to: (0, 0) },
            Edit::Unplace(1, 0),
            Edit::Place("bit:with:colons".into(), 2),
            Edit::AddProfile {
                name: "work".into(),
                screens: "2".into(),
                time: "09:00-17:00".into(),
                apps: "a, b".into(),
            },
            Edit::RemoveProfile("work".into()),
        ];
        let features = [Setting::Puff, Setting::Pop, Setting::Flip, Setting::Box, Setting::Spread, Setting::Snap];
        for setting in features.into_iter().chain([Setting::Zones, Setting::KeepRest, Setting::Tabs, Setting::Motion]) {
            all.push(Edit::Reset(setting));
        }
        all.extend([Setting::DailyCheck, Setting::Shortcuts, Setting::Shortcut("blob.open".into())].map(Edit::Reset));
        for choice in Choice::all() {
            all.push(Edit::Reset(Setting::Choice(choice)));
            all.extend(choice.options().iter().map(|v| Edit::Choice(choice, v.to_string())));
        }
        for edit in all {
            assert_eq!(decode(&encode(&edit)), Some(edit.clone()), "{}", encode(&edit));
        }
        assert_eq!(decode("blob:maybe"), None);
        assert_eq!(decode("choice:size:big"), None);
        assert_eq!(decode("move:1:2:3"), None);
        assert_eq!(decode("reset:everything"), None);
        assert_eq!(decode("nothing"), None);
    }

    #[test]
    fn wraps_at_spaces() {
        assert_eq!(wrap("one two three four", 9), ["one two", "three", "four"]);
        assert_eq!(wrap("  ", 10), Vec::<String>::new());
    }

    #[test]
    fn sections_cycle() {
        assert_eq!(Section::Crashes.step(1), Section::General);
        assert_eq!(Section::General.step(-1), Section::Crashes);
    }

    #[test]
    fn undo_and_redo_follow_the_file() {
        let mut s = on_file("undo", "# mine\n[glaze]\ncolour = \"dark\" # night\n");
        s.change(&Edit::Choice(Choice::Colour, "light".into()));
        s.change(&Edit::Motion(false));
        let both = file(&s);
        assert!(both.contains("colour = \"light\" # night") && both.contains("motion = false"), "{both}");
        s.restore(false);
        assert!(!file(&s).contains("motion"));
        s.restore(false);
        assert_eq!(file(&s), "# mine\n[glaze]\ncolour = \"dark\" # night\n", "back to the very same text");
        s.restore(true);
        s.restore(true);
        assert_eq!(file(&s), both);
        assert!(s.redo.is_empty() && s.undo.len() == 2);

        // A change made elsewhere ends the history rather than undo over it.
        std::fs::write(&s.path, "[glaze]\nradius = 4\n").unwrap();
        s.restore(false);
        assert_eq!(file(&s), "[glaze]\nradius = 4\n");
        assert!(s.undo.is_empty() && s.message.as_deref().is_some_and(|m| m.contains("outside Tune")));

        // A refused change is not a step.
        s.change(&Edit::Choice(Choice::BlobEdge, "left".into()));
        assert!(s.message.is_some() && s.undo.is_empty());
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn search_finds_settings_in_every_section() {
        let mut s = on_file("search", "");
        s.query = "colour".into();
        let texts: Vec<String> = Node::column(s.results()).texts().into_iter().map(str::to_string).collect();
        assert!(texts.iter().any(|t| t == "Style") && texts.iter().any(|t| t == "Wallpaper"), "{texts:?}");
        s.query = "WALLPAPER colour".into();
        assert_eq!(s.results().len(), 1, "every word must match");
        s.query = "launcher".into();
        assert!(Node::column(s.results()).texts().contains(&"Pop: the launcher"));
        s.query = "crash".into();
        let actions = Node::column(s.results()).actions();
        assert!(actions.contains(&command("section", Section::Crashes.index().to_string())), "tall ones link");
        s.query = "kumquat".into();
        assert!(Node::column(s.results()).texts()[0].starts_with("No setting matches"));
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn dragging_and_selecting_move_bits() {
        let mut s = on_file("layout", "");
        s.dropped("2:3", "0:0");
        assert_eq!(edits::zones(&s.config)[0], ["clock", "launcher", "tasks"]);
        assert_eq!(s.selected, Some((0, 0)), "the moved Bit stays chosen");
        s.item("0:0");
        assert_eq!(s.selected, None, "choosing it again lets go");
        s.item("2:0");
        s.item("end:0");
        assert_eq!(edits::zones(&s.config)[0], ["clock", "launcher", "tasks", "tray"]);
        assert_eq!(s.selected, Some((0, 3)));
        let reset = s.reset(Setting::Zones).expect("the zones are written");
        s.change(&Edit::Reset(reset));
        assert_eq!(edits::zones(&s.config), edits::zones(&Config::default()));
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn previews_show_each_bit_without_controls() {
        let s = on_file("looks", "");
        let theme = Theme::default();
        for id in edits::BAR_BITS {
            let look = s.look(id);
            let laid = mochi_ui::layout(&look, 400.0, &theme, &FixedMeasure);
            assert!(laid.width > 0.0, "{id} shows something");
            assert!(laid.hits.is_empty(), "{id} has nothing to press in the preview");
        }
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn a_profile_is_edited_apart() {
        let mut s = on_file("profiles", "");
        s.act(Invocation::with_arg("profile-name", "evening"));
        s.act(Invocation::with_arg("profile-time", "20:00-07:00"));
        s.act(Invocation::new("profile-add"));
        assert_eq!(s.message, None);
        assert_eq!(s.base.profiles().len(), 1);
        s.act(Invocation::with_arg("scope", "evening"));
        assert_eq!(s.section, Section::Elements);
        s.change(&Edit::Choice(Choice::Colour, "dark".into()));
        assert!(file(&s).contains("[profile.evening.glaze]"), "{}", file(&s));
        assert_eq!(Choice::Colour.current(&s.base), "wallpaper");
        assert_eq!(Choice::Colour.current(&s.config), "dark");
        s.change(&Edit::RemoveProfile("evening".into()));
        assert_eq!(s.scope, Scope::Everyday, "a removed profile is no longer edited");
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    /// Settings with something in every list, for the longest look of each section.
    fn busy() -> Settings {
        let text = concat!(
            "flavour = \"night-owl\"\n[glaze]\ncolour = \"dark\"\nsurface = \"solid\"\nmotion = false\n",
            "[puff]\nposition = \"top\"\n[blob]\nstyle = \"notch\"\nbits = [\"media\", \"timers\"]\n",
            "[bar.main]\nleft = [\"launcher\", \"window\"]\nright = [\"status\", \"system\", \"clock\", \"power\"]\n",
            "[keys]\n\"bar.focus\" = \"Win+Alt+Y\"\n\"blob.open\" = \"Win+Alt+O\"\n\"pop.open\" = \"Alt+Space\"\n",
            "\"bit.clock.open\" = \"Win+Alt+C\"\n",
            "[profile.laptop]\nscreens = 1\napps = [\"code\", \"teams\"]\ntime = \"09:00-17:00\"\n",
            "[profile.night]\ntime = \"22:00-07:00\"\n",
            "[flavours.night-owl]\ndescription = \"Dark, small and quiet, for late work\"\n[flavours.night-owl.glaze]\ncolour = \"dark\"\nradius = 2\nsurface = \"solid\"\n",
        );
        let mut s = on_file("busy", text);
        s.sign_in = Some(true);
        s.selected = Some((2, 1));
        s.broken = Some("mochi.toml line 4: thickness must be from 24 to 96, not 400".into());
        s.message = Some("The Blob needs at least one tab.".into());
        s.undo.push(Step { label: "Colour: dark".into(), before: String::new(), after: String::new() });
        s.redo.push(Step { label: "Motion off".into(), before: String::new(), after: String::new() });
        let report = crash::Report {
            path: PathBuf::from("report.txt"),
            when: "2026-12-17 00:41".into(),
            summary: "panic: index out of bounds: the len is 3 but the index is 7 at bits/clock/view.rs:42".into(),
            text: String::new(),
        };
        s.reports = vec![report; MAX_REPORTS + 2];
        s.updating = Updating::Found(Manifest {
            version: "0.4.0".into(),
            url: "https://example.com/MochiShellSetup.exe".into(),
            size: 4_000_000,
            sha256: [0; 32],
            notes: "Tune, the settings window, and Fresh, signed updates. ".repeat(6),
        });
        s
    }

    #[test]
    fn focus_stays_on_its_field_when_a_shortcut_is_added_above() {
        let theme = Theme::default();
        let mut s = on_file("focus", "");
        s.section = Section::Shortcuts;
        let field = |laid: &Laid, i: usize| match &laid.hits[i].target {
            HitTarget::Input { on_change, .. } => on_change.clone(),
            other => format!("{other:?}"),
        };
        let (before, _) = lay_out(&s, 700.0, 520.0, &theme, &FixedMeasure);
        let at = (0..before.hits.len()).find(|&i| field(&before, i) == "new-shortcut");
        s.change(&Edit::Shortcut { command: "tune.open".into(), shortcut: "Win+Alt+T".into() });
        let (after, _) = lay_out(&s, 700.0, 520.0, &theme, &FixedMeasure);
        let moved = crate::kit::follow(&before, &after, at).unwrap();
        assert_eq!(field(&after, moved), "new-shortcut");
        assert!(moved > at.unwrap(), "the field moved down with the new row");
        s.restore(false);
        let (gone, _) = lay_out(&s, 700.0, 520.0, &theme, &FixedMeasure);
        assert_eq!(
            crate::kit::follow(&after, &gone, Some(moved)).map(|i| field(&gone, i)).as_deref(),
            Some("new-shortcut")
        );
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn a_flavour_is_reviewed_before_it_is_imported() {
        let mut s = on_file("import", "[glaze]\nmotion = false\n");
        let path = s.path.parent().unwrap().join("night.toml");
        let night = concat!(
            "name = \"night\"\ndescription = \"Dark\"\n[glaze]\ncolour = \"dark\"\n",
            "[bit.vpn]\ntype = \"custom\"\nsource = \"pwsh -File vpn.ps1\"\n",
        );
        std::fs::write(&path, night).unwrap();
        s.act(Invocation::with_arg("import-path", format!("\"{}\"", path.display())));
        s.act(Invocation::new("import-open"));
        let review = s.review.as_ref().expect("the flavour is shown first");
        assert!(review.runs.iter().any(|r| r.contains("pwsh -File vpn.ps1")), "{:?}", review.runs);
        assert!(!file(&s).contains("night"), "nothing is written before Import");
        let texts: Vec<String> = Node::column(s.entries(Section::Flavours).into_iter().map(|e| e.node))
            .texts()
            .into_iter()
            .map(str::to_string)
            .collect();
        assert!(texts.iter().any(|t| t.contains("pwsh -File vpn.ps1")), "the review lists it: {texts:?}");
        s.act(Invocation::new("import-yes"));
        assert_eq!((s.base.flavour_name(), s.message.as_deref()), ("night", None));
        assert_eq!(Choice::Colour.current(&s.config), "dark");
        assert!(!s.config.glaze.motion, "the user's own settings stay");
        s.restore(false);
        assert!(!file(&s).contains("night"), "Undo takes the whole import back");

        std::fs::write(&path, "name = \"kuro\"\n").unwrap();
        s.act(Invocation::new("import-open"));
        assert!(s.review.is_none() && s.message.is_some(), "a built-in name is refused");
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn exports_and_templates_never_write_over_a_file() {
        let mut s = on_file("export", "flavour = \"kuro\"\n[glaze]\nradius = 2\n");
        s.export_name = "mine".into();
        s.export();
        let first = s.saved.clone().expect("saved");
        s.export_name = "mine".into();
        s.export();
        let second = s.saved.clone().unwrap();
        assert!(first.ends_with("flavours/mine.toml") && second.ends_with("flavours/mine-2.toml"), "{second:?}");
        let exported = flavour::read_file(&std::fs::read_to_string(&first).unwrap()).unwrap();
        assert_eq!(exported.name, "mine");
        assert!(flavour::file_text(&exported).contains("radius = 2"), "the user's own look goes along");
        s.export_name = "kuro".into();
        s.export();
        assert!(s.message.as_deref().is_some_and(|m| m.contains("built-in")));

        s.template(false);
        let first = s.saved.clone().unwrap();
        let vscode = std::fs::read_to_string(&first).unwrap();
        assert!(vscode.contains("workbench.colorCustomizations"));
        std::fs::write(&first, "edited").unwrap();
        s.template(false);
        assert_ne!(s.saved.as_ref(), Some(&first));
        assert_eq!(std::fs::read_to_string(first).unwrap(), "edited");
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn focus_stays_on_a_move_button_after_the_move() {
        let theme = Theme::default();
        let mut s = on_file("move-focus", "");
        s.section = Section::Layout;
        s.selected = Some((2, 0));
        let label = |laid: &Laid, i: usize| laid.hits[i].label.clone();
        let (before, _) = lay_out(&s, 700.0, 520.0, &theme, &FixedMeasure);
        let at = (0..before.hits.len()).find(|&i| label(&before, i) == "Move tray right");
        let HitTarget::Action(Action::Command(invocation)) = before.hits[at.unwrap()].target.clone() else {
            panic!("a button")
        };
        // The move also brings an Undo button into the sidebar, above every control of the section.
        s.act(invocation);
        assert_eq!(edits::zones(&s.config)[2], ["system", "tray", "status", "clock"]);
        let (after, _) = lay_out(&s, 700.0, 520.0, &theme, &FixedMeasure);
        let moved = crate::kit::follow(&before, &after, at).unwrap();
        assert_eq!(label(&after, moved), "Move tray right");
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn long_sections_scroll_without_moving_navigation() {
        let mut s = on_file("scroll", "");
        s.section = Section::Shortcuts;
        let width = crate::TUNE.min_width - 2.0 * PAD;
        let height = crate::TUNE.min_height - 2.0 * PAD;
        for i in 0..16 {
            s.config.keys.insert(format!("bit.clock.action{i}"), toml::Spanned::new(0..0, format!("Ctrl+F{}", i + 1)));
        }
        let (mut laid, mut scroll) = lay_out(&s, width, height, &Theme::default(), &FixedMeasure);
        let search = laid.hits[0].rect;
        let add = laid.hits.iter().position(|hit| hit.label == "Add").unwrap();
        let before = laid.hits[add].rect;
        assert!(before.bottom() > height);
        scroll.reveal(&mut laid, Some(add));
        let visible = laid.hits[add].rect;
        assert!(visible.y >= 0.0 && visible.bottom() <= height);
        assert_eq!(laid.hit_at(visible.x + 1.0, visible.y + 1.0).unwrap().0, add);
        assert_eq!(laid.hits[0].rect, search);
        scroll.to(&mut laid, 0.0);
        assert_eq!(laid.hits[add].rect, before);
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn bar_radius_overrides_only_the_bar_until_reset() {
        let mut s = on_file("bar-radius", "[glaze]\nradius = 14\n");
        s.change(&Edit::Choice(Choice::Radius, "0".into()));
        assert_eq!(Choice::Radius.current(&s.config), "0");
        s.act(Invocation::with_arg("size-edit:radius", "9.5"));
        s.act(Invocation::with_arg("size-save:radius", "9.5"));
        assert_eq!(Choice::Radius.current(&s.config), "9.5");
        assert_eq!(*s.config.glaze.radius.get_ref(), 14.0);
        s.change(&Edit::Reset(Setting::Choice(Choice::Radius)));
        assert!(s.config.bar["main"].radius.is_none());
        assert_eq!(*s.config.glaze.radius.get_ref(), 14.0);
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn bar_margin_accepts_custom_values_and_resets_to_the_flavour() {
        let mut s = on_file("margin", "flavour = \"sakura\"\n[bar.desk]\nedge = \"bottom\"\n");
        for value in ["0", "7.5", "48"] {
            s.act(Invocation::with_arg("size-edit:margin", value));
            s.act(Invocation::with_arg("size-save:margin", value));
            assert_eq!(Choice::Margin.current(&s.config), value);
            assert!(file(&s).contains(&format!("margin = {value}")));
        }
        let saved = file(&s);
        for value in ["-1", "49"] {
            s.act(Invocation::with_arg("size-edit:margin", value));
            s.act(Invocation::with_arg("size-save:margin", value));
            assert!(s.message.is_some());
            assert_eq!(file(&s), saved);
        }
        s.change(&Edit::Reset(Setting::Choice(Choice::Margin)));
        assert_eq!(Choice::Margin.current(&s.config), "6");
        assert!(!file(&s).contains("margin"));
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn custom_bar_sizes_commit_independently_and_reject_invalid_values() {
        let mut s = on_file("custom-sizes", "[bar.main]\nthickness = 36 # keep\n");
        s.act(Invocation::with_arg("size-edit:max-width", " 1580 "));
        s.act(Invocation::with_arg("size-edit:thickness", "41.5"));
        assert_eq!(file(&s), "[bar.main]\nthickness = 36 # keep\n");
        s.act(Invocation::with_arg("size-save:max-width", ""));
        s.act(Invocation::with_arg("size-save:thickness", "41.5"));
        let saved = file(&s);
        assert!(saved.contains("max_width = 1580") && saved.contains("thickness = 41.5 # keep"), "{saved}");
        for (id, value) in [("max-width", "100"), ("thickness", "99"), ("thickness", "NaN"), ("max-width", "abc")] {
            s.act(Invocation::with_arg(format!("size-edit:{id}"), value));
            s.act(Invocation::with_arg(format!("size-save:{id}"), value));
            assert!(s.message.is_some());
            assert_eq!(file(&s), saved);
        }
        s.restore(false);
        assert_eq!(Choice::Thickness.current(&s.config), "36");
        assert_eq!(Choice::MaxWidth.current(&s.config), "1580");
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn keyboard_can_reach_a_bit_beyond_the_first_screen() {
        let mut s = on_file("effect-scroll", "");
        let bar = s.config.bar.get_mut("main").unwrap();
        bar.right.extend((0..40).map(|id| toml::Spanned::new(0..0, format!("vpn{id:02}"))));
        s.act(Invocation::new("effect-pick"));
        let width = crate::TUNE.min_width - 2.0 * PAD;
        let height = crate::TUNE.min_height - 2.0 * PAD;
        let (mut laid, mut scroll) = lay_out(&s, width, height, &Theme::default(), &FixedMeasure);
        let last = laid.hits.iter().position(|hit| hit.label == "Bit: vpn39").unwrap();
        assert!(laid.hits[last].rect.bottom() > height);
        scroll.reveal(&mut laid, Some(last));
        assert!(laid.hits[last].rect.bottom() <= height);
        let HitTarget::Action(Action::Command(action)) = &laid.hits[last].target else { panic!("target button") };
        s.act(action.clone());
        assert_eq!(s.effect, EffectTarget::Bit("vpn39".into()));
        s.act(Invocation::new("effect-pick"));
        s.key(VK_ESCAPE, Modifiers::default(), None);
        assert!(s.effect_filter.is_none());
        assert_eq!(s.effect, EffectTarget::Bit("vpn39".into()));
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn effects_target_a_named_rail_and_shared_bits_independently() {
        let mut s = on_file(
            "effect-rails",
            "[bar.main]\nrail = 'solid'\n[bar.'work . a']\ncentre = []\nright = ['clock', 'vpn']\n\
             [bit.vpn]\ntype = 'custom'\nsource = 'echo online'\n\
             [glaze]\nblur = 11\n[glaze.bar.'work . a']\nblur = 28\n[glaze.bar.\"work.a\"]\nblur = 13\n",
        );
        s.act(Invocation::new("effect-pick"));
        let width = crate::TUNE.min_width - 2.0 * PAD;
        let height = crate::TUNE.min_height - 2.0 * PAD;
        let (laid, _) = lay_out(&s, width, height, &Theme::default(), &FixedMeasure);
        for label in ["Bar rail: main", "Bar rail: work . a", "Bit: clock", "Bit: vpn", "Blob", "Pop", "Puff"] {
            let hits: Vec<_> = laid.hits.iter().filter(|h| h.label == label).collect();
            assert_eq!(hits.len(), 1, "{label}");
            assert!(hits[0].rect.right() <= width);
        }
        s.act(Invocation::with_arg("effect-target", "Bar rail: work . a"));
        s.act(Invocation::with_arg("set", "choice:rail:glass"));
        s.act(Invocation::with_arg("set", "choice:blur:36"));
        assert_eq!(s.message, None);
        assert_eq!(Choice::Rail.current_for(&s.config, &s.effect), "glass");
        assert_eq!(Choice::Rail.current_for(&s.config, &EffectTarget::Bar("main".into())), "solid");
        assert_eq!(Choice::Blur.current_for(&s.config, &s.effect), "36");
        s.act(Invocation::with_arg("set", "reset:choice:blur"));
        assert_eq!(Choice::Blur.current_for(&s.config, &s.effect), "11");
        assert_eq!(*s.config.glaze.bar["work.a"].blur.as_ref().unwrap().get_ref(), 13.0);
        s.act(Invocation::with_arg("size-edit:blur", "41"));
        s.act(Invocation::new("effect-pick"));
        s.act(Invocation::with_arg("effect-filter", "VPN"));
        s.act(Invocation::with_arg("effect-first", "VPN"));
        assert_eq!(s.effect, EffectTarget::Bit("vpn".into()));
        s.act(Invocation::with_arg("size-save:blur", ""));
        assert_eq!(Choice::Blur.current_for(&s.config, &s.effect), "11");
        s.act(Invocation::with_arg("size-edit:border-colour", "#aaccee"));
        s.act(Invocation::with_arg("size-save:border-colour", ""));
        assert_eq!(Choice::BorderColour.current_for(&s.config, &s.effect), "#aaccee");
        s.act(Invocation::with_arg("search", "border color"));
        assert!(Node::column(s.results()).texts().iter().any(|label| label.contains("Bit: vpn")));
        s.act(Invocation::with_arg("set", "choice:border-colour:black"));
        assert_eq!(Choice::BorderColour.current_for(&s.config, &s.effect), "black");
        s.restore(false);
        assert_eq!(Choice::BorderColour.current_for(&s.config, &s.effect), "#aaccee");
        s.restore(true);
        assert_eq!(Choice::BorderColour.current_for(&s.config, &s.effect), "black");
        s.external(String::new());
        assert_eq!(s.effect, EffectTarget::Global);
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn profile_effects_reset_individual_fields_without_leaking_drafts() {
        let mut s = on_file(
            "effect-profile",
            "[glaze]\nblur = 12\n[glaze.pop]\nblur = 14\n[profile.night]\ntime = '22:00-07:00'\n\
             [profile.night.glaze]\nblur = 16\n",
        );
        s.act(Invocation::with_arg("effect-target", "Pop"));
        s.act(Invocation::with_arg("size-edit:blur", "33"));
        s.act(Invocation::with_arg("scope", "night"));
        s.act(Invocation::with_arg("size-save:blur", ""));
        assert_eq!(Choice::Blur.current_for(&s.config, &s.effect), "14");
        for (target, inherited) in [("Pop", "14"), ("Blob", "16"), ("Puff", "16")] {
            s.act(Invocation::with_arg("effect-target", target));
            assert_eq!(Choice::Blur.current_for(&s.config, &s.effect), inherited);
            assert!(s.reset(Setting::Choice(Choice::Blur)).is_none());
            s.act(Invocation::with_arg("set", "choice:blur:18"));
            s.act(Invocation::with_arg("size-edit:border-width", "1.5"));
            s.act(Invocation::with_arg("size-save:border-width", ""));
            assert_eq!(s.message, None);
            assert_eq!(Choice::Blur.current_for(&s.config, &s.effect), "18");
            assert!(s.reset(Setting::Choice(Choice::Blur)).is_some());
            s.act(Invocation::with_arg("set", "reset:choice:blur"));
            assert_eq!(Choice::Blur.current_for(&s.config, &s.effect), inherited);
            assert_eq!(Choice::BorderWidth.current_for(&s.config, &s.effect), "1.5");
            assert_ne!(Choice::BorderWidth.current_for(&s.base, &s.effect), "1.5");
        }
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn effects_keep_bar_and_pill_settings_separate_in_profiles() {
        let mut s = on_file(
            "effects",
            "[glaze]\nradius = 7\n[bar.work]\nradius = 12\nrail = \"solid\"\n[profile.night]\ntime = \"22:00-07:00\"\n",
        );
        s.open_section(Section::Effects);
        s.act(Invocation::with_arg("scope", "night"));
        assert_eq!(s.section, Section::Effects);
        for (choice, value) in [
            (Choice::Blur, "31.5"),
            (Choice::TintOpacity, "82"),
            (Choice::BorderWidth, "1.5"),
            (Choice::BorderOpacity, "25"),
            (Choice::BorderColour, "#aaccee"),
            (Choice::PillRadius, "9"),
            (Choice::Gap, "3"),
            (Choice::FontSize, "14.5"),
        ] {
            let id = choice_id(choice);
            s.act(Invocation::with_arg(format!("size-edit:{id}"), value));
            s.act(Invocation::with_arg(format!("size-save:{id}"), value));
            assert_eq!(s.message, None);
            assert_eq!(choice.current(&s.config), value);
        }
        s.act(Invocation::with_arg("effect-target", "Bar rail: work"));
        s.change(&Edit::Choice(Choice::Rail, "glass".into()));
        assert_eq!(Choice::Rail.current_for(&s.config, &s.effect), "glass");
        assert_eq!(Choice::Rail.current_for(&s.base, &s.effect), "solid");
        assert_eq!(Choice::Radius.current(&s.config), "12");
        assert_eq!(Choice::PillRadius.current(&s.base), "7");
        s.change(&Edit::Reset(Setting::Choice(Choice::PillRadius)));
        assert_eq!(Choice::PillRadius.current(&s.config), "7");
        s.restore(false);
        assert_eq!(Choice::PillRadius.current(&s.config), "9");
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn invalid_effects_preserve_the_saved_settings() {
        let mut s = on_file("bad-effects", "[glaze]\nborder_colour = \"accent\"\n");
        let saved = file(&s);
        for (id, value) in [
            ("blur", "61"),
            ("blur", "NaN"),
            ("tint-opacity", "-1"),
            ("border-width", "4.1"),
            ("border-opacity", "101"),
            ("border-colour", "#xyz123"),
            ("border-colour", "#abc"),
            ("pill-radius", "49"),
            ("gap", "33"),
            ("font-size", "8"),
        ] {
            s.act(Invocation::with_arg(format!("size-edit:{id}"), value));
            s.act(Invocation::with_arg(format!("size-save:{id}"), value));
            assert!(s.message.is_some(), "{id}: {value}");
            assert_eq!(file(&s), saved);
        }
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn a_draft_stays_in_search_until_saved_or_cancelled() {
        let mut s = on_file("drafts", "");
        s.act(Invocation::with_arg("search", "Alt+Space"));
        s.act(Invocation::with_arg("key-edit:pop.open", "Ctrl+"));
        s.change(&Edit::Motion(false));
        let (laid, _) = lay_out(&s, 640.0, 520.0, &Theme::default(), &FixedMeasure);
        let field = laid.hits.iter().find(|h| {
            matches!(&h.target, HitTarget::Input { on_change, value, .. } if on_change == "key-edit:pop.open" && value == "Ctrl+")
        }).unwrap();
        s.key(VK_ESCAPE, Modifiers::default(), Some(&field.target));
        assert!(s.drafts.is_empty());
        assert_eq!(s.config.keys["pop.open"].get_ref(), "Alt+Space");
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn changed_zones_do_not_apply_a_move_to_a_different_bit() {
        let mut s = on_file("external", "");
        s.item("2:1");
        let outside = "[bar.main]\nright = [\"system\", \"power\"]\n";
        std::fs::write(&s.path, outside).unwrap();
        s.dropped("2:1", "0:0");
        assert_eq!(file(&s), outside);
        assert_eq!(s.selected, None);
        assert_eq!(edits::zones(&s.config)[2], ["system", "power"]);
        assert!(s.message.as_deref().is_some_and(|m| m.contains("outside Tune")));
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn colour_preview_and_label_activate_the_same_choice() {
        let mut s = on_file("preview", "");
        s.section = Section::Style;
        let (laid, _) = lay_out(&s, crate::TUNE.min_width - 2.0 * PAD, 520.0, &Theme::default(), &FixedMeasure);
        for value in Choice::Colour.options() {
            let target = HitTarget::Action(set(&Edit::Choice(Choice::Colour, value.to_string())));
            let rect = laid.hits.iter().find(|h| h.target == target).unwrap().rect;
            let x = rect.x + rect.w / 2.0;
            for y in [rect.y + 10.0, rect.bottom() - 10.0] {
                assert_eq!(laid.hit_at(x, y).unwrap().1.target, target);
            }
        }
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn border_colour_can_be_edited_and_reset_from_effects_or_search() {
        let mut s = on_file("border-editor", "[glaze]\nborder_colour = \"#aaccee\"\n");
        s.open_section(Section::Effects);
        let width = crate::TUNE.min_width - 2.0 * PAD;
        let height = crate::TUNE.min_height - 2.0 * PAD;
        for query in ["", "border color"] {
            s.query = query.into();
            let (laid, _) = lay_out(&s, width, height, &Theme::default(), &FixedMeasure);
            for target in [
                HitTarget::Action(set(&Edit::Reset(Setting::Choice(Choice::BorderColour)))),
                HitTarget::Action(set(&Edit::Choice(Choice::BorderColour, "accent".into()))),
                HitTarget::Action(Action::command("size-save:border-colour")),
            ] {
                let rect = laid.hits.iter().find(|h| h.target == target).unwrap().rect;
                assert!(rect.w >= 16.0 && rect.right() <= width && rect.bottom() <= height);
                assert_eq!(laid.hit_at(rect.x + rect.w / 2.0, rect.y + rect.h / 2.0).unwrap().1.target, target);
            }
        }
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn every_section_fits_the_window() {
        let theme = Theme::default();
        let (width, height) = (crate::TUNE.min_width - 2.0 * PAD, crate::TUNE.min_height - 2.0 * PAD);
        let mut s = busy();
        let check = |s: &Settings, what: &str| {
            let (laid, _) = lay_out(s, width, height, &theme, &FixedMeasure);
            assert!(laid.width <= width, "{what} is {} wide", laid.width);
            assert!(laid.height <= height, "{what} is {} tall", laid.height);
            for hit in &laid.hits {
                assert!(hit.rect.x + hit.rect.w <= width + 0.5, "{what}: {} sticks out", hit.label);
            }
        };
        for scope in [Scope::Everyday, Scope::Profile("laptop".into())] {
            s.scope = scope;
            for section in Section::ALL {
                s.section = section;
                check(&s, &format!("{section:?} in {:?}", s.scope));
            }
        }
        // A flavour file with many commands, under review.
        let mut changes = toml::Table::new();
        let keys: toml::Table =
            (0..12).map(|i| (format!("bit.c{i}.refresh"), toml::Value::String(format!("Win+Alt+{i}")))).collect();
        changes.insert("keys".into(), toml::Value::Table(keys));
        let f = Flavour { name: "busy".into(), description: "Many shortcuts. ".repeat(3), changes };
        s.review = Some(Review { runs: flavour::runs(&f), flavour: f, page: 0, replaces: true });
        s.section = Section::Flavours;
        check(&s, "a review");
        s.review = None;
        s.notice = Some("Windows Terminal now has a colour scheme called Mochi Shell: choose it in a profile's Appearance (restart Terminal if it is open).".into());
        s.saved = Some(PathBuf::from("C:\\Users\\someone\\AppData\\Roaming\\MochiShell\\flavours\\my-look.toml"));
        check(&s, "Flavours with a notice");
        s.notice = None;
        // Searches that match a lot show only as many settings as fit.
        for query in ["e", "o", "s", "on", "effects", "border", "acrylic"] {
            s.query = query.into();
            check(&s, &format!("search for {query}"));
        }
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }
}
