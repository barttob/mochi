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

/// What each pill (and popover) is made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Surface {
    Solid,
    #[default]
    Glass,
    Transparent,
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
    /// Keep maximised windows out of the Bar's space; false lets them go under it.
    pub reserve: bool,
    /// Height of a horizontal Bar or width of a vertical one, in DIPs.
    pub thickness: Spanned<f32>,
    /// Space between the screen edge and the Bar, in DIPs.
    pub margin: Spanned<f32>,
}

impl Default for BarConfig {
    fn default() -> Self {
        let ids = |ids: &[&str]| ids.iter().map(|id| spanned(id.to_string())).collect();
        Self {
            edge: Edge::Top,
            screens: Screens::All,
            left: ids(&["window"]),
            centre: ids(&["media"]),
            right: ids(&["system", "clock", "power"]),
            rail: Rail::Transparent,
            reserve: true,
            thickness: spanned(36.0),
            margin: spanned(0.0),
        }
    }
}

impl BarConfig {
    /// Every Bit id on this Bar, in zone order.
    pub fn bit_ids(&self) -> impl Iterator<Item = &Spanned<String>> {
        self.left.iter().chain(&self.centre).chain(&self.right)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct GlazeConfig {
    /// `system`, `dark`, `light`, `accent`, `wallpaper`, or `#rrggbb`.
    pub colour: Spanned<String>,
    pub surface: Surface,
    /// Corner radius of pills and popovers, in DIPs.
    pub radius: Spanned<f32>,
    /// Space between pills, in DIPs.
    pub gap: Spanned<f32>,
    pub font: String,
    /// Body text size, in DIPs; other sizes scale with it.
    pub font_size: Spanned<f32>,
    /// False switches every animation off, as does Windows' own setting.
    pub motion: bool,
}

impl Default for GlazeConfig {
    fn default() -> Self {
        Self {
            colour: spanned("system".into()),
            surface: Surface::Glass,
            radius: spanned(10.0),
            gap: spanned(6.0),
            font: "Segoe UI Variable Text".into(),
            font_size: spanned(13.0),
            motion: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    /// Accepted for forward compatibility; only `mochi` exists until Flavours arrive.
    pub flavour: Option<Spanned<String>>,
    pub bar: BTreeMap<String, BarConfig>,
    /// Options per Bit id; `type` picks the kind when the id is not a kind's own name.
    pub bit: BTreeMap<String, Spanned<toml::Table>>,
    pub glaze: GlazeConfig,
    /// Command name to shortcut, e.g. `"bar.focus" = "Win+Alt+Z"`.
    pub keys: BTreeMap<String, Spanned<String>>,
}

impl Default for Config {
    fn default() -> Self {
        let mut keys = BTreeMap::new();
        keys.insert("bar.focus".to_string(), spanned("Win+Alt+Z".to_string()));
        Self {
            flavour: None,
            bar: BTreeMap::from([("main".to_string(), BarConfig::default())]),
            bit: BTreeMap::new(),
            glaze: GlazeConfig::default(),
            keys,
        }
    }
}

impl Config {
    /// Reads mochi.toml and checks every value that does not depend on which Bits exist.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(text).map_err(|error| ConfigError {
            line: error.span().map_or(0, |span| line_of(text, span.start)),
            message: error.message().trim().to_string(),
        })?;
        config.check(text)?;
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
        if let Some(flavour) = &self.flavour
            && flavour.get_ref() != "mochi"
        {
            return Err(ConfigError::at(text, flavour.span().start, "the only flavour so far is \"mochi\""));
        }
        if self.bar.is_empty() {
            return Err(ConfigError { line: 0, message: "at least one [bar.<name>] is needed".into() });
        }
        for bar in self.bar.values() {
            range(&bar.thickness, "thickness", 24.0, 96.0)?;
            range(&bar.margin, "margin", 0.0, 48.0)?;
        }
        let glaze = &self.glaze;
        range(&glaze.radius, "radius", 0.0, 48.0)?;
        range(&glaze.gap, "gap", 0.0, 32.0)?;
        range(&glaze.font_size, "font_size", 9.0, 24.0)?;
        let colour = glaze.colour.get_ref();
        let named = ["system", "dark", "light", "accent", "wallpaper"];
        if !named.contains(&colour.as_str()) && parse_hex(colour).is_none() {
            return Err(ConfigError::at(
                text,
                glaze.colour.span().start,
                format!("colour must be one of {} or #rrggbb, not \"{colour}\"", named.join(", ")),
            ));
        }
        for (command, shortcut) in &self.keys {
            if !crate::command::is_command(command) {
                return Err(ConfigError::at(text, shortcut.span().start, format!("'{command}' is not a command")));
            }
            crate::hotkey::Hotkey::parse(shortcut.get_ref())
                .map_err(|reason| ConfigError::at(text, shortcut.span().start, reason))?;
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
# Options you leave out keep the default shown here.

# [bar.main]
# edge = "top"                  # top | bottom | left | right
# screens = "all"               # all | main
# left = ["window"]
# centre = ["media"]
# right = ["system", "clock", "power"]
# rail = "transparent"          # transparent | solid | glass
# reserve = true                # keep maximised windows out of the Bar's space
# thickness = 36
# margin = 0

# [glaze]
# colour = "system"             # system | dark | light | accent | wallpaper | "#rrggbb"
# surface = "glass"             # glass | solid | transparent
# radius = 10
# gap = 6
# font = "Segoe UI Variable Text"
# font_size = 13
# motion = true

# [keys]
# "bar.focus" = "Win+Alt+Z"

# [bit.clock]
# format = "HH:mm  ddd d MMM"   # Windows date and time pictures
# on_right_click = "ms-settings:dateandtime"

# A Bit of your own:
# [bit.vpn]
# type = "custom"
# source = "pwsh -File vpn-status.ps1"
# every = "30s"
# text = "{name}"
# icon = "E705"
# on_click = "bit.vpn.refresh"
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
            ("[glaze]\n\ncolour = \"pink\"\n", 3, "colour must be one of"),
            ("[keys]\n\"bar.focus\" = \"Win+Nope\"\n", 2, "not a key name"),
            ("[keys]\n\"bar.dance\" = \"Win+D\"\n", 2, "not a command"),
            ("flavour = \"sakura\"\n", 1, "only flavour"),
            ("[glaze\n", 1, ""),
        ];
        for (text, line, words) in cases {
            let error = Config::parse(text).unwrap_err();
            assert_eq!(error.line, line, "{text:?}: {error}");
            assert!(error.message.contains(words), "{text:?}: {error}");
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
