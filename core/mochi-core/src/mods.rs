//! Mods: Bits whose logic runs in another process. What `mod.toml` says and the user agrees to, and protocol 1, the
//! JSON lines Mochi and a Mod send each other (docs/mods.md). Pure: `mochi_services::mods` runs them.

use std::collections::{BTreeMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;

use crate::command::Invocation;
use crate::edit;
use crate::json::{self, Json};

pub const PROTOCOL: u32 = 1;
/// The most memory a Mod may ask for and gets by default, in MB.
const MEMORY: std::ops::RangeInclusive<u32> = 16..=256;
const DEFAULT_MEMORY: u32 = 64;
/// Commands a Mod may ask for, with what each lets it do. None starts a program, types into a window or changes
/// settings; keep it that way.
pub const COMMANDS: [(&str, &str); 8] = [
    ("media.play_pause", "play and pause media"),
    ("media.next", "skip to the next track"),
    ("media.previous", "go back to the previous track"),
    ("media.seek", "move within the track"),
    ("text.copy", "put text on the clipboard"),
    ("reminders.add", "add reminders"),
    ("todo.add", "add to-dos"),
    ("notes.new", "write new notes"),
];

const PROGRAM_FILES: &str = "%ProgramFiles%\\";
const MAX_ELEMENTS: usize = 500;
const MAX_DEPTH: usize = 16;
const MAX_TEXT: usize = 1000;
/// Widths and heights a Mod may ask for; more than any popover has.
const MAX_SIZE: f64 = 1000.0;

/// Whether `name` can name a Mod, and with it its folder and container.
pub fn valid_name(name: &str) -> bool {
    (1..=32).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// What a Mod may do: what the user agrees to, and is asked about again when any of it changes.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Terms {
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default = "default_memory")]
    pub memory: u32,
    #[serde(default)]
    pub permissions: Permissions,
}

fn default_memory() -> u32 {
    DEFAULT_MEMORY
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Permissions {
    pub internet: bool,
    pub links: bool,
    pub commands: Vec<String>,
}

impl Terms {
    fn check(&self) -> Result<(), String> {
        let text = std::iter::once(&self.program).chain(&self.args);
        if text.into_iter().any(|text| text.chars().any(char::is_control)) {
            return Err("program and args may not hold control characters".into());
        }
        let inside = |path: &str| {
            !path.is_empty()
                && !path.contains(':')
                && Path::new(path).components().all(|part| matches!(part, Component::Normal(_)))
        };
        let shared = self.program.strip_prefix(PROGRAM_FILES);
        if !shared.map_or(!self.program.starts_with('%') && inside(&self.program), inside) {
            return Err(format!(
                "program must be a path inside the Mod's folder, or one starting with {PROGRAM_FILES}, not \"{}\"",
                self.program
            ));
        }
        if !MEMORY.contains(&self.memory) {
            return Err(format!("memory must be from {} to {}", MEMORY.start(), MEMORY.end()));
        }
        let unknown = self.permissions.commands.iter().find(|name| !COMMANDS.iter().any(|(known, _)| known == name));
        match unknown {
            Some(name) => Err(format!(
                "commands: \"{name}\" is not open to Mods; use {}",
                COMMANDS.map(|(name, _)| name).join(", ")
            )),
            None => Ok(()),
        }
    }

    /// The program's full path. `folder` is the Mod's.
    pub fn program(&self, folder: &Path, program_files: &Path) -> PathBuf {
        match self.program.strip_prefix(PROGRAM_FILES) {
            Some(rest) => program_files.join(rest),
            None => folder.join(&self.program),
        }
    }

    /// The program and its arguments, as one line to read.
    pub fn line(&self) -> String {
        std::iter::once(&self.program).chain(&self.args).cloned().collect::<Vec<_>>().join(" ")
    }

    /// What it may do beyond showing its Bit, one sentence each.
    pub fn allows(&self) -> Vec<String> {
        let permissions = &self.permissions;
        let mut out = Vec::new();
        if permissions.internet {
            out.push("Connect to any server on the internet".to_string());
        }
        if permissions.links {
            out.push("Show buttons that open web pages in your browser".into());
        }
        for (name, about) in COMMANDS {
            if permissions.commands.iter().any(|command| command == name) {
                let mut about = about.to_string();
                about[..1].make_ascii_uppercase();
                out.push(format!("{about} ({name})"));
            }
        }
        out
    }

    fn write(&self, name: &str) -> String {
        let Permissions { internet, links, commands } = &self.permissions;
        format!(
            "[{name}]\nprogram = {}\nargs = {}\nmemory = {}\npermissions = {{ internet = {internet}, links = {links}, commands = {} }}\n",
            edit::string(&self.program),
            edit::strings(&self.args),
            self.memory,
            edit::strings(commands),
        )
    }
}

/// A Mod's `mod.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub title: String,
    pub description: String,
    pub version: String,
    pub terms: Terms,
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Self, String> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Written {
            protocol: u32,
            title: String,
            #[serde(default)]
            description: String,
            #[serde(default)]
            version: String,
            program: String,
            #[serde(default)]
            args: Vec<String>,
            #[serde(default = "default_memory")]
            memory: u32,
            #[serde(default)]
            permissions: Permissions,
        }
        let written: Written = toml::from_str(text).map_err(|error| {
            let error = crate::config::toml_error(text, error);
            format!("mod.toml, line {}: {}", error.line, error.message)
        })?;
        if written.protocol != PROTOCOL {
            return Err(format!("mod.toml: this Mochi speaks protocol {PROTOCOL}, not {}", written.protocol));
        }
        let title = one_line(&written.title);
        if title.is_empty() || title.chars().count() > 64 {
            return Err("mod.toml: title must be 1 to 64 characters".into());
        }
        let Written { program, args, memory, permissions, .. } = written;
        let terms = Terms { program, args, memory, permissions };
        terms.check().map_err(|error| format!("mod.toml: {error}"))?;
        Ok(Self { title, description: one_line(&written.description), version: one_line(&written.version), terms })
    }
}

/// `text` without line breaks and other control characters, which could hide part of what the user reads.
fn one_line(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_string()
}

/// What the user agreed to, by Mod.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Approvals(BTreeMap<String, Terms>);

impl Approvals {
    /// Reads what `to_text` wrote. Anything it did not write allows nothing.
    pub fn parse(text: &str) -> Self {
        let mut mods: BTreeMap<String, Terms> = toml::from_str(text).unwrap_or_default();
        mods.retain(|name, terms| valid_name(name) && terms.check().is_ok());
        Self(mods)
    }

    pub fn to_text(&self) -> String {
        let mods: Vec<String> = self.0.iter().map(|(name, terms)| terms.write(name)).collect();
        format!("# What Mochi's Mods may do, as agreed to in Tune.\n{}", mods.concat())
    }

    pub fn allow(&mut self, name: &str, terms: &Terms) {
        self.0.insert(name.into(), terms.clone());
    }

    pub fn refuse(&mut self, name: &str) {
        self.0.remove(name);
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    /// The terms last agreed to, which may no longer be what the Mod asks for.
    pub fn of(&self, name: &str) -> Option<&Terms> {
        self.0.get(name)
    }

    pub fn allows(&self, name: &str, terms: &Terms) -> bool {
        self.of(name) == Some(terms)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size {
    Caption,
    #[default]
    Body,
    Subtitle,
    Title,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Normal,
    Muted,
    Accent,
    Warning,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Start,
    Centre,
    End,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    Ambient,
    #[default]
    Running,
    Alert,
}

/// What pressing a button does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Press {
    /// The Mod hears of it.
    Id(String),
    /// Opens this web address; the Mod hears nothing.
    Link(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub content: Element,
    pub id: Option<String>,
    pub label: String,
    pub selected: bool,
}

/// What a look is made of. Checked by `parse`: ids are unique, sizes sane and texts one line each.
#[derive(Clone, Debug, PartialEq)]
pub enum Element {
    Text { text: String, size: Size, tone: Tone, bold: bool, heading: bool, max_width: Option<f32> },
    Icon { icon: char, size: Size, tone: Tone },
    Row { children: Vec<Element>, gap: Option<f32> },
    Wrap { children: Vec<Element>, gap: Option<f32> },
    Column { children: Vec<Element>, gap: Option<f32>, align: Align },
    Grid { columns: u16, children: Vec<Element> },
    Card(Box<Element>),
    Progress { value: f32, width: f32, tone: Tone },
    Spacer(f32),
    Button { press: Press, content: Box<Element>, label: String, filled: bool },
    Switch { id: String, on: bool, label: String },
    Slider { id: String, value: f32, width: f32, label: String },
    Input { id: String, value: String, placeholder: String, width: f32, label: String },
    List(Vec<Item>),
}

impl Element {
    /// The first text in it, to name a button by.
    fn first_text(&self) -> Option<&str> {
        match self {
            Self::Text { text, .. } => Some(text).filter(|text| !text.trim().is_empty()).map(String::as_str),
            Self::Row { children, .. }
            | Self::Wrap { children, .. }
            | Self::Column { children, .. }
            | Self::Grid { children, .. } => children.iter().find_map(Self::first_text),
            Self::Card(content) => content.first_text(),
            _ => None,
        }
    }

    /// Every control the user can change, with its value as the Mod gave it.
    fn controls(&self, out: &mut Vec<(String, Value)>) {
        match self {
            Self::Switch { id, on, .. } => out.push((id.clone(), Value::On(*on))),
            Self::Slider { id, value, .. } => out.push((id.clone(), Value::Level(*value))),
            Self::Input { id, value, .. } => out.push((id.clone(), Value::Text(value.clone()))),
            Self::Row { children, .. }
            | Self::Wrap { children, .. }
            | Self::Column { children, .. }
            | Self::Grid { children, .. } => children.iter().for_each(|child| child.controls(out)),
            Self::Card(content) => content.controls(out),
            Self::List(items) => items.iter().for_each(|item| item.content.controls(out)),
            _ => {}
        }
    }
}

/// A compact look for the Blob.
#[derive(Clone, Debug, PartialEq)]
pub struct Short {
    pub look: Element,
    pub level: Level,
}

/// A card on the Blob's home tab.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub icon: char,
    pub title: String,
    pub note: String,
    pub line: String,
    pub idle: bool,
}

/// Everything a Mod shows now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Looks {
    pub closed: Option<Element>,
    pub open: Option<Element>,
    pub tooltip: Option<String>,
    pub live: Option<Short>,
    pub tile: Option<Tile>,
}

/// The parts of a `look` message: None left out, Some(None) removed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    closed: Option<Option<Element>>,
    open: Option<Option<Element>>,
    tooltip: Option<Option<String>>,
    live: Option<Option<Short>>,
    tile: Option<Option<Tile>>,
}

impl Looks {
    pub fn apply(&mut self, change: Change) {
        fn put<T>(slot: &mut Option<T>, new: Option<Option<T>>) {
            if let Some(new) = new {
                *slot = new;
            }
        }
        put(&mut self.closed, change.closed);
        put(&mut self.open, change.open);
        put(&mut self.tooltip, change.tooltip);
        put(&mut self.live, change.live);
        put(&mut self.tile, change.tile);
    }
}

/// What a control holds.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    On(bool),
    Level(f32),
    Text(String),
}

impl Value {
    /// `text` as a value of the same kind.
    pub fn read(&self, text: &str) -> Option<Self> {
        match self {
            Self::On(_) => text.parse().ok().map(Self::On),
            Self::Level(_) => text.parse::<f32>().ok().filter(|v| (0.0..=1.0).contains(v)).map(Self::Level),
            Self::Text(_) => Some(Self::Text(text.into())),
        }
    }

    fn json(&self) -> Json {
        match self {
            Self::On(on) => Json::Bool(*on),
            Self::Level(level) => Json::Number(level.to_string()),
            Self::Text(text) => Json::String(text.clone()),
        }
    }
}

/// A control's value as the user sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub value: Value,
    /// Grows when the Mod gives it another value than the last one it gave; only then does that win over the user's.
    pub revision: u32,
}

/// The controls of a Mod's open look: what the Mod last gave each, and what shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Controls {
    pub shown: BTreeMap<String, Control>,
    given: BTreeMap<String, Value>,
    revision: u32,
}

impl Controls {
    /// Takes in a new open look.
    pub fn look(&mut self, open: Option<&Element>) {
        let mut now = Vec::new();
        if let Some(open) = open {
            open.controls(&mut now);
        }
        self.shown.retain(|id, _| now.iter().any(|(other, _)| other == id));
        for (id, value) in &now {
            if self.given.get(id) != Some(value) || !self.shown.contains_key(id) {
                self.revision += 1;
                self.shown.insert(id.clone(), Control { value: value.clone(), revision: self.revision });
            }
        }
        self.given = now.into_iter().collect();
    }

    /// The user gave control `id` the value written `text`; the value, when there is such a control.
    pub fn set(&mut self, id: &str, text: &str) -> Option<Value> {
        let control = self.shown.get_mut(id)?;
        control.value = control.value.read(text)?;
        Some(control.value.clone())
    }
}

/// How a Mod is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Starting,
    Running,
    /// The user has not allowed it, or not what it asks for now.
    Waiting,
    /// There is no such Mod, or its `mod.toml` is wrong; why.
    Missing(String),
    /// It stopped, for this reason, and starts again in a moment.
    Again(String),
    /// It stopped too often, the last time for this reason, and stays off until the user starts it.
    Off(String),
}

impl Status {
    /// One word for the state file, and why.
    pub fn parts(&self) -> (&'static str, &str) {
        match self {
            Self::Starting => ("starting", ""),
            Self::Running => ("running", ""),
            Self::Waiting => ("waiting", ""),
            Self::Missing(why) => ("missing", why),
            Self::Again(why) => ("again", why),
            Self::Off(why) => ("off", why),
        }
    }
}

/// A Mod's Bit as its service sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    /// The Bit's id.
    pub bit: String,
    /// The Mod's title; its name while `mod.toml` cannot be read.
    pub title: String,
    pub status: Status,
    pub looks: Arc<Looks>,
    pub controls: Arc<BTreeMap<String, Control>>,
}

/// What the user did with a Mod's Bit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    Press(String),
    /// A control changed; its new value as text.
    Set(String, String),
    Submit(String, String),
    Click(&'static str),
    Wheel(i32),
    Command(String, Option<String>),
    /// Its open look came up (true) or went.
    Opened(bool),
    /// Start it again, now.
    Start,
}

/// The command a control runs: `what` is `press`, `set` or `submit`, and the value is its argument. The control's id
/// is part of the name, since a field's argument is the text exactly as typed.
pub fn control(bit: &str, what: &str, id: &str) -> String {
    // The Bit's id ends at the last dot.
    format!("bit.{bit}.mod_{what}:{}", id.replace('.', "/"))
}

/// Reads `bit.<id>.<name> [arg]`. Names starting with `mod_` are what Mochi's own controls run; the Mod gets all
/// others as they are.
pub fn input(name: &str, arg: Option<&str>) -> Result<Input, String> {
    let Some(own) = name.strip_prefix("mod_") else {
        return Ok(Input::Command(name.into(), arg.map(String::from)));
    };
    let arg = arg.unwrap_or_default();
    if let Some((what, id)) = own.split_once(':') {
        let id = id.replace('/', ".");
        return match what {
            "press" => Ok(Input::Press(id)),
            "set" => Ok(Input::Set(id, arg.into())),
            "submit" => Ok(Input::Submit(id, arg.into())),
            _ => Err("is not a command".into()),
        };
    }
    Ok(match (own, arg) {
        ("click", "left") => Input::Click("left"),
        ("click", "right") => Input::Click("right"),
        ("click", "middle") => Input::Click("middle"),
        ("wheel", steps) => Input::Wheel(steps.parse().map_err(|_| "needs a number of steps")?),
        ("start", _) => Input::Start,
        _ => return Err("is not a command".into()),
    })
}

fn message(kind: &str, fields: impl IntoIterator<Item = (&'static str, Json)>) -> String {
    let kind = ("type".to_string(), Json::String(kind.into()));
    let fields = fields.into_iter().map(|(key, value)| (key.to_string(), value));
    Json::Object(std::iter::once(kind).chain(fields).collect()).to_string()
}

fn words(text: &str) -> Json {
    Json::String(text.into())
}

fn maybe(text: Option<&str>) -> Json {
    text.map_or(Json::Null, words)
}

pub struct Hello<'a> {
    pub mochi: &'a str,
    pub bit: &'a str,
    pub locale: &'a str,
    /// The Mod's data folder.
    pub data: &'a str,
    /// The Bit's `options`, as JSON.
    pub options: &'a str,
}

pub fn hello(hello: &Hello) -> String {
    message(
        "hello",
        [
            ("protocol", Json::Number(PROTOCOL.to_string())),
            ("mochi", words(hello.mochi)),
            ("bit", words(hello.bit)),
            ("locale", words(hello.locale)),
            ("data", words(hello.data)),
            ("options", json::parse(hello.options).unwrap_or(Json::Object(Vec::new()))),
        ],
    )
}

pub fn press(id: &str) -> String {
    message("press", [("id", words(id))])
}

pub fn set(id: &str, value: &Value) -> String {
    message("set", [("id", words(id)), ("value", value.json())])
}

pub fn submit(id: &str, value: &str) -> String {
    message("submit", [("id", words(id)), ("value", words(value))])
}

pub fn click(button: &str) -> String {
    message("click", [("button", words(button))])
}

pub fn wheel(steps: i32) -> String {
    message("wheel", [("steps", Json::Number(steps.to_string()))])
}

pub fn opened(open: bool) -> String {
    message(if open { "opened" } else { "closed" }, [])
}

pub fn command(name: &str, argument: Option<&str>) -> String {
    message("command", [("name", words(name)), ("argument", maybe(argument))])
}

/// The answer to a `run`. `request` is as the Mod wrote it.
pub fn result(request: &str, error: Option<&str>) -> String {
    message("result", [("request", Json::Number(request.into())), ("error", maybe(error))])
}

pub fn error(why: &str) -> String {
    message("error", [("message", words(why))])
}

pub fn ping(n: u64) -> String {
    message("ping", [("n", Json::Number(n.to_string()))])
}

pub fn stop() -> String {
    message("stop", [])
}

/// A Bit's `options` table as JSON. Dates become texts, and numbers JSON has no word for `null`.
pub fn options_json(options: &toml::Table) -> String {
    fn value(from: &toml::Value) -> Json {
        match from {
            toml::Value::String(text) => Json::String(text.clone()),
            toml::Value::Integer(number) => Json::Number(number.to_string()),
            toml::Value::Float(number) if number.is_finite() => Json::Number(number.to_string()),
            toml::Value::Float(_) => Json::Null,
            toml::Value::Boolean(on) => Json::Bool(*on),
            toml::Value::Datetime(when) => Json::String(when.to_string()),
            toml::Value::Array(items) => Json::Array(items.iter().map(value).collect()),
            toml::Value::Table(fields) => table(fields),
        }
    }
    fn table(from: &toml::Table) -> Json {
        Json::Object(from.iter().map(|(key, item)| (key.clone(), value(item))).collect())
    }
    table(options).to_string()
}

/// A message from a Mod.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    Ready,
    Look(Box<Change>),
    Peek(Short),
    /// Run this command and send the answer under `request`, as the Mod wrote it.
    Run(Invocation, Option<String>),
    Pong(u64),
}

/// Reads a line from a Mod that may do what `permissions` says, or explains what is wrong with it.
pub fn parse(line: &str, permissions: &Permissions) -> Result<Said, String> {
    let message = json::parse(line).ok_or("this is not a JSON value on one line")?;
    let kind = message.get("type").and_then(Json::as_str).ok_or("a message is an object with a type")?.to_string();
    let mut reader = Reader { permissions, ids: HashSet::new(), count: 0 };
    let known: &[&str] = match kind.as_str() {
        "ready" => &["protocol"],
        "look" => &["closed", "open", "tooltip", "live", "tile"],
        "peek" => &["look", "level"],
        "run" => &["command", "argument", "request"],
        "pong" => &["n"],
        _ => return Err(format!("there is no message of type \"{kind}\"")),
    };
    let fields = Fields::new(&kind, &message, known)?;
    match kind.as_str() {
        "ready" => match fields.number("protocol")? {
            Some(n) if n == f64::from(PROTOCOL) => Ok(Said::Ready),
            _ => Err(format!("ready: protocol must be {PROTOCOL}")),
        },
        "look" => {
            fn part<T>(value: Option<&Json>, read: impl FnOnce(&Json) -> Result<T, String>) -> Parted<T> {
                value.map(|value| if *value == Json::Null { Ok(None) } else { read(value).map(Some) }).transpose()
            }
            type Parted<T> = Result<Option<Option<T>>, String>;
            Ok(Said::Look(Box::new(Change {
                closed: part(fields.get("closed"), |v| reader.simple(v))?,
                open: part(fields.get("open"), |v| reader.element(v, 1, false))?,
                tooltip: part(fields.get("tooltip"), |_| {
                    let text = fields.long_text("tooltip")?.unwrap_or_default();
                    Ok(text.to_string())
                })?,
                live: part(fields.get("live"), |v| {
                    let live = Fields::new("live", v, &["look", "level"])?;
                    reader.short(&live)
                })?,
                tile: part(fields.get("tile"), tile)?,
            })))
        }
        "peek" => reader.short(&fields).map(Said::Peek),
        "run" => {
            let name = fields.need(fields.text("command")?, "command")?;
            if !permissions.commands.contains(&name) {
                return Err(format!("run: this Mod has no permission for \"{name}\""));
            }
            let arg = fields.long_text("argument")?.map(String::from);
            let request = match fields.get("request") {
                None | Some(Json::Null) => None,
                Some(Json::Number(number)) => Some(number.clone()),
                Some(_) => return Err("run: request must be a number".into()),
            };
            Ok(Said::Run(Invocation { name, arg }, request))
        }
        _ => match fields.number("n")? {
            Some(n) if n >= 0.0 => Ok(Said::Pong(n as u64)),
            _ => Err("pong: n must be the number of the ping".into()),
        },
    }
}

fn tile(value: &Json) -> Result<Tile, String> {
    let fields = Fields::new("tile", value, &["icon", "title", "note", "line", "idle"])?;
    Ok(Tile {
        icon: fields.icon()?,
        title: fields.need(fields.text("title")?, "title")?,
        note: fields.text("note")?.unwrap_or_default(),
        line: fields.text("line")?.unwrap_or_default(),
        idle: fields.flag("idle")?,
    })
}

/// The fields of one object, every one of them known.
struct Fields<'a> {
    what: &'a str,
    object: &'a Json,
}

impl<'a> Fields<'a> {
    fn new(what: &'a str, object: &'a Json, known: &[&str]) -> Result<Self, String> {
        let Json::Object(fields) = object else { return Err(format!("{what} must be an object")) };
        match fields.iter().find(|(key, _)| key != "type" && !known.contains(&key.as_str())) {
            Some((key, _)) => Err(format!("{what} has no field \"{key}\"; it takes {}", known.join(", "))),
            None => Ok(Self { what, object }),
        }
    }

    fn get(&self, key: &str) -> Option<&'a Json> {
        self.object.get(key)
    }

    fn need<T>(&self, value: Option<T>, key: &str) -> Result<T, String> {
        value.ok_or_else(|| format!("{} needs {key}", self.what))
    }

    /// A text as it is, line breaks included.
    fn long_text(&self, key: &str) -> Result<Option<&'a str>, String> {
        match self.get(key) {
            None | Some(Json::Null) => Ok(None),
            Some(Json::String(text)) if text.chars().count() <= MAX_TEXT => Ok(Some(text)),
            Some(Json::String(_)) => Err(format!("{}: {key} has more than {MAX_TEXT} characters", self.what)),
            Some(_) => Err(format!("{}: {key} must be a text", self.what)),
        }
    }

    /// A text shown on one line.
    fn text(&self, key: &str) -> Result<Option<String>, String> {
        let one = |text: &str| text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        Ok(self.long_text(key)?.map(one))
    }

    fn flag(&self, key: &str) -> Result<bool, String> {
        match self.get(key) {
            None => Ok(false),
            Some(Json::Bool(on)) => Ok(*on),
            Some(_) => Err(format!("{}: {key} must be true or false", self.what)),
        }
    }

    fn number(&self, key: &str) -> Result<Option<f64>, String> {
        match self.get(key) {
            None => Ok(None),
            Some(value) => match value.as_f64() {
                Some(number) => Ok(Some(number)),
                None => Err(format!("{}: {key} must be a number", self.what)),
            },
        }
    }

    fn within(&self, key: &str, low: f64, high: f64) -> Result<Option<f32>, String> {
        match self.number(key)? {
            Some(number) if (low..=high).contains(&number) => Ok(Some(number as f32)),
            Some(_) => Err(format!("{}: {key} must be from {low} to {high}", self.what)),
            None => Ok(None),
        }
    }

    fn word<T: Copy + Default>(&self, key: &str, words: &[(&str, T)]) -> Result<T, String> {
        let Some(value) = self.get(key) else { return Ok(T::default()) };
        let found = value.as_str().and_then(|word| words.iter().find(|(name, _)| *name == word));
        found.map(|(_, value)| *value).ok_or_else(|| {
            let names: Vec<&str> = words.iter().map(|(name, _)| *name).collect();
            format!("{}: {key} must be one of {}", self.what, names.join(", "))
        })
    }

    fn tone(&self) -> Result<Tone, String> {
        let tones =
            [("normal", Tone::Normal), ("muted", Tone::Muted), ("accent", Tone::Accent), ("warning", Tone::Warning)];
        self.word("tone", &tones)
    }

    fn size(&self) -> Result<Size, String> {
        let sizes =
            [("caption", Size::Caption), ("body", Size::Body), ("subtitle", Size::Subtitle), ("title", Size::Title)];
        self.word("size", &sizes)
    }

    fn icon(&self) -> Result<char, String> {
        let text = self.need(self.text("icon")?, "icon")?;
        icon(&text).ok_or_else(|| format!("{}: \"{text}\" is not a character or a code point like \"E705\"", self.what))
    }

    fn items(&self, key: &str) -> Result<&'a [Json], String> {
        match self.get(key) {
            Some(Json::Array(items)) => Ok(items),
            _ => Err(format!("{} needs {key}, a list", self.what)),
        }
    }
}

/// An icon written as a hex code point of Segoe Fluent Icons (`E705`) or as the character itself.
pub fn icon(text: &str) -> Option<char> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => (!c.is_control() && !c.is_whitespace()).then_some(c),
        _ if (4..=6).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit()) => {
            u32::from_str_radix(text, 16).ok().and_then(char::from_u32)
        }
        _ => None,
    }
}

fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

/// Whether `link` is a web address and nothing else: no other scheme, and no characters that hide where it goes.
fn valid_link(link: &str) -> bool {
    let lower = link.to_ascii_lowercase();
    let rest = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"));
    rest.is_some_and(|rest| rest.starts_with(|c: char| c.is_alphanumeric() || c == '['))
        && !link.chars().any(|c| c.is_control() || c.is_whitespace() || matches!(c, '"' | '<' | '>' | '\\' | '`'))
}

struct Reader<'a> {
    permissions: &'a Permissions,
    ids: HashSet<String>,
    count: usize,
}

impl Reader<'_> {
    /// `closed`, `live` and `peek`: one row, with nothing to press.
    fn simple(&mut self, value: &Json) -> Result<Element, String> {
        let element = self.element(value, 1, true)?;
        fn check(element: &Element) -> bool {
            match element {
                Element::Row { children, .. } => children.iter().all(check),
                Element::Text { .. } | Element::Icon { .. } | Element::Progress { .. } | Element::Spacer(_) => true,
                _ => false,
            }
        }
        if check(&element) {
            Ok(element)
        } else {
            Err("closed, live and peek take only text, icon, row, progress and spacer".into())
        }
    }

    fn short(&mut self, fields: &Fields) -> Result<Short, String> {
        let look = fields.need(fields.get("look"), "look")?;
        let levels = [("ambient", Level::Ambient), ("running", Level::Running), ("alert", Level::Alert)];
        Ok(Short { look: self.simple(look)?, level: fields.word("level", &levels)? })
    }

    fn id(&mut self, fields: &Fields) -> Result<Option<String>, String> {
        let Some(id) = fields.text("id")? else { return Ok(None) };
        if !valid_id(&id) {
            return Err(format!("{}: id must be 1 to 64 letters, digits, _, - or .", fields.what));
        }
        if !self.ids.insert(id.clone()) {
            return Err(format!("the id \"{id}\" is used twice"));
        }
        Ok(Some(id))
    }

    /// `inert`: inside something that is pressed as a whole, where no other control can go.
    fn element(&mut self, value: &Json, depth: usize, inert: bool) -> Result<Element, String> {
        self.count += 1;
        if self.count > MAX_ELEMENTS {
            return Err(format!("a look has at most {MAX_ELEMENTS} elements"));
        }
        if depth > MAX_DEPTH {
            return Err(format!("a look is at most {MAX_DEPTH} elements deep"));
        }
        let shorthand;
        let value = match value {
            Json::String(_) => {
                shorthand = Json::Object(vec![("type".into(), words("text")), ("text".into(), value.clone())]);
                &shorthand
            }
            other => other,
        };
        let kind = value.get("type").and_then(Json::as_str).ok_or("an element is a text or an object with a type")?;
        let known: &[&str] = match kind {
            "text" => &["text", "size", "tone", "bold", "heading", "max_width"],
            "icon" => &["icon", "size", "tone"],
            "row" | "wrap" => &["children", "gap"],
            "column" => &["children", "gap", "align"],
            "grid" => &["columns", "children"],
            "card" => &["content"],
            "progress" => &["value", "width", "tone"],
            "spacer" => &["size"],
            "button" => &["id", "link", "content", "label", "filled"],
            "switch" => &["id", "on", "label"],
            "slider" => &["id", "value", "width", "label"],
            "input" => &["id", "width", "label", "value", "placeholder"],
            "list" => &["items"],
            _ => return Err(format!("there is no element of type \"{kind}\"")),
        };
        if inert && matches!(kind, "button" | "switch" | "slider" | "input" | "list") {
            return Err(format!("a {kind} cannot be here: closed looks, buttons and list items hold no controls"));
        }
        let fields = Fields::new(kind, value, known)?;
        let gap = || fields.within("gap", 0.0, 100.0);
        let width = || fields.need(fields.within("width", 1.0, MAX_SIZE)?, "width");
        let level = |key: &str| fields.need(fields.within(key, 0.0, 1.0)?, key);
        Ok(match kind {
            "text" => Element::Text {
                text: fields.need(fields.text("text")?, "text")?,
                size: fields.size()?,
                tone: fields.tone()?,
                bold: fields.flag("bold")?,
                heading: fields.flag("heading")?,
                max_width: fields.within("max_width", 1.0, MAX_SIZE)?,
            },
            "icon" => Element::Icon { icon: fields.icon()?, size: fields.size()?, tone: fields.tone()? },
            "row" => Element::Row { gap: gap()?, children: self.children(&fields, depth, inert)? },
            "wrap" => Element::Wrap { gap: gap()?, children: self.children(&fields, depth, inert)? },
            "column" => Element::Column {
                gap: gap()?,
                align: fields
                    .word("align", &[("start", Align::Start), ("centre", Align::Centre), ("end", Align::End)])?,
                children: self.children(&fields, depth, inert)?,
            },
            "grid" => Element::Grid {
                columns: match fields.number("columns")? {
                    Some(n) if (1.0..=12.0).contains(&n) && n.fract() == 0.0 => n as u16,
                    _ => return Err("grid: columns must be a whole number from 1 to 12".into()),
                },
                children: self.children(&fields, depth, inert)?,
            },
            "card" => Element::Card(Box::new(self.content(&fields, depth, inert)?)),
            "progress" => Element::Progress { value: level("value")?, width: width()?, tone: fields.tone()? },
            "spacer" => Element::Spacer(fields.need(fields.within("size", 0.0, MAX_SIZE)?, "size")?),
            "button" => {
                let press = match (self.id(&fields)?, fields.long_text("link")?) {
                    (Some(id), None) => Press::Id(id),
                    (None, Some(_)) if !self.permissions.links => {
                        return Err("button: a link needs the permission links".into());
                    }
                    (None, Some(link)) if valid_link(link) => Press::Link(link.into()),
                    (None, Some(_)) => {
                        return Err("button: link must be a web address with https:// or http://".into());
                    }
                    _ => return Err("button needs an id or a link, not both".into()),
                };
                let content = self.content(&fields, depth, true)?;
                let label = self.label(&fields, &content)?;
                Element::Button { press, content: Box::new(content), label, filled: fields.flag("filled")? }
            }
            "switch" => Element::Switch {
                id: fields.need(self.id(&fields)?, "id")?,
                on: match fields.get("on") {
                    Some(Json::Bool(on)) => *on,
                    _ => return Err("switch needs on, true or false".into()),
                },
                label: fields.need(fields.text("label")?, "label")?,
            },
            "slider" => Element::Slider {
                id: fields.need(self.id(&fields)?, "id")?,
                value: level("value")?,
                width: width()?,
                label: fields.need(fields.text("label")?, "label")?,
            },
            "input" => Element::Input {
                id: fields.need(self.id(&fields)?, "id")?,
                value: fields.text("value")?.unwrap_or_default(),
                placeholder: fields.text("placeholder")?.unwrap_or_default(),
                width: width()?,
                label: fields.need(fields.text("label")?, "label")?,
            },
            _ => {
                let mut items = Vec::new();
                for item in fields.items("items")? {
                    let fields = Fields::new("list item", item, &["content", "id", "label", "selected"])?;
                    let id = self.id(&fields)?;
                    let content = self.content(&fields, depth, true)?;
                    let label = match &id {
                        Some(_) => self.label(&fields, &content)?,
                        None => fields.text("label")?.unwrap_or_default(),
                    };
                    items.push(Item { content, id, label, selected: fields.flag("selected")? });
                }
                Element::List(items)
            }
        })
    }

    fn children(&mut self, fields: &Fields, depth: usize, inert: bool) -> Result<Vec<Element>, String> {
        fields.items("children")?.iter().map(|child| self.element(child, depth + 1, inert)).collect()
    }

    fn content(&mut self, fields: &Fields, depth: usize, inert: bool) -> Result<Element, String> {
        self.element(fields.need(fields.get("content"), "content")?, depth + 1, inert)
    }

    /// What a screen reader says for something to press: its `label`, else the first text in it.
    fn label(&self, fields: &Fields, content: &Element) -> Result<String, String> {
        match fields.text("label")?.filter(|label| !label.trim().is_empty()) {
            Some(label) => Ok(label),
            None => content
                .first_text()
                .map(String::from)
                .ok_or_else(|| format!("{} without a text in it needs a label", fields.what)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = "protocol = 1\ntitle = \"Builds\"\nprogram = \"builds.exe\"\n";

    fn everything() -> Permissions {
        Permissions { internet: true, links: true, commands: vec!["text.copy".into()] }
    }

    fn read(line: &str) -> Result<Said, String> {
        parse(line, &everything())
    }

    fn change(line: &str) -> Change {
        match read(line) {
            Ok(Said::Look(change)) => *change,
            other => panic!("{line}: {other:?}"),
        }
    }

    /// Why an open look with this element is refused.
    fn refused(element: &str) -> String {
        read(&format!(r#"{{"type":"look","open":{element}}}"#)).expect_err(element)
    }

    #[test]
    fn reads_a_manifest() {
        let plain = Manifest::parse(MANIFEST).unwrap();
        assert_eq!((plain.title.as_str(), plain.terms.memory), ("Builds", 64));
        assert_eq!(plain.terms.permissions, Permissions::default());
        assert!(plain.terms.allows().is_empty());
        let full = Manifest::parse(
            "protocol = 1\ntitle = \"B\"\ndescription = \"two\\nlines\"\nversion = \"1\"\nargs = [\"a b\"]\nmemory = 256\n\
             program = '%ProgramFiles%\\nodejs\\node.exe'\n\
             [permissions]\ninternet = true\nlinks = true\ncommands = [\"text.copy\", \"media.next\"]\n",
        )
        .unwrap();
        assert_eq!(full.description, "two lines", "a line break cannot push the rest out of sight");
        assert_eq!(full.terms.program(Path::new("M"), Path::new("P")), Path::new("P").join("nodejs").join("node.exe"));
        assert_eq!(plain.terms.program(Path::new("M"), Path::new("P")), Path::new("M").join("builds.exe"));
        assert_eq!(full.terms.allows().len(), 4);
        assert!(full.terms.allows()[3].starts_with("Put text on the clipboard"), "{:?}", full.terms.allows());
    }

    #[test]
    fn refuses_manifests_that_reach_further() {
        let with = |line: &str| Manifest::parse(&format!("{MANIFEST}{line}\n"));
        let program = |path: &str| Manifest::parse(&format!("protocol = 1\ntitle = \"B\"\nprogram = '{path}'\n"));
        for path in [
            "",
            "..\\x.exe",
            "a\\..\\..\\x.exe",
            "C:\\Windows\\System32\\cmd.exe",
            "C:x.exe",
            "\\x.exe",
            "\\\\server\\x.exe",
            "%ProgramFiles%\\..\\Windows\\System32\\cmd.exe",
            "%ProgramFiles%\\",
            "%SystemRoot%\\System32\\cmd.exe",
            "x.exe:hidden",
        ] {
            assert!(program(path).unwrap_err().contains("program must be"), "{path}");
        }
        assert!(program("bin\\x.exe").is_ok());
        assert!(with("args = [\"a\\u0000b\"]").unwrap_err().contains("control"));
        assert!(with("memory = 15").unwrap_err().contains("16 to 256"));
        assert!(with("memory = 257").is_err());
        assert!(with("[permissions]\ncommands = [\"shell.launch\"]").unwrap_err().contains("not open to Mods"));
        assert!(with("[permissions]\nfiles = true").unwrap_err().contains("files"));
        assert!(with("colour = 1").is_err());
        assert!(Manifest::parse(&MANIFEST.replace("= 1", "= 2")).unwrap_err().contains("protocol"));
        assert!(["a", "my-mod-2"].iter().all(|name| valid_name(name)));
        assert!(!["", "A", "a b", "..", "a_b", &"a".repeat(33)].iter().any(|name| valid_name(name)));
    }

    /// The commands open to Mods exist, and none can start a program or type.
    #[test]
    fn commands_open_to_mods_are_mochis_own_harmless_ones() {
        for (name, _) in COMMANDS {
            assert!(crate::command::is_command(name), "{name}");
            assert!(
                !["shell.", "process.", "window.", "power.", "bit.", "config."].iter().any(|p| name.starts_with(p))
            );
        }
        assert!(!COMMANDS.iter().any(|(name, _)| *name == "text.paste"));
    }

    #[test]
    fn approvals_hold_only_for_what_was_agreed_to() {
        let terms = Manifest::parse(&format!("{MANIFEST}args = ['say \"hi\"', 'C:\\x']")).unwrap().terms;
        let mut approvals = Approvals::default();
        approvals.allow("builds", &terms);
        let mut read = Approvals::parse(&approvals.to_text());
        assert_eq!(read, approvals);
        assert!(read.allows("builds", &terms) && !read.allows("other", &terms));
        for change in [
            Terms { program: "other.exe".into(), ..terms.clone() },
            Terms { args: Vec::new(), ..terms.clone() },
            Terms { memory: 65, ..terms.clone() },
            Terms { permissions: Permissions { internet: true, ..Default::default() }, ..terms.clone() },
        ] {
            assert!(!read.allows("builds", &change), "{change:?}");
        }
        read.refuse("builds");
        assert!(!read.allows("builds", &terms));
        assert_eq!(Approvals::parse("not toml ["), Approvals::default());
        assert_eq!(Approvals::parse("[builds]\nprogram = '..\\x.exe'"), Approvals::default());
    }

    #[test]
    fn reads_the_example_in_the_documentation() {
        let looks = change(
            r#"{"type":"look","closed":{"type":"row","children":[{"type":"icon","icon":"E930"},"3 builds"]},"open":{"type":"button","id":"retry","content":"Retry"}}"#,
        );
        let mut now = Looks::default();
        now.apply(looks);
        let Some(Element::Row { children, .. }) = &now.closed else { panic!("{now:?}") };
        assert!(matches!(children[0], Element::Icon { icon: '\u{E930}', .. }));
        assert_eq!(children[1].first_text(), Some("3 builds"));
        assert!(matches!(&now.open, Some(Element::Button { press: Press::Id(id), label, .. })
            if id == "retry" && label == "Retry"));

        // Left out stays, null goes.
        now.apply(change(r#"{"type":"look","closed":"Retrying","open":null}"#));
        assert_eq!((now.closed.as_ref().and_then(Element::first_text), &now.open), (Some("Retrying"), &None));
        now.apply(change(r#"{"type":"look"}"#));
        assert_eq!(now.closed.as_ref().and_then(Element::first_text), Some("Retrying"));
    }

    #[test]
    fn reads_every_element_and_message() {
        let all = r#"{"type":"look","tooltip":"a\nb","tile":{"icon":"★","title":"T","idle":true},
            "live":{"look":"x","level":"alert"},"open":{"type":"column","align":"centre","gap":4,"children":[
            {"type":"text","text":"a","size":"title","tone":"warning","bold":true,"heading":true,"max_width":90},
            {"type":"wrap","children":[]},{"type":"grid","columns":2,"children":["a","b"]},
            {"type":"card","content":{"type":"progress","value":0.5,"width":80}},{"type":"spacer","size":8},
            {"type":"button","link":"https://example.com/a?b=c","content":"Go","filled":true},
            {"type":"switch","id":"s","on":true,"label":"S"},
            {"type":"slider","id":"l","value":1,"width":90,"label":"L"},
            {"type":"input","id":"i","width":90,"label":"I","value":"v","placeholder":"p"},
            {"type":"list","items":[{"content":"one","id":"1","selected":true},{"content":{"type":"icon","icon":"E930"}}]}
            ]}}"#
            .replace('\n', " ");
        let mut looks = Looks::default();
        looks.apply(change(&all));
        assert_eq!(looks.tooltip.as_deref(), Some("a\nb"));
        assert_eq!(looks.live.as_ref().map(|live| live.level), Some(Level::Alert));
        let mut controls = Controls::default();
        controls.look(looks.open.as_ref());
        assert_eq!(controls.shown.keys().collect::<Vec<_>>(), ["i", "l", "s"]);

        assert_eq!(read(r#"{"type":"ready","protocol":1}"#), Ok(Said::Ready));
        assert_eq!(read(r#"{"type":"pong","n":7}"#), Ok(Said::Pong(7)));
        let run = read(r#"{"type":"run","command":"text.copy","argument":"a b","request":3}"#);
        assert_eq!(run, Ok(Said::Run(Invocation::with_arg("text.copy", "a b"), Some("3".into()))));
        assert!(matches!(
            read(r#"{"type":"peek","look":"done"}"#),
            Ok(Said::Peek(Short { level: Level::Running, .. }))
        ));
    }

    #[test]
    fn refuses_what_it_does_not_know_or_allow() {
        for (line, why) in [
            ("nonsense", "JSON"),
            ("[1]", "type"),
            (r#"{"type":"exec"}"#, "no message"),
            (r#"{"type":"ready","protocol":2}"#, "protocol"),
            (r#"{"type":"look","colour":"x"}"#, "no field"),
            (r#"{"type":"run","command":"text.paste"}"#, "no permission"),
            (r#"{"type":"run","command":"shell.launch","argument":"cmd"}"#, "no permission"),
            (r#"{"type":"look","closed":{"type":"button","id":"a","content":"x"}}"#, "cannot be here"),
            (r#"{"type":"look","closed":{"type":"column","children":[]}}"#, "take only"),
        ] {
            let error = read(line).expect_err(line);
            assert!(error.contains(why), "{line}: {error}");
        }
        for (element, why) in [
            (r#"{"type":"window"}"#, "no element"),
            (r#"{"type":"text","text":"a","tone":"pink"}"#, "one of"),
            (r#"{"type":"spacer","size":1e999}"#, "from 0"),
            (r#"{"type":"progress","value":1.5,"width":10}"#, "from 0 to 1"),
            (r#"{"type":"button","id":"a","link":"https://x.test","content":"x"}"#, "not both"),
            (r#"{"type":"button","id":"a","content":{"type":"icon","icon":"E930"}}"#, "label"),
            (r#"{"type":"button","id":"a b","content":"x"}"#, "letters"),
            (
                r#"{"type":"button","id":"a","content":{"type":"switch","id":"b","on":true,"label":"b"}}"#,
                "cannot be here",
            ),
            (
                r#"{"type":"row","children":[{"type":"button","id":"a","content":"x"},{"type":"button","id":"a","content":"y"}]}"#,
                "twice",
            ),
        ] {
            let error = refused(element);
            assert!(error.contains(why), "{element}: {error}");
        }
        for link in [
            "file:///C:/x",
            "ms-settings:",
            "javascript:alert(1)",
            "https://",
            "https://a b",
            "cmd /c calc",
            "http://\\\\x",
        ] {
            let button = format!(r#"{{"type":"button","link":{},"content":"x"}}"#, json::string(link));
            assert!(refused(&button).contains("web address"), "{link}");
        }
        let link = r#"{"type":"look","open":{"type":"button","link":"https://x.test","content":"x"}}"#;
        assert!(parse(link, &Permissions::default()).unwrap_err().contains("permission links"));
    }

    #[test]
    fn holds_looks_to_their_limits() {
        let row = |count: usize| format!(r#"{{"type":"row","children":[{}]}}"#, vec!["\"a\""; count].join(","));
        change(&format!(r#"{{"type":"look","open":{}}}"#, row(499)));
        assert!(refused(&row(500)).contains("at most 500"));
        let deep = |depth: usize| format!("{}\"a\"{}", r#"{"type":"card","content":"#.repeat(depth), "}".repeat(depth));
        change(&format!(r#"{{"type":"look","open":{}}}"#, deep(15)));
        assert!(refused(&deep(16)).contains("deep"));
        change(&format!(r#"{{"type":"look","open":"{}"}}"#, "é".repeat(1000)));
        assert!(refused(&format!("\"{}\"", "a".repeat(1001))).contains("1000"));
    }

    #[test]
    fn a_new_look_leaves_what_the_user_typed() {
        let look = |text: &str, on: bool| {
            let line = format!(
                r#"{{"type":"look","open":{{"type":"row","children":[
                {{"type":"input","id":"i","width":90,"label":"I","value":"{text}"}},
                {{"type":"switch","id":"s","on":{on},"label":"S"}}]}}}}"#
            );
            change(&line.replace('\n', " ")).open.flatten().unwrap()
        };
        let mut controls = Controls::default();
        controls.look(Some(&look("", false)));
        assert_eq!(controls.set("i", "true"), Some(Value::Text("true".into())), "a text stays a text");
        assert_eq!(controls.set("s", "true"), Some(Value::On(true)));
        assert_eq!((controls.set("s", "maybe"), controls.set("gone", "x")), (None, None));
        let revision = controls.shown["i"].revision;
        // The same values again: the user's stay.
        controls.look(Some(&look("", false)));
        assert_eq!(controls.shown["i"], Control { value: Value::Text("true".into()), revision });
        // Another one wins, for that control only.
        controls.look(Some(&look("cleared", false)));
        assert_eq!(controls.shown["i"].value, Value::Text("cleared".into()));
        assert!(controls.shown["i"].revision > revision);
        assert_eq!(controls.shown["s"].value, Value::On(true));
        // A control that went and came back starts over.
        controls.look(None);
        assert!(controls.shown.is_empty());
        controls.look(Some(&look("cleared", false)));
        assert_eq!(controls.shown["s"].value, Value::On(false));
    }

    #[test]
    fn reads_what_the_user_did() {
        let sent = |what: &str, arg: Option<&str>| {
            let name = control("my.bit", what, "a.b");
            let (bit, name) = name.strip_prefix("bit.").unwrap().rsplit_once('.').unwrap();
            assert_eq!(bit, "my.bit");
            input(name, arg)
        };
        assert_eq!(sent("press", None), Ok(Input::Press("a.b".into())));
        assert_eq!(sent("set", Some("two  words ")), Ok(Input::Set("a.b".into(), "two  words ".into())));
        assert_eq!(sent("set", Some("")), Ok(Input::Set("a.b".into(), String::new())));
        assert_eq!(sent("submit", Some("x")), Ok(Input::Submit("a.b".into(), "x".into())));
        assert_eq!(input("mod_wheel", Some("-2")), Ok(Input::Wheel(-2)));
        assert_eq!(input("refresh", None), Ok(Input::Command("refresh".into(), None)));
        for (name, arg) in [("mod_press", None), ("mod_x:i", Some("i")), ("mod_click", Some("x")), ("mod_x", None)] {
            assert!(input(name, arg).is_err(), "{name}");
        }
    }

    #[test]
    fn writes_messages_a_mod_can_read() {
        let options = options_json(&"a = [1, 2.5, nan]\nb = { c = true, d = 2026-12-24 }\ne = 'x\"y'".parse().unwrap());
        assert_eq!(options, r#"{"a":[1,2.5,null],"b":{"c":true,"d":"2026-12-24"},"e":"x\"y"}"#);
        let hello = hello(&Hello { mochi: "0.2.0", bit: "builds", locale: "en-GB", data: "C:\\d", options: &options });
        let read = json::parse(&hello).unwrap();
        assert_eq!(read.get("type").and_then(Json::as_str), Some("hello"));
        assert_eq!(read.get("options").map(Json::to_string), Some(options));
        assert_eq!(set("i", &Value::Level(0.5)), r#"{"type":"set","id":"i","value":0.5}"#);
        assert_eq!(command("refresh", None), r#"{"type":"command","name":"refresh","argument":null}"#);
        assert_eq!(result("3", Some("no\nway")), r#"{"type":"result","request":3,"error":"no\nway"}"#);
        assert_eq!(opened(false), r#"{"type":"closed"}"#);
    }
}
