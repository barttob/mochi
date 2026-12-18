//! Mochi Tune's settings window: sections of switches and choices that edit mochi.toml, shortcuts, updates and
//! crash reports.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use mochi_core::command::{Action, BUILT_IN, Invocation};
use mochi_core::config::Config;
use mochi_fresh::update::Manifest;
use mochi_fresh::{crash, install, update};
use mochi_glaze::TextSize;
use mochi_ui::{Node, Tone, glyph};
use mochi_windows::shell;
use mochi_windows::window::{Modifiers, Waker};

use crate::edits::{self, BAR_BITS, Choice, Edit, TABS};
use crate::kit::{App, Flow, VK_ESCAPE, VK_TAB};

/// The widest a line of text may be, DIPs; longer lines are cut.
const LINE: f32 = 500.0;
/// Crash reports listed; the rest stay in the folder.
const MAX_REPORTS: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Section {
    General,
    Elements,
    Style,
    Shortcuts,
    Updates,
    Crashes,
}

impl Section {
    pub const ALL: [Self; 6] =
        [Self::General, Self::Elements, Self::Style, Self::Shortcuts, Self::Updates, Self::Crashes];

    fn name(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Elements => "Elements",
            Self::Style => "Style",
            Self::Shortcuts => "Shortcuts",
            Self::Updates => "Updates",
            Self::Crashes => "Crash reports",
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

/// Results from the update thread.
enum Done {
    Checked(Result<Option<Manifest>, String>),
    Downloaded(Result<PathBuf, String>),
}

/// The edit a "set" button carries, as text in its command's argument.
fn encode(edit: &Edit) -> String {
    let on = |on: &bool| if *on { "on" } else { "off" };
    match edit {
        Edit::Blob(v) => format!("blob:{}", on(v)),
        Edit::Tab(id, v) => format!("tab:{id}:{}", on(v)),
        Edit::Puff(v) => format!("puff:{}", on(v)),
        Edit::Pop(v) => format!("pop:{}", on(v)),
        Edit::BarBit(id, v) => format!("bar:{id}:{}", on(v)),
        Edit::Choice(choice, value) => format!("choice:{}:{value}", choice_id(*choice)),
        Edit::Motion(v) => format!("motion:{}", on(v)),
        Edit::DailyCheck(v) => format!("daily:{}", on(v)),
        Edit::Shortcut { command, shortcut } => format!("key:{command}:{shortcut}"),
        Edit::RemoveShortcut(command) => format!("unkey:{command}"),
    }
}

/// The edit `encode` wrote, or None for text it does not write.
fn decode(text: &str) -> Option<Edit> {
    let on = |v: &str| match v {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    };
    let (kind, rest) = text.split_once(':')?;
    Some(match kind {
        "blob" => Edit::Blob(on(rest)?),
        "puff" => Edit::Puff(on(rest)?),
        "pop" => Edit::Pop(on(rest)?),
        "motion" => Edit::Motion(on(rest)?),
        "daily" => Edit::DailyCheck(on(rest)?),
        "unkey" => Edit::RemoveShortcut(rest.into()),
        "tab" | "bar" => {
            let (id, v) = rest.rsplit_once(':')?;
            if kind == "tab" { Edit::Tab(id.into(), on(v)?) } else { Edit::BarBit(id.into(), on(v)?) }
        }
        "choice" => {
            let (id, value) = rest.split_once(':')?;
            Edit::Choice(Choice::ALL.into_iter().find(|c| choice_id(*c) == id)?, value.into())
        }
        // A command has no colon in it; a shortcut has none either.
        "key" => {
            let (command, shortcut) = rest.split_once(':')?;
            Edit::Shortcut { command: command.into(), shortcut: shortcut.into() }
        }
        _ => return None,
    })
}

fn choice_id(choice: Choice) -> &'static str {
    match choice {
        Choice::Colour => "colour",
        Choice::Surface => "surface",
        Choice::BlobStyle => "blob-style",
        Choice::Edge => "edge",
        Choice::PuffPosition => "puff-position",
    }
}

fn choice_label(choice: Choice) -> &'static str {
    match choice {
        Choice::Colour => "Colour",
        Choice::Surface => "Surface",
        Choice::BlobStyle => "Blob style",
        Choice::Edge => "Bar edge",
        Choice::PuffPosition => "Puff position",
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

fn heading(text: &str) -> Node {
    Node::text(text).size(TextSize::Subtitle).bold().into()
}

fn label(text: &str) -> Node {
    Node::text(text).tone(Tone::Muted).max_width(LINE).into()
}

fn line(text: &str) -> Node {
    Node::text(text).max_width(LINE).into()
}

fn button(text: &str, action: Action, filled: bool) -> Node {
    Node::Button { content: Box::new(Node::text(text).into()), action, label: text.into(), filled }
}

/// A labelled pair of On and Off buttons, the current one filled.
fn switch(name: &str, on: bool, set: impl Fn(bool) -> Action) -> Node {
    let choice = |value: bool, text: &str| Node::Button {
        content: Box::new(Node::text(text).into()),
        action: set(value),
        label: format!("{name}: {}", text.to_lowercase()),
        filled: on == value,
    };
    Node::column([label(name), Node::row([choice(true, "On"), choice(false, "Off")])])
}

/// Buttons that each switch one thing; the ones that are on are filled.
fn toggles<'a>(name: &str, items: impl IntoIterator<Item = (&'a str, bool, Action)>) -> Node {
    let buttons = items.into_iter().map(|(id, on, action)| Node::Button {
        content: Box::new(Node::text(capital(id)).into()),
        action,
        label: format!("{}: {}", capital(id), if on { "on" } else { "off" }),
        filled: on,
    });
    Node::column([label(name), Node::row(buttons)])
}

pub(crate) struct Settings {
    path: PathBuf,
    config: Config,
    /// What is wrong with mochi.toml when it cannot be read or does not parse.
    broken: Option<String>,
    section: Section,
    /// The last change's problem, shown until the next change.
    message: Option<String>,
    /// Whether Mochi starts at sign-in; None when it is not installed.
    sign_in: Option<bool>,
    /// The shortcut text in each `[keys]` row, by command, as typed.
    drafts: BTreeMap<String, String>,
    new_command: String,
    new_shortcut: String,
    updating: Updating,
    reports: Vec<crash::Report>,
    waker: Option<Waker>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
}

impl Settings {
    /// Settings for mochi.toml at `path`, nothing read yet.
    pub fn new(path: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            path,
            config: Config::default(),
            broken: None,
            section: Section::General,
            message: None,
            sign_in: None,
            drafts: BTreeMap::new(),
            new_command: String::new(),
            new_shortcut: String::new(),
            updating: Updating::Idle,
            reports: Vec::new(),
            waker: None,
            tx,
            rx,
        }
    }

    /// mochi.toml's text; a missing file is an empty one.
    fn read(&self) -> Result<String, String> {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => Ok(text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            Err(e) => Err(format!("Cannot read mochi.toml: {e}")),
        }
    }

    /// Reads mochi.toml, the sign-in setting and the crash reports again.
    pub fn reload(&mut self) {
        let parsed = self.read().and_then(|text| Config::parse(&text).map_err(|e| e.to_string()));
        match parsed {
            Ok(config) => {
                self.config = config;
                self.broken = None;
            }
            Err(e) => {
                self.config = Config::default();
                self.broken = Some(e);
            }
        }
        self.reset_drafts();
        self.sign_in = install::installed_exe().map(|_| install::start_at_sign_in());
        self.reports = crash::reports();
    }

    fn reset_drafts(&mut self) {
        self.drafts = self.config.keys.iter().map(|(c, s)| (c.clone(), s.get_ref().clone())).collect();
    }

    /// Makes `edit` to mochi.toml when the result is valid, else shows why not.
    fn change(&mut self, edit: &Edit) {
        let result = self
            .read()
            .and_then(|text| edits::apply(&text, edit))
            .and_then(|text| write_atomically(&self.path, &text).map_err(|e| format!("Cannot save mochi.toml: {e}")));
        match result {
            Ok(()) => {
                self.message = None;
                self.reload();
            }
            Err(e) => self.message = Some(e),
        }
    }

    fn open_section(&mut self, section: Section) {
        self.section = section;
        self.message = None;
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

    fn general(&self) -> Vec<Node> {
        let mut out = vec![heading("General")];
        out.push(match self.sign_in {
            Some(on) => switch("Start Mochi when I sign in", on, |v| command("sign-in", if v { "on" } else { "off" })),
            None => Node::column([
                label("Start Mochi when I sign in"),
                line("Mochi is not installed, so it cannot start by itself."),
            ]),
        });
        out.push(switch("Look for updates once a day", edits::daily_check(&self.config), |v| {
            command("set", encode(&Edit::DailyCheck(v)))
        }));
        out.push(label(&format!("Version {}", mochi_fresh::VERSION)));
        out.push(button("Edit mochi.toml", Action::command("edit-file"), false));
        out
    }

    fn elements(&self) -> Vec<Node> {
        let c = &self.config;
        let set = |edit: Edit| command("set", encode(&edit));
        vec![
            heading("Elements"),
            switch("Blob", edits::blob_on(c), |v| set(Edit::Blob(v))),
            toggles(
                "Blob tabs",
                TABS.iter().map(|id| {
                    let on = edits::tab_on(c, id);
                    (*id, on, set(Edit::Tab(id.to_string(), !on)))
                }),
            ),
            switch("Puff: pop-ups for volume, brightness and more", edits::puff_on(c), |v| set(Edit::Puff(v))),
            switch("Pop: the launcher", c.pop.enabled, |v| set(Edit::Pop(v))),
            toggles(
                "Bar",
                BAR_BITS.iter().map(|id| {
                    let on = edits::bar_bit_on(c, id);
                    (*id, on, set(Edit::BarBit(id.to_string(), !on)))
                }),
            ),
        ]
    }

    fn style(&self) -> Vec<Node> {
        let mut out = vec![heading("Style")];
        for choice in Choice::ALL {
            let current = choice.current(&self.config);
            let buttons: Vec<Node> = choice
                .options()
                .iter()
                .map(|value| Node::Button {
                    content: Box::new(Node::text(capital(value)).into()),
                    action: command("set", encode(&Edit::Choice(choice, value.to_string()))),
                    label: format!("{}: {value}", choice_label(choice)),
                    filled: current == *value,
                })
                .collect();
            let buttons =
                if buttons.len() > 5 { Node::Grid { columns: 4, cells: buttons } } else { Node::row(buttons) };
            out.push(Node::column([label(choice_label(choice)), buttons]));
        }
        out.push(switch("Motion", self.config.glaze.motion, |v| command("set", encode(&Edit::Motion(v)))));
        out
    }

    fn shortcuts(&self) -> Vec<Node> {
        let mut out = vec![heading("Shortcuts")];
        for (name, draft) in &self.drafts {
            let description = BUILT_IN.iter().find(|(n, _)| n == name).map_or(name.as_str(), |(_, d)| d);
            out.push(Node::row([
                Node::column([
                    Node::text(description).max_width(250.0).into(),
                    Node::text(name).size(TextSize::Caption).tone(Tone::Muted).max_width(250.0).into(),
                ]),
                Node::input(draft, "Shortcut", format!("key-edit:{name}"), 150.0).on_submit(format!("key-save:{name}")),
                Node::icon_button(glyph::CLOSE, format!("Remove the shortcut for {name}"), command("unkey", name)),
            ]));
        }
        if self.drafts.is_empty() {
            out.push(line("No shortcuts."));
        }
        out.push(label("Add one: a command (mochi commands lists them) and keys such as Win+Alt+T"));
        out.push(Node::row([
            Node::input(&self.new_command, "Command, e.g. tune.open", "new-command", 220.0).on_submit("key-add"),
            Node::input(&self.new_shortcut, "Shortcut", "new-shortcut", 150.0).on_submit("key-add"),
            button("Add", Action::command("key-add"), false),
        ]));
        out
    }

    fn updates(&self) -> Vec<Node> {
        let mut out = vec![
            heading("Updates"),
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
        out
    }

    fn crashes(&self) -> Vec<Node> {
        let mut out = vec![heading("Crash reports")];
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
                    Node::text(&report.summary).max_width(370.0).into(),
                ]),
            ]));
        }
        if self.reports.len() > MAX_REPORTS {
            out.push(label(&format!("{} more in the folder", self.reports.len() - MAX_REPORTS)));
        }
        out.push(label("A report stays on this PC unless you send it as a GitHub issue."));
        out.push(button("Open folder", Action::command("crash-folder"), false));
        out
    }
}

impl App for Settings {
    fn sidebar(&self) -> Option<Node> {
        let buttons =
            Section::ALL.map(|s| button(s.name(), command("section", s.index().to_string()), s == self.section));
        Some(Node::Column { children: buttons.into(), gap: Some(4.0), align: mochi_ui::Align::Start })
    }

    fn view(&self) -> Node {
        let mut out = Vec::new();
        if let Some(problem) = &self.broken {
            out.push(Node::row([
                Node::icon_sized(glyph::WARNING, TextSize::Body, Tone::Warning),
                Node::text(problem).tone(Tone::Warning).max_width(LINE - 30.0).into(),
            ]));
        }
        out.extend(match self.section {
            Section::General => self.general(),
            Section::Elements => self.elements(),
            Section::Style => self.style(),
            Section::Shortcuts => self.shortcuts(),
            Section::Updates => self.updates(),
            Section::Crashes => self.crashes(),
        });
        if let Some(message) = &self.message {
            out.push(Node::row([
                Node::icon_sized(glyph::WARNING, TextSize::Body, Tone::Warning),
                Node::text(capital(message)).tone(Tone::Warning).max_width(LINE - 30.0).into(),
            ]));
        }
        Node::Column { children: out, gap: Some(14.0), align: mochi_ui::Align::Start }
    }

    fn started(&mut self, waker: Waker) {
        self.waker = Some(waker);
        self.reload();
    }

    fn activated(&mut self) {
        self.reload();
    }

    fn woke(&mut self) -> Flow {
        let mut flow = Flow::Stay;
        while let Ok(done) = self.rx.try_recv() {
            match done {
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

    fn key(&mut self, vk: u16, modifiers: Modifiers, field: Option<&str>) -> Option<Flow> {
        if vk == VK_TAB && modifiers.ctrl {
            self.open_section(self.section.step(if modifiers.shift { -1 } else { 1 }));
            return Some(Flow::Stay);
        }
        // Escape in a shortcut puts back the saved one.
        let command = field.and_then(|f| f.strip_prefix("key-edit:"))?;
        if vk != VK_ESCAPE {
            return None;
        }
        let saved = self.config.keys.get(command).map(|s| s.get_ref().clone()).unwrap_or_default();
        self.drafts.insert(command.to_string(), saved);
        Some(Flow::Stay)
    }

    fn act(&mut self, invocation: Invocation) -> Flow {
        let arg = invocation.arg.unwrap_or_default();
        let name = invocation.name.as_str();
        match name {
            "section" => {
                let section = arg.parse().ok().and_then(|i: usize| Section::ALL.get(i).copied());
                self.open_section(section.unwrap_or(Section::General));
            }
            "set" => match decode(&arg) {
                Some(edit) => self.change(&edit),
                None => self.message = Some(format!("Unknown setting: {arg}")),
            },
            "unkey" => self.change(&Edit::RemoveShortcut(arg)),
            "sign-in" => match install::set_start_at_sign_in(arg == "on") {
                Ok(()) => self.sign_in = Some(install::start_at_sign_in()),
                Err(e) => self.message = Some(e),
            },
            "edit-file" => {
                let created = match self.path.try_exists() {
                    Ok(true) => Ok(()),
                    _ => write_atomically(&self.path, ""),
                };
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
                if let Some(command) = name.strip_prefix("key-edit:") {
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
    temporary.push(".tune");
    let temporary = PathBuf::from(temporary);
    std::fs::write(&temporary, text)?;
    std::fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use mochi_glaze::Theme;
    use mochi_ui::{Font, Measure};

    use super::*;
    use crate::kit::{PAD, lay_out};

    /// Every character is half the font size wide, as in mochi-ui's layout tests; lines are 1.3 times the size.
    struct FixedMeasure;

    impl Measure for FixedMeasure {
        fn text(&self, text: &str, font: &Font) -> (f32, f32) {
            (text.chars().count() as f32 * font.size * 0.5, font.size * 1.3)
        }
    }

    #[test]
    fn edits_survive_a_button() {
        let mut all = vec![
            Edit::Blob(true),
            Edit::Blob(false),
            Edit::Tab("clipboard".into(), false),
            Edit::Puff(true),
            Edit::BarBit("clock".into(), false),
            Edit::Motion(false),
            Edit::DailyCheck(true),
            Edit::Shortcut { command: "tune.open".into(), shortcut: "Win+Alt+T".into() },
            Edit::RemoveShortcut("bar.focus".into()),
        ];
        for choice in Choice::ALL {
            all.extend(choice.options().iter().map(|v| Edit::Choice(choice, v.to_string())));
        }
        for edit in all {
            assert_eq!(decode(&encode(&edit)), Some(edit.clone()), "{}", encode(&edit));
        }
        assert_eq!(decode("blob:maybe"), None);
        assert_eq!(decode("choice:size:big"), None);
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

    /// Settings with something in every list, for the longest look of each section.
    fn busy() -> Settings {
        let mut s = Settings::new(PathBuf::from("mochi.toml"));
        s.sign_in = Some(true);
        s.reset_drafts();
        s.drafts.insert("bit.clock.open".into(), "Win+Alt+C".into());
        s.broken = Some("mochi.toml line 4: thickness must be from 24 to 96, not 400".into());
        s.message = Some("The Blob needs at least one tab.".into());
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
        use mochi_ui::HitTarget;
        let theme = Theme::default();
        let mut s = Settings::new(PathBuf::from("mochi.toml"));
        s.section = Section::Shortcuts;
        s.reset_drafts();
        let field = |laid: &mochi_ui::Laid, i: usize| match &laid.hits[i].target {
            HitTarget::Input { on_change, .. } => on_change.clone(),
            other => format!("{other:?}"),
        };
        let before = lay_out(&s, 700.0, &theme, &FixedMeasure);
        let at = (0..before.hits.len()).find(|&i| field(&before, i) == "new-shortcut");
        s.drafts.insert("tune.open".into(), "Win+Alt+T".into());
        let after = lay_out(&s, 700.0, &theme, &FixedMeasure);
        let moved = crate::kit::follow(&before, &after, at).unwrap();
        assert_eq!(field(&after, moved), "new-shortcut");
        assert!(moved > at.unwrap(), "the field moved down with the new row");
        s.drafts.remove("tune.open");
        let gone = lay_out(&s, 700.0, &theme, &FixedMeasure);
        assert_eq!(
            crate::kit::follow(&after, &gone, Some(moved)).map(|i| field(&gone, i)).as_deref(),
            Some("new-shortcut")
        );
    }

    #[test]
    fn every_section_fits_the_window() {
        let theme = Theme::default();
        let (width, height) = (crate::TUNE.min_width - 2.0 * PAD, crate::TUNE.min_height - 2.0 * PAD);
        for section in Section::ALL {
            let mut s = busy();
            s.section = section;
            let laid = lay_out(&s, width, &theme, &FixedMeasure);
            assert!(laid.width <= width, "{section:?} is {} wide", laid.width);
            assert!(laid.height <= height, "{section:?} is {} tall", laid.height);
            for hit in &laid.hits {
                assert!(hit.rect.x + hit.rect.w <= width + 0.5, "{section:?}: {} sticks out", hit.label);
            }
        }
    }
}
