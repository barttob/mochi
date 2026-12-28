//! mochi.toml: every option with its default, and errors that name the line that is wrong.
//!
//! Options left out keep their default. Bit options (`[bit.<id>]`) are kept as tables here and checked by the Bit
//! they belong to, which reports errors through `ConfigError::at`.

use std::collections::BTreeMap;
use std::fmt;

use serde::Deserialize;
use toml::Spanned;

/// A problem in mochi.toml. `line` is 1-based; 0 when the problem has no single line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigError {
    pub line: usize,
    pub message: String,
}

impl ConfigError {
    /// An error about the value at byte `offset` of `text`.
    pub fn at(text: &str, offset: usize, message: impl Into<String>) -> Self {
        Self { line: line_of(text, offset), message: message.into() }
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            0 => write!(f, "mochi.toml: {}", self.message),
            line => write!(f, "mochi.toml line {line}: {}", self.message),
        }
    }
}

impl std::error::Error for ConfigError {}

/// A TOML reading error in `text` as a `ConfigError` naming its line.
pub(crate) fn toml_error(text: &str, error: toml::de::Error) -> ConfigError {
    ConfigError {
        line: error.span().map_or(0, |span| line_of(text, span.start)),
        message: error.message().trim().to_string(),
    }
}

/// 1-based line of byte `offset`; 0 for values that came from defaults (empty span at 0 of an empty prefix).
pub fn line_of(text: &str, offset: usize) -> usize {
    let offset = offset.min(text.len());
    text[..offset].bytes().filter(|&b| b == b'\n').count() + 1
}

fn spanned<T>(value: T) -> Spanned<T> {
    Spanned::new(0..0, value)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

impl Edge {
    pub fn is_vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Screens {
    #[default]
    All,
    Main,
}

/// What is drawn behind the whole Bar, under the pills.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rail {
    #[default]
    Transparent,
    Solid,
    Glass,
}

/// Whether Bits side by side in a zone have a pill each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pills {
    #[default]
    Separate,
    /// One pill for the zone, with fine dividers.
    Joined,
}

/// What each pill (and popover) is made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Surface {
    Solid,
    #[default]
    Glass,
    Transparent,
}

/// The font Mochi's words are in, and the one its headings are in. Both come with Mochi.
pub const FONT: &str = "Nunito Sans";
pub const HEADING_FONT: &str = "Fredoka";

/// The id a Bar zone uses for the Blob's place; it cannot name a Bit.
pub const BLOB: &str = "blob";

/// How the Blob looks when nothing is open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BlobStyle {
    /// A floating pill in the Bar's gap.
    #[default]
    Pill,
    /// Attached to the screen edge.
    Notch,
    /// Out of sight until the pointer touches the edge, a peek arrives or it is opened.
    Hidden,
}

/// What the Blob is made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BlobSurface {
    /// Black without a border, whatever `[glaze]` says.
    #[default]
    Black,
    /// The colour, glass and border of `[glaze]`.
    Glaze,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BlobConfig {
    pub style: BlobStyle,
    pub surface: BlobSurface,
    /// Screen edge used when the Bar holding the Blob is vertical.
    pub edge: Spanned<Edge>,
    /// Bits shown as tabs when the Blob is open, in order; their activities and peeks show too.
    pub bits: Vec<Spanned<String>>,
    /// What shows at rest: `line`, or the id of a Bit whose Bar look the Blob shows.
    pub rest: Spanned<String>,
    /// Whether the look of the Bit at rest stays, at the right of the activities, while something runs.
    pub keep_rest: bool,
    /// Width at rest, and of the gap the Bar keeps, in DIPs.
    pub width: Spanned<f32>,
    /// Bit ids whose activities win over others, first first; the rest follow by how much each matters.
    pub priority: Vec<Spanned<String>>,
    /// Bit ids whose activities and peeks never show.
    pub mute: Vec<Spanned<String>>,
    /// How long a peek stays, e.g. `"4s"`.
    pub peek: Spanned<String>,
    /// Open when the pointer rests on the Blob, and close when it leaves, unless clicked.
    pub open_on_hover: bool,
}

impl Default for BlobConfig {
    fn default() -> Self {
        Self {
            style: BlobStyle::Pill,
            surface: BlobSurface::Black,
            edge: spanned(Edge::Top),
            bits: ["home", "media", "calendar", "timers", "clipboard", "pocket"]
                .into_iter()
                .map(|id| spanned(id.to_string()))
                .collect(),
            rest: spanned("home".into()),
            keep_rest: false,
            width: spanned(160.0),
            priority: Vec::new(),
            mute: Vec::new(),
            peek: spanned("4s".into()),
            open_on_hover: false,
        }
    }
}

impl BlobConfig {
    /// How long a peek stays, in milliseconds; `Config::parse` has checked the text.
    pub fn peek_ms(&self) -> u32 {
        crate::time::parse_duration(self.peek.get_ref()).map_or(4000, |d| d.as_millis() as u32)
    }

    /// The Bit shown at rest, or None for the line.
    pub fn rest_bit(&self) -> Option<&str> {
        Some(self.rest.get_ref().as_str()).filter(|id| *id != "line")
    }

    /// Every Bit id the Blob uses: its tabs, then the one at rest if it is not a tab.
    pub fn bit_ids(&self) -> impl Iterator<Item = &Spanned<String>> {
        let rest = self.rest_bit().filter(|id| !self.bits.iter().any(|b| b.get_ref() == id)).map(|_| &self.rest);
        self.bits.iter().chain(rest)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BarConfig {
    pub edge: Edge,
    pub screens: Screens,
    pub left: Vec<Spanned<String>>,
    pub centre: Vec<Spanned<String>>,
    pub right: Vec<Spanned<String>>,
    pub rail: Rail,
    pub pills: Pills,
    /// Keep maximised windows out of the Bar's space; false lets them go under it.
    pub reserve: bool,
    /// Height of a horizontal Bar or width of a vertical one, in DIPs.
    pub thickness: Spanned<f32>,
    /// The most the Bits of a horizontal Bar take of its width, in DIPs; zero for all of it. A rail is always full.
    pub max_width: Spanned<f32>,
    /// Space between the screen edge and the Bar, in DIPs.
    pub margin: Spanned<f32>,
    /// Optional corner radius for the Bar rail and its pill groups, in DIPs.
    pub radius: Option<Spanned<f32>>,
}

impl Default for BarConfig {
    fn default() -> Self {
        let ids = |ids: &[&str]| ids.iter().map(|id| spanned(id.to_string())).collect();
        Self {
            edge: Edge::Top,
            screens: Screens::All,
            left: ids(&["launcher", "tasks"]),
            centre: ids(&[BLOB]),
            right: ids(&["tray", "system", "status", "clock"]),
            rail: Rail::Transparent,
            pills: Pills::Separate,
            reserve: true,
            thickness: spanned(36.0),
            max_width: spanned(0.0),
            margin: spanned(0.0),
            radius: None,
        }
    }
}

impl BarConfig {
    /// Every Bit id on this Bar, in zone order, without the Blob's place.
    pub fn bit_ids(&self) -> impl Iterator<Item = &Spanned<String>> {
        self.zone_ids().filter(|id| id.get_ref() != BLOB)
    }

    /// Every id in the zones, the Blob's place included.
    fn zone_ids(&self) -> impl Iterator<Item = &Spanned<String>> {
        self.left.iter().chain(&self.centre).chain(&self.right)
    }

    /// Whether one of the zones holds the Blob.
    pub fn has_blob(&self) -> bool {
        self.zone_ids().any(|id| id.get_ref() == BLOB)
    }
}

/// Where Puff's pop-ups appear.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PuffPosition {
    /// As a peek in the Blob; beside the Bar when the Blob is not on screen or is open.
    #[default]
    Blob,
    /// At the end of the main Bar, on its edge.
    Bar,
    TopLeft,
    Top,
    TopRight,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl PuffPosition {
    pub const NAMES: [&'static str; 8] =
        ["blob", "bar", "top-left", "top", "top-right", "bottom-left", "bottom", "bottom-right"];

    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "blob" => Self::Blob,
            "bar" => Self::Bar,
            "top-left" => Self::TopLeft,
            "top" => Self::Top,
            "top-right" => Self::TopRight,
            "bottom-left" => Self::BottomLeft,
            "bottom" => Self::Bottom,
            "bottom-right" => Self::BottomRight,
            _ => return None,
        })
    }
}

/// Mochi Puff: short pop-ups for volume, brightness, microphone, Caps Lock, battery and devices.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PuffConfig {
    /// What pops up, by `PuffKind` name; empty switches Puff off.
    pub show: Vec<Spanned<String>>,
    /// `blob`, `bar`, or a place on the main screen (`top-right` …).
    pub position: Spanned<String>,
    /// How long a pop-up stays, e.g. `"2s"`.
    pub stay: Spanned<String>,
    /// Keep the volume keys from Windows, so its own volume pop-up stays hidden, and change the volume here.
    pub hide_windows: bool,
}

impl Default for PuffConfig {
    fn default() -> Self {
        Self {
            show: crate::events::PuffKind::ALL.iter().map(|kind| spanned(kind.name().to_string())).collect(),
            position: spanned("blob".into()),
            stay: spanned("2s".into()),
            hide_windows: true,
        }
    }
}

impl PuffConfig {
    /// What pops up; `Config::parse` has checked the names.
    pub fn kinds(&self) -> Vec<crate::events::PuffKind> {
        self.show.iter().filter_map(|name| crate::events::PuffKind::parse(name.get_ref())).collect()
    }

    pub fn position(&self) -> PuffPosition {
        PuffPosition::parse(self.position.get_ref()).unwrap_or_default()
    }

    /// How long a pop-up stays, in milliseconds.
    pub fn stay_ms(&self) -> u32 {
        crate::time::parse_duration(self.stay.get_ref()).map_or(2000, |d| d.as_millis() as u32)
    }
}

/// Mochi Pop, the launcher.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PopConfig {
    /// False switches Pop off: no window, no index, and `pop.open` does nothing.
    pub enabled: bool,
    /// Where files come from: `auto`, `everything`, `windows` or `off`.
    pub files: Spanned<String>,
    /// Bookmarks, history and profiles of the browsers installed.
    pub browsers: bool,
    /// Remember what is picked and rank it higher next time.
    pub learn: bool,
    /// Convert currencies, with rates fetched from the European Central Bank when one is typed.
    pub currency: bool,
    /// Web shortcuts: keyword to address, `{query}` standing for what is typed after the keyword.
    pub web: BTreeMap<String, Spanned<String>>,
    /// The web shortcut offered when a query matches little; empty for none.
    pub search: Spanned<String>,
    /// Snippets: name to text, pasted into the window that was in front.
    pub snippets: BTreeMap<String, Spanned<String>>,
    /// Scripts: keyword to command line, `{args}` standing for what is typed after the keyword.
    pub scripts: BTreeMap<String, Spanned<String>>,
    /// Width of Pop's window, in DIPs.
    pub width: Spanned<f32>,
    /// Results shown at once; more scroll.
    pub rows: Spanned<i64>,
}

/// Pop's web shortcuts when mochi.toml lists none.
pub const POP_WEB: [(&str, &str); 5] = [
    ("ddg", "https://duckduckgo.com/?q={query}"),
    ("g", "https://www.google.com/search?q={query}"),
    ("gh", "https://github.com/search?q={query}"),
    ("w", "https://en.wikipedia.org/w/index.php?search={query}"),
    ("yt", "https://www.youtube.com/results?search_query={query}"),
];

impl Default for PopConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            files: spanned("auto".into()),
            browsers: true,
            learn: true,
            currency: false,
            web: POP_WEB.iter().map(|(key, url)| (key.to_string(), spanned(url.to_string()))).collect(),
            search: spanned("g".into()),
            snippets: BTreeMap::new(),
            scripts: BTreeMap::new(),
            width: spanned(640.0),
            rows: spanned(8),
        }
    }
}

impl PopConfig {
    pub const FILES: [&'static str; 4] = ["auto", "everything", "windows", "off"];

    pub fn files(&self) -> crate::events::PopFiles {
        use crate::events::PopFiles;
        match self.files.get_ref().as_str() {
            "everything" => PopFiles::Everything,
            "windows" => PopFiles::Windows,
            "off" => PopFiles::Off,
            _ => PopFiles::Auto,
        }
    }

    /// Results shown at once; `Config::parse` has checked the range.
    pub fn rows(&self) -> usize {
        (*self.rows.get_ref()).clamp(4, 12) as usize
    }
}

/// Mochi Flip, the window switcher on Alt+Tab.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct FlipConfig {
    /// False leaves Alt+Tab to Windows: no hook, no window, and `flip.open` does nothing.
    pub enabled: bool,
    /// `grid`, `strip`, `list` or `icons`.
    pub layout: Spanned<String>,
    /// How long Alt+Tab is held before Flip shows, e.g. `"100ms"`; a quicker Alt+Tab switches without showing.
    pub delay: Spanned<String>,
    /// Windows of `all` virtual desktops or only the `current` one.
    pub desktops: Spanned<String>,
    /// Windows on `all` screens or only the `current` one (that of the window in front).
    pub screens: Spanned<String>,
}

impl Default for FlipConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            layout: spanned("grid".into()),
            delay: spanned("100ms".into()),
            desktops: spanned("all".into()),
            screens: spanned("all".into()),
        }
    }
}

impl FlipConfig {
    pub const SCOPES: [&'static str; 2] = ["all", "current"];
    /// The longest `delay`.
    pub const MAX_DELAY_MS: u32 = 1000;

    /// `Config::parse` has checked the name.
    pub fn layout(&self) -> crate::flip::Layout {
        crate::flip::Layout::parse(self.layout.get_ref()).unwrap_or_default()
    }

    /// In milliseconds; `Config::parse` has checked the range.
    pub fn delay_ms(&self) -> u32 {
        crate::time::parse_duration(self.delay.get_ref()).map_or(100, |d| d.as_millis() as u32)
    }

    /// What the Flip service lists.
    pub fn settings(&self) -> crate::events::FlipSettings {
        crate::events::FlipSettings {
            all_desktops: self.desktops.get_ref() == "all",
            this_screen: self.screens.get_ref() == "current",
        }
    }
}

/// Where Box shows on a screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BoxPosition {
    #[default]
    Centre,
    TopLeft,
    Top,
    TopRight,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl BoxPosition {
    pub const NAMES: [&'static str; 7] =
        ["centre", "top-left", "top", "top-right", "bottom-left", "bottom", "bottom-right"];

    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "centre" => Self::Centre,
            "top-left" => Self::TopLeft,
            "top" => Self::Top,
            "top-right" => Self::TopRight,
            "bottom-left" => Self::BottomLeft,
            "bottom" => Self::Bottom,
            "bottom-right" => Self::BottomRight,
            _ => return None,
        })
    }
}

/// Mochi Box, the start menu on the Win key.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BoxConfig {
    /// False leaves Win to Windows' Start: no hook, no window, and `box.open` does nothing.
    pub enabled: bool,
    /// Open Box when Win is pressed alone; false leaves Win to Start and Box to `box.open`.
    pub win_key: bool,
    /// Show the files opened last.
    pub recent: bool,
    /// A `BoxPosition` name.
    pub position: Spanned<String>,
    /// The window's size, in DIPs.
    pub width: Spanned<f32>,
    pub height: Spanned<f32>,
}

impl Default for BoxConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            win_key: true,
            recent: true,
            position: spanned("centre".into()),
            width: spanned(720.0),
            height: spanned(560.0),
        }
    }
}

impl BoxConfig {
    /// `Config::parse` has checked the name.
    pub fn position(&self) -> BoxPosition {
        BoxPosition::parse(self.position.get_ref()).unwrap_or_default()
    }

    /// What the Box service does.
    pub fn settings(&self) -> crate::events::BoxSettings {
        crate::events::BoxSettings { win_key: self.win_key, recent: self.recent }
    }
}

/// Mochi Spread, every window at once, on Win+Tab.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SpreadConfig {
    /// False leaves Win+Tab to Windows' Task View: no hook, no window, and `spread.open` does nothing.
    pub enabled: bool,
    /// Open Spread on Win+Tab; false leaves that to Task View and Spread to `spread.open`.
    pub win_tab: bool,
    /// Where the virtual desktops are listed.
    pub edge: Edge,
    /// Windows of `all` virtual desktops or only the `current` one.
    pub desktops: Spanned<String>,
    /// Experimental: drag windows onto a desktop to move them there, through an interface Windows does not document.
    pub move_windows: bool,
}

impl Default for SpreadConfig {
    fn default() -> Self {
        Self { enabled: true, win_tab: true, edge: Edge::Top, desktops: spanned("all".into()), move_windows: false }
    }
}

impl SpreadConfig {
    /// What the Spread service does.
    pub fn settings(&self) -> crate::events::SpreadSettings {
        crate::events::SpreadSettings { win_tab: self.win_tab, all_desktops: self.desktops.get_ref() == "all" }
    }
}

/// Mochi Snap, zones for windows and saved sets of windows.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SnapConfig {
    pub enabled: bool,
    /// Show the zones while a window is dragged with Shift held.
    pub drag: bool,
    /// One of `snap::LAYOUTS` or of `layouts`.
    pub layout: Spanned<String>,
    /// Between zones and around them, in DIPs.
    pub gap: Spanned<f32>,
    /// Layouts for single screens, by number; 1 is the main one.
    pub screens: BTreeMap<String, Spanned<String>>,
    /// Layouts of the user's own: zone name to `x y width height` in percent.
    pub layouts: BTreeMap<String, BTreeMap<String, Spanned<String>>>,
}

impl Default for SnapConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            drag: true,
            layout: spanned("halves".into()),
            gap: spanned(8.0),
            screens: BTreeMap::new(),
            layouts: BTreeMap::new(),
        }
    }
}

impl SnapConfig {
    /// The layout `name`; the user's own win over built-in ones.
    fn zones(&self, name: &str) -> Option<crate::snap::Layout> {
        use crate::snap::{Layout, Zone};
        let Some(own) = self.layouts.get(name) else { return Layout::built_in(name) };
        Some(Layout::own(own.iter().filter_map(|(name, place)| Zone::parse(name, place.get_ref()).ok()).collect()))
    }

    /// What the Snap service does; `Config::parse` has checked the names.
    pub fn settings(&self) -> crate::events::SnapSettings {
        crate::events::SnapSettings {
            drag: self.drag,
            gap: self.gap.get_ref().round() as u16,
            zones: self.zones(self.layout.get_ref()).unwrap_or_default(),
            screens: self
                .screens
                .iter()
                .filter_map(|(screen, layout)| Some((screen.parse().ok()?, self.zones(layout.get_ref())?)))
                .collect(),
        }
    }
}

/// When Mochi Fresh looks for a newer Mochi.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateCheck {
    /// Only when asked (Tune's Check for updates, or `fresh.check`).
    #[default]
    Manual,
    /// Once a day while the shell runs, and at start when a day has passed.
    Daily,
}

/// Mochi Fresh, the updater. Updates are only ever installed after a click.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct FreshConfig {
    pub check: UpdateCheck,
}

/// Per-surface glass and border choices. Missing fields follow the current global Glaze settings.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectOverrides {
    pub blur: Option<Spanned<f32>>,
    pub tint_opacity: Option<Spanned<f32>>,
    pub border_width: Option<Spanned<f32>>,
    pub border_opacity: Option<Spanned<f32>>,
    pub border_colour: Option<Spanned<String>>,
}

impl EffectOverrides {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct GlazeConfig {
    /// `system`, `dark`, `light`, `accent`, `wallpaper`, or `#rrggbb`.
    pub colour: Spanned<String>,
    /// Of switches, sliders and whatever is chosen: `auto` (goes with `colour`) or `#rrggbb`.
    pub accent: Spanned<String>,
    /// The light on panels: `auto` (goes with `colour`), `none` or `#rrggbb`.
    pub glow: Spanned<String>,
    pub surface: Surface,
    /// Extra blur on the Windows host backdrop, in DIPs.
    pub blur: Spanned<f32>,
    /// Strength of the glass colour, in percent.
    pub tint_opacity: Spanned<f32>,
    pub border_width: Spanned<f32>,
    pub border_opacity: Spanned<f32>,
    pub border_colour: Spanned<String>,
    /// Rail effects by Bar name and pill effects by Bit id.
    pub bar: BTreeMap<String, EffectOverrides>,
    pub bit: BTreeMap<String, EffectOverrides>,
    pub blob: EffectOverrides,
    pub pop: EffectOverrides,
    pub puff: EffectOverrides,
    /// Corner radius of pills and popovers, in DIPs.
    pub radius: Spanned<f32>,
    /// Space between pills, in DIPs.
    pub gap: Spanned<f32>,
    pub font: String,
    /// For the names of pages, panels and their parts.
    pub heading_font: String,
    /// Body text size, in DIPs; other sizes scale with it.
    pub font_size: Spanned<f32>,
    /// False switches every animation off, as does Windows' own setting.
    pub motion: bool,
}

impl Default for GlazeConfig {
    fn default() -> Self {
        Self {
            colour: spanned("wallpaper".into()),
            accent: spanned("auto".into()),
            glow: spanned("auto".into()),
            surface: Surface::Glass,
            blur: spanned(18.0),
            tint_opacity: spanned(84.0),
            border_width: spanned(0.0),
            border_opacity: spanned(18.0),
            border_colour: spanned("auto".into()),
            bar: BTreeMap::new(),
            bit: BTreeMap::new(),
            blob: EffectOverrides::default(),
            pop: EffectOverrides::default(),
            puff: EffectOverrides::default(),
            radius: spanned(16.0),
            gap: spanned(6.0),
            font: FONT.into(),
            heading_font: HEADING_FONT.into(),
            font_size: spanned(13.0),
            motion: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    /// The flavour laid under these settings: a built-in one or one of `flavours`; None for `mochi`.
    pub flavour: Option<Spanned<String>>,
    /// Imported flavours by name, as written; read by `Config::flavours`.
    pub flavours: BTreeMap<String, Spanned<toml::Table>>,
    pub bar: BTreeMap<String, BarConfig>,
    /// Options per Bit id; `type` picks the kind when the id is not a kind's own name.
    pub bit: BTreeMap<String, Spanned<toml::Table>>,
    pub blob: BlobConfig,
    pub puff: PuffConfig,
    pub pop: PopConfig,
    pub flip: FlipConfig,
    /// `[box]`; `box` is a Rust keyword.
    #[serde(rename = "box")]
    pub start: BoxConfig,
    pub spread: SpreadConfig,
    pub snap: SnapConfig,
    pub fresh: FreshConfig,
    pub glaze: GlazeConfig,
    /// Command name to shortcut, e.g. `"bar.focus" = "Win+Alt+Z"`; `""` for none.
    pub keys: BTreeMap<String, Spanned<String>>,
    /// Profiles by name, read by `Config::profiles` and laid over by `Config::with_profiles`.
    pub profile: BTreeMap<String, Spanned<toml::Table>>,
}

impl Default for Config {
    fn default() -> Self {
        let mut keys = BTreeMap::new();
        keys.insert("bar.focus".to_string(), spanned("Win+Alt+Z".to_string()));
        keys.insert("blob.open".to_string(), spanned("Win+Alt+O".to_string()));
        keys.insert("pop.open".to_string(), spanned("Alt+Space".to_string()));
        for (command, key) in [("left", "Left"), ("right", "Right"), ("up", "Up"), ("down", "Down")] {
            keys.insert(format!("snap.{command}"), spanned(format!("Win+Ctrl+Alt+{key}")));
        }
        Self {
            flavour: None,
            flavours: BTreeMap::new(),
            bar: BTreeMap::from([("main".to_string(), BarConfig::default())]),
            bit: BTreeMap::new(),
            blob: BlobConfig::default(),
            puff: PuffConfig::default(),
            pop: PopConfig::default(),
            flip: FlipConfig::default(),
            start: BoxConfig::default(),
            spread: SpreadConfig::default(),
            snap: SnapConfig::default(),
            fresh: FreshConfig::default(),
            glaze: GlazeConfig::default(),
            keys,
            profile: BTreeMap::new(),
        }
    }
}

impl Config {
    /// Reads mochi.toml as written and checks every value that does not depend on which Bits exist, the flavours
    /// and the profiles included.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(text).map_err(|error| toml_error(text, error))?;
        config.check(text)?;
        config.check_flavours(text)?;
        config.check_profiles(text)?;
        Ok(config)
    }

    fn check(&self, text: &str) -> Result<(), ConfigError> {
        let range = |value: &Spanned<f32>, name: &str, min: f32, max: f32| {
            let v = *value.get_ref();
            if (min..=max).contains(&v) {
                Ok(())
            } else {
                Err(ConfigError::at(text, value.span().start, format!("{name} must be from {min} to {max}, not {v}")))
            }
        };
        if self.bar.is_empty() {
            return Err(ConfigError { line: 0, message: "at least one [bar.<name>] is needed".into() });
        }
        for bar in self.bar.values() {
            range(&bar.thickness, "thickness", 24.0, 96.0)?;
            if *bar.max_width.get_ref() != 0.0 {
                range(&bar.max_width, "max_width (or 0 for full width)", 320.0, 32768.0)?;
            }
            range(&bar.margin, "margin", 0.0, 48.0)?;
            if let Some(radius) = &bar.radius {
                range(radius, "radius", 0.0, 48.0)?;
            }
        }
        self.check_blob(text)?;
        self.check_puff(text)?;
        self.check_pop(text)?;
        self.check_flip(text)?;
        let start = &self.start;
        if BoxPosition::parse(start.position.get_ref()).is_none() {
            return Err(ConfigError::at(
                text,
                start.position.span().start,
                format!(
                    "position must be one of {}, not \"{}\"",
                    BoxPosition::NAMES.join(", "),
                    start.position.get_ref()
                ),
            ));
        }
        range(&start.width, "width", 480.0, 1200.0)?;
        range(&start.height, "height", 360.0, 1000.0)?;
        range(&self.snap.gap, "gap", 0.0, 64.0)?;
        self.check_windows(text)?;
        let glaze = &self.glaze;
        range(&glaze.radius, "radius", 0.0, 48.0)?;
        range(&glaze.gap, "gap", 0.0, 32.0)?;
        range(&glaze.font_size, "font_size", 9.0, 24.0)?;
        let check_colour = |key: &str, value: &Spanned<String>, named: &[&str]| {
            let colour = value.get_ref();
            if !named.contains(&colour.as_str()) && parse_hex(colour).is_none() {
                return Err(ConfigError::at(
                    text,
                    value.span().start,
                    format!("{key} must be one of {} or #rrggbb, not \"{colour}\"", named.join(", ")),
                ));
            }
            Ok(())
        };
        check_colour("colour", &glaze.colour, &["system", "dark", "light", "accent", "wallpaper"])?;
        check_colour("accent", &glaze.accent, &["auto"])?;
        check_colour("glow", &glaze.glow, &["auto", "none"])?;
        let targets = glaze.bar.values().chain(glaze.bit.values()).chain([&glaze.blob, &glaze.pop, &glaze.puff]);
        let check_effects = |blur, tint, width, opacity, colour| {
            for (value, key, max) in [
                (blur, "blur", 60.0),
                (tint, "tint_opacity", 100.0),
                (width, "border_width", 4.0),
                (opacity, "border_opacity", 100.0),
            ] {
                if let Some(value) = value {
                    range(value, key, 0.0, max)?;
                }
            }
            if let Some(colour) = colour {
                check_colour("border_colour", colour, &["auto", "accent", "white", "black"])?;
            }
            Ok::<_, ConfigError>(())
        };
        check_effects(
            Some(&glaze.blur),
            Some(&glaze.tint_opacity),
            Some(&glaze.border_width),
            Some(&glaze.border_opacity),
            Some(&glaze.border_colour),
        )?;
        for t in targets {
            check_effects(
                t.blur.as_ref(),
                t.tint_opacity.as_ref(),
                t.border_width.as_ref(),
                t.border_opacity.as_ref(),
                t.border_colour.as_ref(),
            )?;
        }
        let mut assigned = std::collections::HashMap::with_capacity(self.keys.len());
        for (command, shortcut) in &self.keys {
            if !crate::command::is_command(command) {
                return Err(ConfigError::at(text, shortcut.span().start, format!("'{command}' is not a command")));
            }
            if shortcut.get_ref().is_empty() {
                continue;
            }
            let key = crate::hotkey::Hotkey::parse(shortcut.get_ref())
                .map_err(|reason| ConfigError::at(text, shortcut.span().start, reason))?;
            if !self.shortcut_active(command) {
                continue;
            }
            let at = shortcut.span().start;
            if let Some((other, previous)) = assigned.insert(key, (command, at)) {
                return Err(ConfigError::at(
                    text,
                    at.max(previous),
                    format!("{key} is assigned to both {other} and {command}; choose a different shortcut"),
                ));
            }
        }
        Ok(())
    }

    /// A disabled surface must not reserve its system-wide shortcuts.
    pub fn shortcut_active(&self, command: &str) -> bool {
        if command.starts_with("pop.") {
            self.pop.enabled
        } else if command.starts_with("flip.") {
            self.flip.enabled
        } else if command.starts_with("box.") {
            self.start.enabled
        } else if command.starts_with("spread.") {
            self.spread.enabled
        } else if command.starts_with("snap.") {
            self.snap.enabled
        } else if command.starts_with("blob.") {
            self.has_blob()
        } else {
            true
        }
    }

    /// Whether some Bar holds the Blob; without one the `[blob]` table is checked but unused.
    pub fn has_blob(&self) -> bool {
        self.bar.values().any(BarConfig::has_blob)
    }

    /// What the Pop service indexes and offers; the Bits on the Bars and in the Blob become `bit.<id>.open`.
    pub fn pop_settings(&self) -> crate::events::PopSettings {
        let pop = &self.pop;
        let pairs = |map: &BTreeMap<String, Spanned<String>>| -> Vec<(String, String)> {
            map.iter().map(|(key, value)| (key.clone(), value.get_ref().clone())).collect()
        };
        let mut bits: Vec<String> = Vec::new();
        let ids = self
            .bar
            .values()
            .flat_map(BarConfig::bit_ids)
            .chain(self.has_blob().then(|| self.blob.bit_ids()).into_iter().flatten());
        for id in ids {
            if !bits.contains(id.get_ref()) {
                bits.push(id.get_ref().clone());
            }
        }
        let kind = |id: &str| match self.bit.get(id).and_then(|table| table.get_ref().get("type")) {
            Some(kind) => kind.as_str() == Some("timers"),
            None => id == "timers",
        };
        let timers = bits.iter().find(|id| kind(id)).cloned();
        crate::events::PopSettings {
            timers,
            files: pop.files(),
            browsers: pop.browsers,
            learn: pop.learn,
            currency: pop.currency,
            web: pairs(&pop.web),
            search: Some(pop.search.get_ref().clone()).filter(|keyword| !keyword.is_empty()),
            snippets: pairs(&pop.snippets),
            scripts: pairs(&pop.scripts),
            bits,
        }
    }

    fn check_pop(&self, text: &str) -> Result<(), ConfigError> {
        let at = |value: &Spanned<String>, message: String| ConfigError::at(text, value.span().start, message);
        let pop = &self.pop;
        if !PopConfig::FILES.contains(&pop.files.get_ref().as_str()) {
            return Err(at(
                &pop.files,
                format!("files must be one of {}, not \"{}\"", PopConfig::FILES.join(", "), pop.files.get_ref()),
            ));
        }
        let keyword_problem = |keyword: &str| -> Option<String> {
            if keyword.is_empty() || keyword.chars().any(char::is_whitespace) {
                Some(format!("\"{keyword}\" must be one word"))
            } else if keyword.starts_with(|c| crate::pop::PREFIXES.iter().any(|(prefix, _, _)| *prefix == c)) {
                Some(format!("\"{keyword}\" starts with one of Pop's prefixes"))
            } else {
                None
            }
        };
        for (keyword, address) in &pop.web {
            if let Some(problem) = keyword_problem(keyword) {
                return Err(at(address, problem));
            }
            let url = address.get_ref();
            if !(url.starts_with("https://") || url.starts_with("http://")) || !url.contains("{query}") {
                return Err(at(address, format!("\"{keyword}\" needs an http:// or https:// address with {{query}}")));
            }
        }
        for (keyword, line) in &pop.scripts {
            if let Some(problem) = keyword_problem(keyword) {
                return Err(at(line, problem));
            }
            if pop.web.contains_key(keyword) {
                return Err(at(line, format!("\"{keyword}\" is already a web shortcut")));
            }
            if line.get_ref().trim().is_empty() {
                return Err(at(line, format!("\"{keyword}\" needs a command line")));
            }
        }
        for (name, snippet) in &pop.snippets {
            if name.trim().is_empty() || snippet.get_ref().is_empty() {
                return Err(at(snippet, "a snippet needs a name and text".into()));
            }
        }
        let search = pop.search.get_ref();
        if !search.is_empty() && !pop.web.contains_key(search) {
            return Err(at(&pop.search, format!("search must be one of the web shortcuts or \"\", not \"{search}\"")));
        }
        let width = *pop.width.get_ref();
        if !(480.0..=960.0).contains(&width) {
            return Err(ConfigError::at(
                text,
                pop.width.span().start,
                format!("width must be from 480 to 960, not {width}"),
            ));
        }
        let rows = *pop.rows.get_ref();
        if !(4..=12).contains(&rows) {
            return Err(ConfigError::at(text, pop.rows.span().start, format!("rows must be from 4 to 12, not {rows}")));
        }
        Ok(())
    }

    fn check_flip(&self, text: &str) -> Result<(), ConfigError> {
        let at = |value: &Spanned<String>, message: String| ConfigError::at(text, value.span().start, message);
        let flip = &self.flip;
        let layout = flip.layout.get_ref();
        if crate::flip::Layout::parse(layout).is_none() {
            let names = crate::flip::Layout::NAMES.join(", ");
            return Err(at(&flip.layout, format!("layout must be one of {names}, not \"{layout}\"")));
        }
        let delay = crate::time::parse_duration(flip.delay.get_ref());
        if !delay.is_some_and(|d| d.as_millis() <= u128::from(FlipConfig::MAX_DELAY_MS)) {
            return Err(at(
                &flip.delay,
                format!("delay must be from \"0ms\" to \"1s\", not \"{}\"", flip.delay.get_ref()),
            ));
        }
        for (value, key) in [(&flip.desktops, "desktops"), (&flip.screens, "screens")] {
            if !FlipConfig::SCOPES.contains(&value.get_ref().as_str()) {
                return Err(at(value, format!("{key} must be all or current, not \"{}\"", value.get_ref())));
            }
        }
        Ok(())
    }

    /// Checks `[spread]` and `[snap]`.
    fn check_windows(&self, text: &str) -> Result<(), ConfigError> {
        let at = |value: &Spanned<String>, message: String| ConfigError::at(text, value.span().start, message);
        let desktops = &self.spread.desktops;
        if !FlipConfig::SCOPES.contains(&desktops.get_ref().as_str()) {
            return Err(at(desktops, format!("desktops must be all or current, not \"{}\"", desktops.get_ref())));
        }
        let snap = &self.snap;
        for (name, zones) in &snap.layouts {
            if zones.is_empty() {
                return Err(ConfigError { line: 0, message: format!("[snap.layouts.{name}] needs at least one zone") });
            }
            for (zone, place) in zones {
                crate::snap::Zone::parse(zone, place.get_ref()).map_err(|problem| at(place, problem))?;
            }
        }
        for layout in std::iter::once(&snap.layout).chain(snap.screens.values()) {
            let name = layout.get_ref();
            if snap.zones(name).is_none() {
                let own = snap.layouts.keys().map(String::as_str);
                let known: Vec<&str> = crate::snap::LAYOUTS.into_iter().chain(own).collect();
                return Err(at(layout, format!("layout must be one of {}, not \"{name}\"", known.join(", "))));
            }
        }
        for (screen, layout) in &snap.screens {
            if !screen.parse().is_ok_and(|number: u8| (1..=16).contains(&number)) {
                return Err(at(layout, format!("\"{screen}\" must be a screen's number, from 1 (the main one) to 16")));
            }
        }
        Ok(())
    }

    fn check_puff(&self, text: &str) -> Result<(), ConfigError> {
        let at = |value: &Spanned<String>, message: String| ConfigError::at(text, value.span().start, message);
        let puff = &self.puff;
        for (i, name) in puff.show.iter().enumerate() {
            if crate::events::PuffKind::parse(name.get_ref()).is_none() {
                let names: Vec<&str> = crate::events::PuffKind::ALL.iter().map(|k| k.name()).collect();
                return Err(at(name, format!("\"{}\" is not one of {}", name.get_ref(), names.join(", "))));
            }
            if puff.show[..i].iter().any(|other| other.get_ref() == name.get_ref()) {
                return Err(at(name, format!("\"{}\" is listed twice", name.get_ref())));
            }
        }
        if PuffPosition::parse(puff.position.get_ref()).is_none() {
            return Err(at(
                &puff.position,
                format!(
                    "position must be one of {}, not \"{}\"",
                    PuffPosition::NAMES.join(", "),
                    puff.position.get_ref()
                ),
            ));
        }
        let stay = crate::time::parse_duration(puff.stay.get_ref());
        if !stay.is_some_and(|d| (500..=10_000).contains(&d.as_millis())) {
            return Err(at(
                &puff.stay,
                format!("stay must be from \"500ms\" to \"10s\", not \"{}\"", puff.stay.get_ref()),
            ));
        }
        Ok(())
    }

    fn check_blob(&self, text: &str) -> Result<(), ConfigError> {
        let at = |value: &Spanned<String>, message: String| ConfigError::at(text, value.span().start, message);
        let mut placed = 0;
        for bar in self.bar.values() {
            for id in bar.zone_ids().filter(|id| id.get_ref() == BLOB) {
                placed += 1;
                if placed > 1 {
                    return Err(at(id, "the Blob can be on only one Bar, once".into()));
                }
            }
        }
        if let Some(table) = self.bit.get(BLOB) {
            return Err(ConfigError::at(
                text,
                table.span().start,
                "\"blob\" is the Blob's place on a Bar; give this Bit another id".to_string(),
            ));
        }
        let blob = &self.blob;
        if blob.edge.get_ref().is_vertical() {
            return Err(ConfigError::at(text, blob.edge.span().start, "[blob] edge must be top or bottom"));
        }
        let width = *blob.width.get_ref();
        if !(60.0..=400.0).contains(&width) {
            return Err(ConfigError::at(
                text,
                blob.width.span().start,
                format!("width must be from 60 to 400, not {width}"),
            ));
        }
        let peek = crate::time::parse_duration(blob.peek.get_ref());
        if !peek.is_some_and(|d| (1..=60).contains(&d.as_secs())) {
            return Err(at(
                &blob.peek,
                format!("peek must be from \"1s\" to \"60s\", not \"{}\"", blob.peek.get_ref()),
            ));
        }
        if blob.bits.is_empty() {
            return Err(ConfigError { line: 0, message: "[blob] bits needs at least one Bit".into() });
        }
        for (i, id) in blob.bits.iter().enumerate() {
            if blob.bits[..i].iter().any(|other| other.get_ref() == id.get_ref()) {
                return Err(at(id, format!("\"{}\" is already a tab", id.get_ref())));
            }
        }
        for id in blob.priority.iter().chain(&blob.mute) {
            if !blob.bits.iter().any(|tab| tab.get_ref() == id.get_ref()) {
                return Err(at(id, format!("\"{}\" is not one of the Blob's bits", id.get_ref())));
            }
        }
        Ok(())
    }
}

/// `#rrggbb` as red, green, blue.
pub fn parse_hex(text: &str) -> Option<[u8; 3]> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

/// The file `config.open` writes when there is none yet: every option at its default, commented out.
pub const TEMPLATE: &str = r##"# mochi.toml: Mochi Shell settings. Saved changes apply at once.
# Lines starting with # are off: remove the # to use one, and the # before its [table] too.
# Every option is here with its default, or an example where it has none. Sizes are DIPs (pixels at 100% scale),
# lengths of time are like "500ms", "30s", "5m" or "2h". Tune (`mochi tune`) changes all of this with buttons too.
# More about each option: https://github.com/barttob/mochi/blob/main/docs/config.md

# flavour = "mochi"             # mochi | matcha | sakura | kuro | yuzu | an imported one; your settings go over it

# Bits for left, centre and right:
#   window  clock  system  power  status  tasks  tray  pings  launcher  desktops  workspaces  keyboard  snap  ai
#   media  calendar  weather  todo  notes  timers  world  clipboard  pocket  capture  wallpapers  mirror
#   (these are also the Blob's tabs; so is home, only there)
#   and "blob", the Blob's place, in one zone. Add your own with type = "custom" (end of this file).
# [bar.main]
# edge = "top"                  # top | bottom | left | right
# screens = "all"               # all | main
# left = ["launcher", "tasks"]  # Bit ids, in order (see the list above)
# centre = ["blob"]             # "blob" enables the Blob; any zone of one Bar
# right = ["tray", "system", "status", "clock"]
# rail = "transparent"          # behind the whole Bar: transparent | solid | glass
# pills = "separate"            # separate | joined: a pill for each Bit, or one for all Bits of a zone
# reserve = true                # keep maximised windows out of the Bar's space
# thickness = 36                # height on top/bottom, width on left/right (24 to 96 DIPs)
# max_width = 0                 # top/bottom: 0 for full width, or 320 to 32768 to keep the Bits in the middle
# margin = 0                    # 0 to 48, between the Bar and the screen edge
# radius = 12                   # 0 to 48: corners of this Bar only; left out, as [glaze] radius
# [bar.second]                  # more Bars, each with a name of its own and the same options. Once any [bar.…] is
# edge = "bottom"               #   on, only those written are there: turn on [bar.main] too
# left = []
# centre = ["clock"]
# right = []

# [blob]
# style = "pill"                # pill | notch | hidden
# surface = "black"             # black | glaze: plain black, or the colour, glass and border of [glaze]
# edge = "top"                  # top | bottom when the Bar is on the left or right
# bits = ["home", "media", "calendar", "timers", "clipboard", "pocket"]   # tabs, in order; their activities and peeks show too
# rest = "home"                 # a Bit id, shown at rest (home: the date and time) | line
# keep_rest = false             # true keeps it at the right of a song or whatever else runs, where it fits
# width = 160                   # 60 to 400: at rest, and the gap the Bar keeps
# priority = []                 # Bit ids whose activities win, first first
# mute = []                     # Bit ids whose activities and peeks never show
# peek = "4s"                   # 1s to 60s: how long a peek stays
# open_on_hover = false         # true opens the Blob when the pointer rests on it

# [puff]
# show = ["volume", "microphone", "brightness", "caps_lock", "battery", "devices"]   # [] switches Puff off
# position = "blob"             # blob | bar | top-left | top | top-right | bottom-left | bottom | bottom-right
# stay = "2s"                   # 500ms to 10s
# hide_windows = true           # take the volume keys, so Windows' own volume pop-up stays hidden

# [pop]                         # the launcher, on the pop.open shortcut (Alt+Space)
# enabled = true
# files = "auto"                # auto (Everything when it runs, else Windows' index) | everything | windows | off
# browsers = true               # bookmarks, history and profiles of the browsers installed
# learn = true                  # rank what you pick higher next time
# currency = false              # true converts money (`100 eur in pln`): asks the European Central Bank for its rates
# search = "g"                  # the web shortcut offered when little matches; "" for none
# width = 640                   # 480 to 960
# rows = 8                      # 4 to 12 results shown at once
# [pop.web]                     # keyword = address; `gh mochi` searches for mochi. Turning this on replaces the defaults below
# ddg = "https://duckduckgo.com/?q={query}"
# g = "https://www.google.com/search?q={query}"
# gh = "https://github.com/search?q={query}"
# w = "https://en.wikipedia.org/w/index.php?search={query}"
# yt = "https://www.youtube.com/results?search_query={query}"
# [pop.snippets]                # name = text, pasted into the window in front
# regards = "Kind regards, Ana"
# [pop.scripts]                 # keyword = command line; {args} is what you type after the keyword
# deploy = "pwsh -File C:\\tools\\deploy.ps1 {args}"

# [flip]                        # the window switcher on Alt+Tab (Ctrl+Alt+Tab stays open)
# enabled = true                # false leaves Alt+Tab to Windows
# layout = "grid"               # grid | strip | list | icons
# delay = "100ms"               # 0ms to 1s; a quicker Alt+Tab switches without showing Flip
# desktops = "all"              # all | current: windows of every virtual desktop, or only this one
# screens = "all"               # all | current: windows on every screen, or only the one in front

# [box]                         # the start menu, on the Win key
# enabled = true                # false leaves Win to Windows' Start
# win_key = true                # false: only the box.open shortcut and the launcher Bit open it
# recent = true                 # the files opened last
# position = "centre"           # centre | top-left | top | top-right | bottom-left | bottom | bottom-right
# width = 720                   # 480 to 1200
# height = 560                  # 360 to 1000

# [spread]                      # every window at once, on Win+Tab
# enabled = true                # false leaves Win+Tab to Windows' Task View
# win_tab = true                # false: only the spread.open command and the Desktops Bit open it
# edge = "top"                  # top | bottom | left | right: where the virtual desktops are
# desktops = "all"              # all | current: windows of every virtual desktop, or only this one
# move_windows = false          # experimental: drag a window onto a desktop to move it there

# [snap]                        # zones for windows, and saved sets of windows
# enabled = true
# drag = true                   # hold Shift while dragging a window to see the zones
# layout = "halves"             # halves | thirds | quarters | focus | main | one of your own below
#                               # an upright screen is divided from top to bottom, but for your own
# gap = 8                       # 0 to 64
# [snap.screens]                # screen = layout, where it is not the one above; 1 is the main screen (up to 16)
# 2 = "thirds"
# [snap.layouts.coding]         # zone name = "x y width height", in percent of the screen
# editor = "0 0 65 100"
# terminal = "65 0 35 100"

# [fresh]
# check = "manual"              # manual | daily: look for a newer Mochi on GitHub once a day

# [glaze]
# colour = "wallpaper"          # wallpaper | accent | system | dark | light | "#rrggbb"
# accent = "auto"               # auto (goes with colour) | "#rrggbb": switches, sliders and whatever is chosen
# glow = "auto"                 # auto (goes with colour) | none | "#rrggbb": the light on panels
# surface = "glass"             # glass | solid | transparent
# blur = 18                     # 0 to 60 DIPs of extra blur over Windows' backdrop
# tint_opacity = 84             # 0 to 100 percent; 100 is opaque
# border_width = 0              # 0 to 4 DIPs; 0 hides borders
# border_opacity = 18           # 0 to 100 percent
# border_colour = "auto"        # auto | accent | white | black | "#rrggbb"
# radius = 16                   # 0 to 48
# gap = 6                       # 0 to 32, between pills
# font = "Nunito Sans"          # comes with Mochi; or any installed font
# heading_font = "Fredoka"      # for headings; comes with Mochi, or any installed font
# font_size = 13                # 9 to 24
# motion = true                 # false switches animations off

# Effects of one part only: any of these five in any of these tables. Those left out follow [glaze].
# [glaze.bar.main]              # behind [bar.main]; set rail = "glass" there to see its blur
# blur = 32                     # 0 to 60
# tint_opacity = 60             # 0 to 100
# border_width = 1              # 0 to 4
# border_opacity = 25           # 0 to 100
# border_colour = "accent"      # auto | accent | white | black | "#rrggbb"
# [glaze.bit.clock]             # the pill of any Bit on a Bar, your own too
# border_width = 0
# [glaze.blob]                  # needs [blob] surface = "glaze"
# blur = 24
# [glaze.pop]
# tint_opacity = 90
# [glaze.puff]
# border_width = 1

# [keys]                        # replaces every default shortcut: turn on the lines you want to keep too
# "bar.focus" = "Win+Alt+Z"
# "blob.open" = "Win+Alt+O"
# "pop.open" = "Alt+Space"
# "snap.left" = "Win+Ctrl+Alt+Left"
# "snap.right" = "Win+Ctrl+Alt+Right"
# "snap.up" = "Win+Ctrl+Alt+Up"
# "snap.down" = "Win+Ctrl+Alt+Down"
# "media.play_pause" = "Ctrl+Alt+P"   # any command: `mochi commands` lists them all
# "bit.clock.open" = "Win+Alt+C"       # or one of a Bit in use
# "power.lock" = ""             # "" for no shortcut

# A profile changes some settings while all its conditions hold (later profiles win):
# [profile.laptop]
# screens = 1                   # exactly this many screens
# time = "09:00-17:00"          # may cross midnight
# apps = ["code", "Teams.exe"]  # one of these apps in front
# [profile.laptop.bar.main]     # then any table of this file but [fresh]: [bar.*], [blob], [glaze], [keys], [bit.*] …
# edge = "bottom"
# [profile.desk]
# screens = 2
# windows = "Work"              # windows saved with the snap Bit go in place as it starts; not with `apps`

# A look of your own, for `flavour` above. Tune imports and exports them as files:
# [flavours.night]
# description = "Dark and quiet"
# [flavours.night.glaze]        # also bar (under every Bar), blob, puff, pop, bit and keys (which only adds shortcuts)
# colour = "dark"

# Options of a Bit: its id after "bit.". Every Bit also takes these, for what clicks on it do instead of its own:
# a command, a link, a settings page or a command line.
# [bit.power]
# on_click = "bit.power.open"
# on_right_click = "ms-settings:powersleep"
# on_middle_click = "power.lock"
# on_wheel_up = "https://example.com"
# on_wheel_down = "notepad"
# window, tray, todo, pocket, power, desktops, workspaces, keyboard, snap and home have no options besides.

# [bit.ai]                      # add "ai" to a Bar zone; open it to sign in or turn on Auto refresh
# period = "5h"                 # 5h | week

# [bit.clock]
# format = "HH:mm  ddd d MMM"   # Windows' letters: H or h, mm, ss, tt, d to dddd, M to MMMM, yyyy; text in single
#                               # quotes. Left out, as Windows writes the time and date

# [bit.media]
# bars = true                   # bars that move beside what plays
# lyrics = false                # true sends artist, title, album and length to lrclib.net

# [bit.calendar]
# links = []                    # ICS feeds: https:// or webcal:// addresses, fetched every `every`
# every = "15m"

# [bit.weather]                 # add "weather" to a Bar zone or to the Blob's bits
# place = ""                    # a city ("Springfield, Illinois") or "50.06, 19.94"; asks open-meteo.com once set
# units = "celsius"             # celsius | fahrenheit
# every = "30m"                 # at least 10m

# [bit.world]                   # add "world" to a Bar zone or to the Blob's bits
# places = ["London", "New York", "Tokyo"]   # or { name = "Ana", zone = "Lisbon" }

# [bit.notes]                   # add "notes" to a Bar zone or to the Blob's bits
# folder = 'C:\Users\Ana\Notes' # .md and .txt files, such as an Obsidian vault; left out, Mochi keeps them itself

# [bit.capture]                 # screenshots; add "capture" to a Bar zone or to the Blob's bits
# folder = 'D:\Screenshots'     # left out, Windows' own Screenshots folder
# copy = true                   # put each picture on the clipboard too

# [bit.wallpapers]              # add "wallpapers" to a Bar zone or to the Blob's bits
# folder = 'D:\Wallpapers'      # and the folders in it; left out, the pictures that come with Windows
# every = "24h"                 # a new one this often, at least 1m; left out, only when you ask
# shuffle = false               # true picks any, false goes by name

# [bit.mirror]                  # add "mirror" to a Bar zone or to the Blob's bits; the camera is on while it is open
# camera = "Logitech"           # part of the camera's name; left out, the first one
# flip = true                   # false shows you as others see you

# [bit.timers]
# focus = "25m"                 # each 1m to 4h
# short_break = "5m"
# long_break = "15m"
# rounds = 4                    # focus sessions before a long break, 1 to 12

# [bit.clipboard]
# keep = 50                     # 1 to 500 entries, not counting pinned ones
# secrets = "skip"              # skip | encrypt: what password managers copy
# save = false                  # keep the history between runs, encrypted for you

# [bit.pings]                   # Windows' notifications, by app, with history and quiet times
# keep = 100                    # 1 to 500 past notifications kept as history
# save = false                  # keep the history between runs, encrypted for you
# quiet_hours = "22:00-07:00"   # no peeks then; also none in focus sessions and fullscreen apps
# quiet_in_focus = true
# quiet_in_fullscreen = true

# [bit.status]                  # the Panel: quick settings
# tiles = ["wifi", "bluetooth", "vpn", "hotspot", "airplane", "night_light", "dark", "projection", "power_mode", "keep_awake"]
# sliders = ["volume", "microphone", "brightness"]
# custom = [{ name = "Work VPN", glyph = "shield", on = "rasdial Work", off = "rasdial Work /disconnect", check = "pwsh -File vpn-on.ps1", every = "30s" }]
#                               # tiles of your own, none by default. `on` runs on a click, `off` on the next, `check` says
#                               # whether it is on (its first line: on, true, 1 …) every `every`; only name and on are needed.
#                               # glyph: bolt, shield, globe, lock, home, terminal, code, cloud, sync, link, eye, bulb,
#                               # music, bell, flag, star, coffee, power

# [bit.tasks]
# numbers = true                # Win+1 … Win+0 bring up (or start) the first ten apps
# progress = true               # badges and progress from apps, by posing as the taskbar
# labels = false                # true shows each running app's window title beside its icon

# [bit.workspaces]              # add "workspaces" to a Bar zone; needs Mochi Tiles
# slots = 5                     # 1 to 9: numbers that are always there, as dots while empty

# [bit.system]
# every = "2s"                  # at least 500ms
# show = ["cpu", "memory"]      # any of cpu, memory, network, gpu, temperature (the graphics card's), disk

# [bit.launcher]                # add "launcher" to a Bar zone
# opens = "pop"                 # pop | box (the start menu)
# text = "Search"               # words beside the icon; none by default
# query = ">"                   # what Pop starts with, e.g. ">" commands or "/" files; none by default

# A Bit of your own: any name after "bit.", then put that name in a Bar zone or in the Blob's bits.
# type is custom, or one of Mochi's own Bits to have it twice with other options.
# [bit.vpn]
# type = "custom"
# source = "pwsh -File vpn-status.ps1"   # a command whose output it shows, or instead:
#   file = "C:\\builds\\status.txt"      # a file, or
#   url = "https://example.com/status"   # a web address (online)
# every = "30s"                 # how often, at least 1s; left out, only once
# text = "{output}"             # {output}, {line1}, {line2} … or a field of JSON output, such as {name}
# icon = "E705"                 # a Segoe Fluent Icons code or any character
# tooltip = "{output}"
# details = false               # true: a click lists every line; else a click runs it again
# title = "VPN"                 # its tab's name in the Blob
# live = false                  # true shows it in the Blob while there is some text
# peek = false                  # true pops up in the Blob when the text changes

# A Mod: a Bit from a program in %APPDATA%\MochiShell\mods. It runs only once you have switched it on in Tune.
# [bit.builds]
# type = "mod"
# mod = "builds"                # the name of its folder
# options = { repository = "barttob/mochi" }   # the Mod's own options; its description says which
"##;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_file_is_the_default() {
        assert_eq!(Config::parse("").unwrap(), Config::default());
        assert_eq!(Config::parse(TEMPLATE).unwrap(), Config::default());
    }

    #[test]
    fn reads_the_project_description_example() {
        let text = r#"
[bar.main]
edge = "bottom"
left = ["launcher", "tasks", "window"]
right = ["vpn", "clock"]
[bit.vpn]
type = "custom"
source = "pwsh -File vpn-status.ps1"
[glaze]
colour = "wallpaper"
surface = "glass"
radius = 14
[keys]
"bar.focus" = "Alt+Shift+B"
"#;
        let config = Config::parse(text).unwrap();
        let bar = &config.bar["main"];
        assert_eq!(bar.edge, Edge::Bottom);
        assert_eq!(bar.right.iter().map(|s| s.get_ref().as_str()).collect::<Vec<_>>(), ["vpn", "clock"]);
        assert_eq!(bar.centre, BarConfig::default().centre, "left-out options keep their default");
        assert_eq!(*config.glaze.radius.get_ref(), 14.0);
        assert_eq!(config.bit["vpn"].get_ref()["type"].as_str(), Some("custom"));
        assert_eq!(line_of(text, config.bit["vpn"].span().start), 6);
        assert!(!config.keys.contains_key("other"));
    }

    #[test]
    fn errors_name_the_line() {
        let cases = [
            ("[bar.main]\nedge = \"middle\"\n", 2, "middle"),
            ("[glaze]\nradius = 14\nshadow = true\n", 3, "shadow"),
            ("[bar.main]\nthickness = 400\n", 2, "thickness must be from 24 to 96"),
            ("[bar.main]\nmax_width = 100\n", 2, "max_width"),
            ("[bar.main]\nradius = 49\n", 2, "radius must be from 0 to 48"),
            ("[glaze]\n\ncolour = \"pink\"\n", 3, "colour must be one of"),
            ("[glaze]\naccent = 'none'", 2, "accent must be one of auto or #rrggbb"),
            ("[glaze]\nglow = '#12345'", 2, "glow must be one of auto, none or #rrggbb"),
            ("[glaze]\nblur = 61", 2, "blur must be"),
            ("[glaze]\ntint_opacity = -1", 2, "tint_opacity must be"),
            ("[glaze]\nborder_width = 5", 2, "border_width must be"),
            ("[glaze]\nborder_opacity = 101", 2, "border_opacity must be"),
            ("[glaze]\nborder_colour = '#123'", 2, "border_colour must be"),
            ("[glaze.bar.main]\nblur = -1", 2, "blur must be"),
            ("[glaze.bit.clock]\nborder_colour = 'green'", 2, "border_colour must be"),
            ("[glaze.pop]\nborder_width = 5", 2, "border_width must be"),
            ("[glaze.puff]\ntint_opacity = 101", 2, "tint_opacity must be"),
            ("[glaze.blob]\nborder_opacity = -1", 2, "border_opacity must be"),
            ("[keys]\n\"bar.focus\" = \"Win+Nope\"\n", 2, "not a key name"),
            (
                "[keys]\n\"pop.open\" = \"Alt+Win+Z\"\n\"bar.focus\" = \"Windows + Alt + z\"\n",
                3,
                "both bar.focus and pop.open",
            ),
            ("[keys]\n\"bar.dance\" = \"Win+D\"\n", 2, "not a command"),
            ("[keys]\n\"bar.dance\" = \"\"\n", 2, "not a command"),
            ("flavour = \"sakura2\"\n", 1, "no such flavour"),
            ("[glaze\n", 1, ""),
        ];
        for (text, line, words) in cases {
            let error = Config::parse(text).unwrap_err();
            assert_eq!(error.line, line, "{text:?}: {error}");
            assert!(error.message.contains(words), "{text:?}: {error}");
        }
    }

    #[test]
    fn disabled_surfaces_release_their_shortcuts() {
        let config = Config::parse(
            "[pop]\nenabled = false\n[bar.main]\ncentre = []\n[keys]\n\"pop.open\" = \"Alt+Space\"\n\"blob.open\" = \"Alt+Space\"\n\"tune.open\" = \"Alt+Space\"",
        )
        .unwrap();
        assert!(!config.shortcut_active("pop.open"));
        assert!(!config.shortcut_active("blob.open"));
        assert!(config.shortcut_active("tune.open"));
    }

    #[test]
    fn blob_options() {
        let config = Config::parse(
            "[bar.main]\ncentre = []\nright = [\"blob\"]\n[blob]\nstyle = \"notch\"\nsurface = \"glaze\"\nbits = [\"clock\", \"media\"]\nrest = \"clock\"\nkeep_rest = true\npriority = [\"media\"]\npeek = \"1500ms\"\n",
        )
        .unwrap();
        assert!(config.has_blob());
        assert_eq!((config.blob.style, config.blob.surface), (BlobStyle::Notch, BlobSurface::Glaze));
        assert_eq!(Config::default().blob.surface, BlobSurface::Black);
        assert_eq!(config.blob.peek_ms(), 1500);
        assert_eq!(config.blob.rest_bit(), Some("clock"));
        assert!(config.blob.keep_rest && !Config::default().blob.keep_rest);
        assert_eq!(config.blob.bit_ids().map(|id| id.get_ref().as_str()).collect::<Vec<_>>(), ["clock", "media"]);
        assert!(!config.bar["main"].bit_ids().any(|id| id.get_ref() == BLOB), "the Blob's place is not a Bit");

        let rest = Config::parse("[blob]\nrest = \"system\"\n").unwrap();
        assert_eq!(
            rest.blob.bit_ids().map(|id| id.get_ref().as_str()).collect::<Vec<_>>(),
            ["home", "media", "calendar", "timers", "clipboard", "pocket", "system"]
        );
        assert!(!Config::parse("[bar.main]\ncentre = []\n").unwrap().has_blob());
    }

    #[test]
    fn side_bars_can_host_a_horizontal_blob() {
        for side in ["left", "right"] {
            let text = format!("[bar.main]\nedge = \"{side}\"\n[blob]\nstyle = \"notch\"\n");
            let config = Config::parse(&text).unwrap();
            assert!(config.has_blob());
            assert_eq!(*config.blob.edge.get_ref(), Edge::Top);
            let bottom = Config::parse(&(text + "edge = \"bottom\"\n")).unwrap();
            assert_eq!(*bottom.blob.edge.get_ref(), Edge::Bottom);
            assert!(bottom.shortcut_active("blob.open"));
        }
    }

    #[test]
    fn fresh_options() {
        assert_eq!(Config::default().fresh.check, UpdateCheck::Manual);
        assert_eq!(Config::parse("[fresh]\ncheck = \"daily\"\n").unwrap().fresh.check, UpdateCheck::Daily);
        let error = Config::parse("\n[fresh]\ncheck = \"hourly\"\n").unwrap_err();
        assert_eq!(error.line, 3);
    }

    #[test]
    fn puff_options() {
        use crate::events::PuffKind;
        let config = Config::default();
        assert_eq!(config.puff.kinds(), PuffKind::ALL);
        assert_eq!(
            (config.puff.position(), config.puff.stay_ms(), config.puff.hide_windows),
            (PuffPosition::Blob, 2000, true)
        );
        let config = Config::parse(
            "[puff]\nshow = [\"caps_lock\", \"volume\"]\nposition = \"bottom-right\"\nstay = \"1500ms\"\nhide_windows = false\n",
        )
        .unwrap();
        assert_eq!(config.puff.kinds(), [PuffKind::CapsLock, PuffKind::Volume]);
        assert_eq!((config.puff.position(), config.puff.stay_ms()), (PuffPosition::BottomRight, 1500));
        assert!(!config.puff.hide_windows);
        assert!(Config::parse("[puff]\nshow = []\n").unwrap().puff.kinds().is_empty());
        for (text, line, message) in [
            ("[puff]\nshow = [\"volume\", \"fan\"]\n", 2, "\"fan\" is not one of"),
            ("[puff]\nshow = [\"volume\", \"volume\"]\n", 2, "listed twice"),
            ("\n[puff]\nposition = \"middle\"\n", 3, "position must be one of"),
            ("[puff]\nstay = \"20s\"\n", 2, "stay must be from"),
            ("[puff]\nloud = true\n", 2, "unknown field"),
        ] {
            let error = Config::parse(text).unwrap_err();
            assert_eq!(error.line, line, "{text}");
            assert!(error.message.contains(message), "{text}: {}", error.message);
        }
        for name in PuffPosition::NAMES {
            assert!(PuffPosition::parse(name).is_some());
        }
    }

    #[test]
    fn blob_errors_name_the_line() {
        let cases = [
            ("[blob]\nedge = \"left\"\n", 2, "edge must be top or bottom"),
            ("[blob]\nedge = \"right\"\n", 2, "edge must be top or bottom"),
            ("[bar.a]\n[bar.b]\nleft = [\"blob\"]\n", 3, "only one Bar"),
            ("[bit.blob]\ntype = \"clock\"\n", 1, "the Blob's place"),
            ("[blob]\nwidth = 20\n", 2, "width must be from 60"),
            ("[blob]\npeek = \"2h\"\n", 2, "peek must be from"),
            ("[blob]\nbits = []\n", 0, "at least one"),
            ("[blob]\nbits = [\"clock\",\n\"clock\"]\n", 3, "already a tab"),
            ("[blob]\nmute = [\"system\"]\n", 2, "not one of the Blob's bits"),
            ("[blob]\nstyle = \"bubble\"\n", 2, "bubble"),
            ("[blob]\nsurface = \"glass\"\n", 2, "glass"),
        ];
        for (text, line, words) in cases {
            let error = Config::parse(text).unwrap_err();
            if line > 0 {
                assert_eq!(error.line, line, "{text:?}: {error}");
            }
            assert!(error.message.contains(words), "{text:?}: {error}");
        }
    }

    #[test]
    fn pop_options() {
        use crate::events::PopFiles;
        let config = Config::default();
        assert!(config.pop.enabled);
        assert!(!config.pop_settings().currency, "nothing goes online by itself");
        let settings = config.pop_settings();
        assert_eq!(settings.files, PopFiles::Auto);
        assert_eq!(settings.search.as_deref(), Some("g"));
        assert_eq!(settings.web.len(), POP_WEB.len());
        assert_eq!(
            settings.bits,
            [
                "launcher",
                "tasks",
                "tray",
                "system",
                "status",
                "clock",
                "home",
                "media",
                "calendar",
                "timers",
                "clipboard",
                "pocket"
            ]
        );
        assert_eq!(config.keys["pop.open"].get_ref(), "Alt+Space");
        assert_eq!(settings.timers.as_deref(), Some("timers"));
        let timers = |text: &str| Config::parse(text).unwrap().pop_settings().timers;
        assert_eq!(timers("[blob]\nbits = [\"egg\"]\n[bit.egg]\ntype = \"timers\"\n").as_deref(), Some("egg"));
        assert_eq!(timers("[blob]\nbits = [\"media\"]\n"), None, "no Timers Bit in use");

        let config = Config::parse(concat!(
            "[pop]\nfiles = \"windows\"\nsearch = \"\"\nrows = 5\n",
            "[pop.web]\nmdn = \"https://developer.mozilla.org/search?q={query}\"\n",
            "[pop.snippets]\nsig = \"Best regards\"\n",
            "[pop.scripts]\ndeploy = \"pwsh -File deploy.ps1 {args}\"\n",
        ))
        .unwrap();
        let settings = config.pop_settings();
        assert_eq!(settings.files, PopFiles::Windows);
        assert_eq!(settings.search, None);
        assert_eq!(settings.web, [("mdn".to_string(), "https://developer.mozilla.org/search?q={query}".to_string())]);
        assert_eq!(settings.snippets, [("sig".to_string(), "Best regards".to_string())]);
        assert_eq!(settings.scripts[0].0, "deploy");
        assert_eq!(config.pop.rows(), 5);

        for (text, line, message) in [
            ("[pop]\nfiles = \"usb\"\n", 2, "files must be one of"),
            ("[pop]\nsearch = \"bing\"\n", 2, "search must be one of"),
            ("[pop]\nwidth = 100\n", 2, "width must be from 480"),
            ("[pop]\nrows = 30\n", 2, "rows must be from 4"),
            ("[pop.web]\ngh = \"https://github.com\"\n", 2, "{query}"),
            ("[pop.web]\n\"my site\" = \"https://x.org/?q={query}\"\n", 2, "one word"),
            ("[pop.web]\n\">x\" = \"https://x.org/?q={query}\"\n", 2, "prefixes"),
            ("[pop.scripts]\ngh = \"echo {args}\"\n", 2, "already a web shortcut"),
            ("[pop.scripts]\nnothing = \" \"\n", 2, "needs a command line"),
            ("[pop]\nfast = true\n", 2, "unknown field"),
        ] {
            let error = Config::parse(text).unwrap_err();
            assert_eq!(error.line, line, "{text}");
            assert!(error.message.contains(message), "{text}: {}", error.message);
        }
    }

    #[test]
    fn flip_options() {
        use crate::flip::Layout;
        let config = Config::default();
        assert!(config.flip.enabled);
        assert_eq!(config.flip.layout(), Layout::Grid);
        assert_eq!(config.flip.delay_ms(), 100);
        assert_eq!(config.flip.settings(), crate::events::FlipSettings { all_desktops: true, this_screen: false });

        let config = Config::parse(concat!(
            "[flip]\nlayout = \"icons\"\ndelay = \"0ms\"\ndesktops = \"current\"\nscreens = \"current\"\n",
            "[keys]\n\"flip.open\" = \"Win+Alt+F\"\n",
        ))
        .unwrap();
        assert_eq!(config.flip.layout(), Layout::Icons);
        assert_eq!(config.flip.delay_ms(), 0);
        assert_eq!(config.flip.settings(), crate::events::FlipSettings { all_desktops: false, this_screen: true });
        assert!(config.shortcut_active("flip.open"));
        let off = Config::parse("[flip]\nenabled = false\n[keys]\n\"flip.open\" = \"Win+Alt+F\"\n").unwrap();
        assert!(!off.shortcut_active("flip.open"));

        for (text, message) in [
            ("[flip]\nlayout = \"carousel\"\n", "layout must be one of grid, strip, list, icons"),
            ("[flip]\ndelay = \"2s\"\n", "delay must be from"),
            ("[flip]\ndelay = \"soon\"\n", "delay must be from"),
            ("[flip]\ndesktops = \"other\"\n", "desktops must be all or current"),
            ("[flip]\nscreens = \"main\"\n", "screens must be all or current"),
            ("[flip]\nfast = true\n", "unknown field"),
        ] {
            let error = Config::parse(text).unwrap_err();
            assert_eq!(error.line, 2, "{text}");
            assert!(error.message.contains(message), "{text}: {}", error.message);
        }
    }

    #[test]
    fn box_options() {
        use crate::events::BoxSettings;
        let config = Config::default();
        assert!(config.start.enabled);
        assert_eq!(config.start.settings(), BoxSettings { win_key: true, recent: true });
        assert_eq!(config.start.position(), BoxPosition::Centre);
        let config = Config::parse(concat!(
            "[box]\nwin_key = false\nrecent = false\nposition = \"bottom-left\"\nwidth = 900\n",
            "[keys]\n\"box.open\" = \"Win+Alt+B\"\n",
        ))
        .unwrap();
        assert_eq!(config.start.settings(), BoxSettings::default());
        assert_eq!(config.start.position(), BoxPosition::BottomLeft);
        assert!(config.shortcut_active("box.open"));
        let off = Config::parse("[box]\nenabled = false\n[keys]\n\"box.open\" = \"Win+Alt+B\"\n").unwrap();
        assert!(!off.shortcut_active("box.open"));
        assert!(BoxPosition::NAMES.iter().all(|name| BoxPosition::parse(name).is_some()));
        for (text, message) in [
            ("[box]\nposition = \"left\"\n", "position must be one of centre, top-left"),
            ("[box]\nwidth = 100\n", "width must be from 480"),
            ("[box]\nheight = 5000\n", "height must be from 360"),
            ("[box]\npinned = []\n", "unknown field"),
        ] {
            let error = Config::parse(text).unwrap_err();
            assert_eq!(error.line, 2, "{text}");
            assert!(error.message.contains(message), "{text}: {}", error.message);
        }
    }

    #[test]
    fn spread_and_snap_options() {
        use crate::events::SpreadSettings;
        let screen = crate::geometry::Rect::new(0, 0, 1920, 1080);
        let config = Config::default();
        assert_eq!(config.spread.settings(), SpreadSettings { win_tab: true, all_desktops: true });
        assert!(!config.spread.move_windows, "undocumented interfaces are asked for");
        assert_eq!(config.snap.settings().zones.on(screen).len(), 2);
        assert!(config.shortcut_active("snap.left") && config.shortcut_active("spread.open"));

        let config = Config::parse(concat!(
            "[spread]\nwin_tab = false\nedge = \"left\"\ndesktops = \"current\"\n",
            "[snap]\nlayout = \"coding\"\ngap = 0\n[snap.screens]\n2 = \"thirds\"\n",
            "[snap.layouts.coding]\nterminal = \"60 0 40 100\"\neditor = \"0 0 60 100\"\n",
        ))
        .unwrap();
        assert_eq!(config.spread.settings(), SpreadSettings::default());
        let settings = config.snap.settings();
        let names: Vec<&str> = settings.zones.on(screen).iter().map(|zone| zone.name.as_str()).collect();
        assert_eq!(names, ["editor", "terminal"], "numbered from the left, not by name");
        assert_eq!((settings.screens[0].0, settings.screens[0].1.on(screen).len()), (2, 3));

        for (text, line, message) in [
            ("[spread]\ndesktops = \"mine\"\n", 2, "all or current"),
            ("[spread]\nedge = \"middle\"\n", 2, "unknown variant"),
            ("[snap]\nlayout = \"fifths\"\n", 2, "layout must be one of halves, thirds"),
            ("[snap]\ngap = 90\n", 2, "gap must be from 0"),
            ("[snap.screens]\n0 = \"thirds\"\n", 2, "a screen's number"),
            ("[snap.screens]\n2 = \"mine\"\n", 2, "layout must be one of"),
            ("[snap.layouts.a]\nleft = \"0 0 120 100\"\n", 2, "within 0 to 100"),
            ("[snap.layouts.a]\n", 0, "at least one zone"),
        ] {
            let error = Config::parse(text).unwrap_err();
            assert_eq!(error.line, line, "{text}");
            assert!(error.message.contains(message), "{text}: {}", error.message);
        }
    }

    #[test]
    fn hex_colours() {
        assert_eq!(parse_hex("#1e1e2e"), Some([0x1e, 0x1e, 0x2e]));
        assert_eq!(parse_hex("1e1e2e"), None);
        assert_eq!(parse_hex("#1e1e2"), None);
        assert_eq!(Config::parse("[glaze]\ncolour = \"#89b4fa\"\n").unwrap().glaze.colour.get_ref(), "#89b4fa");
    }
}
