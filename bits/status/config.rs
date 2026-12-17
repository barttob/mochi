//! The status Bit's options: which tiles and sliders the Panel shows, in what order, and the user's own tiles.

use std::time::Duration;

use mochi_core::command::Action;

use super::logic::{Slider, Tile};
use crate::options::{self, OptionError, Options};

#[derive(Debug, PartialEq)]
pub struct Config {
    pub tiles: Vec<Tile>,
    pub sliders: Vec<Slider>,
    /// After the built-in tiles, in the order written.
    pub custom: Vec<CustomTile>,
}

/// A tile of the user's own: a button, or a switch whose state a command reports.
#[derive(Debug, PartialEq)]
pub struct CustomTile {
    pub name: String,
    pub glyph: char,
    /// Done on click, or when it is off.
    pub on: Action,
    /// Done on click when it is on; without it the tile is a button.
    pub off: Option<Action>,
    /// A command line whose output says on or off.
    pub check: Option<String>,
    /// How often `check` runs again; 0: at start and when the Panel opens.
    pub every_ms: u32,
}

const KNOWN: &[&str] = &["tiles", "sliders", "custom"];
const CUSTOM_KNOWN: &[&str] = &["name", "glyph", "on", "off", "check", "every"];

/// The glyphs a custom tile can name, in Segoe Fluent Icons.
pub const GLYPHS: &[(&str, char)] = &[
    ("bolt", '\u{E945}'),
    ("shield", '\u{EA18}'),
    ("globe", '\u{E774}'),
    ("lock", '\u{E72E}'),
    ("home", '\u{E80F}'),
    ("terminal", '\u{E756}'),
    ("code", '\u{E943}'),
    ("cloud", '\u{E753}'),
    ("sync", '\u{E895}'),
    ("link", '\u{E71B}'),
    ("eye", '\u{E7B3}'),
    ("bulb", '\u{EA80}'),
    ("music", '\u{E8D6}'),
    ("bell", '\u{EA8F}'),
    ("flag", '\u{E7C1}'),
    ("star", '\u{E734}'),
    ("coffee", '\u{EC32}'),
    ("power", '\u{E7E8}'),
];

impl Config {
    pub fn read(options: &Options) -> Result<Self, OptionError> {
        options::only(options, KNOWN)?;
        let tiles = names(options, "tiles", &Tile::ALL, Tile::name)?.unwrap_or_else(|| Tile::ALL.to_vec());
        let sliders = names(options, "sliders", &Slider::ALL, Slider::name)?.unwrap_or_else(|| Slider::ALL.to_vec());
        let custom = match options.get("custom") {
            None => Vec::new(),
            Some(toml::Value::Array(values)) => {
                values.iter().enumerate().map(|(n, value)| custom_tile(n + 1, value)).collect::<Result<_, _>>()?
            }
            Some(_) => {
                return Err(OptionError::new("custom", "must be a list of tiles like [{ name = \"…\", on = \"…\" }]"));
            }
        };
        Ok(Self { tiles, sliders, custom })
    }
}

/// A list of names from `all` (each at most once), or None when `key` is not set.
fn names<T: Copy + PartialEq>(
    options: &Options,
    key: &str,
    all: &[T],
    name: fn(T) -> &'static str,
) -> Result<Option<Vec<T>>, OptionError> {
    let known = || all.iter().map(|&t| format!("\"{}\"", name(t))).collect::<Vec<_>>().join(", ");
    let Some(value) = options.get(key) else { return Ok(None) };
    let toml::Value::Array(values) = value else {
        return Err(OptionError::new(key, format!("must be a list of {}", known())));
    };
    let mut out = Vec::with_capacity(values.len());
    for value in values {
        let text = value.as_str().unwrap_or_default();
        let Some(&item) = all.iter().find(|&&t| name(t) == text) else {
            let shown = value.as_str().map_or_else(|| format!("{value:?}"), |s| format!("\"{s}\""));
            return Err(OptionError::new(key, format!("{shown} is not one of {}", known())));
        };
        if out.contains(&item) {
            return Err(OptionError::new(key, format!("\"{text}\" is listed twice")));
        }
        out.push(item);
    }
    Ok(Some(out))
}

fn custom_tile(n: usize, value: &toml::Value) -> Result<CustomTile, OptionError> {
    let fail = |message: String| OptionError::new("custom", format!("tile {n}: {message}"));
    let Some(table) = value.as_table() else {
        return Err(fail("must be a table like { name = \"…\", on = \"…\" }".into()));
    };
    if let Some(key) = table.keys().find(|k| !CUSTOM_KNOWN.contains(&k.as_str())) {
        return Err(fail(format!("unknown key \"{key}\"; known: {}", CUSTOM_KNOWN.join(", "))));
    }
    let text = |key: &str| -> Result<Option<String>, OptionError> {
        match table.get(key) {
            None => Ok(None),
            Some(toml::Value::String(s)) if !s.trim().is_empty() => Ok(Some(s.trim().to_string())),
            Some(toml::Value::String(_)) => Err(fail(format!("{key} must not be empty"))),
            Some(_) => Err(fail(format!("{key} must be text in quotes"))),
        }
    };
    let name = text("name")?.ok_or_else(|| fail("needs a name".into()))?;
    let glyph = match text("glyph")? {
        None => GLYPHS[0].1,
        Some(word) => GLYPHS.iter().find(|(g, _)| *g == word).map(|&(_, c)| c).ok_or_else(|| {
            let known = GLYPHS.iter().map(|(g, _)| *g).collect::<Vec<_>>().join(", ");
            fail(format!("glyph \"{word}\" is not one of {known}"))
        })?,
    };
    let on = text("on")?.ok_or_else(|| fail("needs on, the action a click does".into()))?;
    let off = text("off")?;
    let check = text("check")?;
    if off.is_some() && check.is_none() {
        return Err(fail("off needs check, the command that says whether the tile is on".into()));
    }
    let every_ms = match table.get("every") {
        None => 0,
        Some(_) if check.is_none() => return Err(fail("every needs check".into())),
        Some(_) => {
            // The duration rules (format, at least a second) are the ones every Bit's `every` follows.
            let mut one = Options::new();
            one.insert("every".into(), table["every"].clone());
            let every = options::duration(&one, "every", Duration::from_secs(1))
                .map_err(|e| fail(format!("every {}", e.message)))?
                .unwrap_or_default();
            u32::try_from(every.as_millis()).map_err(|_| fail("every is too long".into()))?
        }
    };
    Ok(CustomTile { name, glyph, on: Action::parse(&on), off: off.as_deref().map(Action::parse), check, every_ms })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Config, OptionError> {
        Config::read(&toml::from_str(text).unwrap())
    }

    fn error(text: &str) -> String {
        read(text).unwrap_err().to_string()
    }

    #[test]
    fn defaults_show_everything() {
        let config = read("").unwrap();
        assert_eq!(config.tiles, Tile::ALL);
        assert_eq!(config.sliders, Slider::ALL);
        assert!(config.custom.is_empty());
    }

    #[test]
    fn chooses_and_orders() {
        let config = read("tiles = [\"dark\", \"wifi\"]\nsliders = []").unwrap();
        assert_eq!(config.tiles, [Tile::Dark, Tile::Wifi]);
        assert!(config.sliders.is_empty());
        assert_eq!(read("sliders = [\"brightness\"]").unwrap().sliders, [Slider::Brightness]);
    }

    #[test]
    fn reads_custom_tiles() {
        let config = read(concat!(
            "custom = [{ name = \"Work VPN\", glyph = \"shield\", on = \"rasdial Work\", off = \"rasdial Work ",
            "/disconnect\", check = \"vpn-up.cmd\", every = \"30s\" }, { name = \"Lock\", on = \"power.lock\" }]"
        ))
        .unwrap();
        let work = &config.custom[0];
        assert_eq!((work.name.as_str(), work.glyph, work.every_ms), ("Work VPN", '\u{EA18}', 30_000));
        assert_eq!(work.on, Action::Run("rasdial Work".into()));
        assert_eq!(work.off, Some(Action::Run("rasdial Work /disconnect".into())));
        assert_eq!(work.check.as_deref(), Some("vpn-up.cmd"));
        let lock = &config.custom[1];
        assert_eq!(
            (lock.on.clone(), lock.off.clone(), lock.check.clone()),
            (Action::command("power.lock"), None, None)
        );
        assert_eq!(lock.glyph, GLYPHS[0].1);
    }

    #[test]
    fn explains_bad_values() {
        assert!(error("tiles = [\"wifi\", \"toaster\"]").contains("\"toaster\" is not one of \"wifi\""));
        assert!(error("tiles = [\"wifi\", \"wifi\"]").contains("listed twice"));
        assert!(error("tiles = \"wifi\"").starts_with("tiles: must be a list"));
        assert!(error("sliders = [\"bass\"]").starts_with("sliders: "));
        assert!(error("colour = 1").starts_with("colour: unknown option"));
        assert!(error("custom = { name = \"x\" }").starts_with("custom: must be a list"));
        assert_eq!(error("custom = [3]"), "custom: tile 1: must be a table like { name = \"…\", on = \"…\" }");
        assert!(error("custom = [{ on = \"x\" }]").contains("tile 1: needs a name"));
        assert!(error("custom = [{ name = \"A\" }]").contains("needs on"));
        assert!(error("custom = [{ name = \" \", on = \"x\" }]").contains("name must not be empty"));
        assert!(error("custom = [{ name = \"A\", on = 1 }]").contains("on must be text"));
        assert!(error("custom = [{ name = \"A\", on = \"x\", glyph = \"toaster\" }]").contains("one of bolt, shield"));
        assert!(error("custom = [{ name = \"A\", on = \"x\", off = \"y\" }]").contains("off needs check"));
        assert!(error("custom = [{ name = \"A\", on = \"x\", every = \"5s\" }]").contains("every needs check"));
        let slow = "custom = [{ name = \"A\", on = \"x\", check = \"c\", every = \"10ms\" }]";
        assert!(error(slow).contains("tile 1: every must be at least"));
        let typo = "custom = [{ name = \"A\", on = \"x\" }, { name = \"B\", on = \"y\", of = \"z\" }]";
        assert!(error(typo).contains("tile 2: unknown key \"of\""));
    }
}
