//! Every option of mochi.toml that Tune can change: its name, what it takes, its default and what it does. Tune draws its
//! controls from this list, and tests compare the list with what the shell reads and with the commented template.

/// What an option takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Switch,
    /// One of a few values, each with the words shown for it.
    Pick(&'static [(&'static str, &'static str)]),
    /// Like `Pick`, or any `#rrggbb`.
    Colour(&'static [(&'static str, &'static str)]),
    /// One of the values that `Source` finds in the settings.
    Choose(Source),
    Number {
        min: f32,
        max: f32,
        step: f32,
        unit: &'static str,
        /// What 0 stands for, when it is allowed below `min`.
        zero: Option<&'static str>,
    },
    /// Any text, with an example.
    Text(&'static str),
    /// One of the fonts installed on this PC.
    Font,
    /// Some of a few words, in order.
    Several(&'static [(&'static str, &'static str)]),
    /// A list of texts, with an example.
    Words(&'static str),
    /// A table of names and texts, with an example of each.
    Map(&'static str, &'static str),
    /// The Panel's own tiles.
    Tiles,
}

/// Where the values of a `Kind::Choose` come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// What the Blob can show at rest: the line, or a Bit.
    Rest,
    /// Pop's web shortcuts, or none.
    WebKeyword,
    /// Snap's layouts, the user's own included.
    SnapLayout,
    /// The sets of windows saved with Snap, or none.
    WindowSet,
}

#[derive(Debug, PartialEq)]
pub struct Field {
    pub key: &'static str,
    pub name: &'static str,
    pub help: &'static str,
    pub kind: Kind,
    /// As a TOML literal; empty when leaving the option out means something no value says.
    pub default: &'static str,
}

const fn field(key: &'static str, name: &'static str, help: &'static str, kind: Kind, default: &'static str) -> Field {
    Field { key, name, help, kind, default }
}

const fn number(min: f32, max: f32, step: f32, unit: &'static str) -> Kind {
    Kind::Number { min, max, step, unit, zero: None }
}

const EDGES: Kind = Kind::Pick(&[("top", "Top"), ("bottom", "Bottom"), ("left", "Left"), ("right", "Right")]);
const SCOPES: Kind = Kind::Pick(&[("all", "All"), ("current", "Current")]);

/// `[glaze]`, without what `EFFECTS` has.
pub const LOOK: &[Field] = &[
    field(
        "colour",
        "Colour",
        "Wallpaper and accent give dark (or light) panels lit in that colour. Or type any #rrggbb.",
        Kind::Colour(&[
            ("wallpaper", "Wallpaper"),
            ("accent", "Accent"),
            ("system", "System"),
            ("dark", "Dark"),
            ("light", "Light"),
        ]),
        "\"wallpaper\"",
    ),
    field(
        "accent",
        "Accent",
        "Switches, sliders and whatever is chosen. Automatic goes with the colour; or type any #rrggbb.",
        Kind::Colour(&[("auto", "Automatic")]),
        "\"auto\"",
    ),
    field(
        "glow",
        "Glow",
        "The light on panels. Automatic goes with the colour; or type any #rrggbb.",
        Kind::Colour(&[("auto", "Automatic"), ("none", "None")]),
        "\"auto\"",
    ),
    field(
        "surface",
        "Material",
        "What pills and panels are made of",
        Kind::Pick(&[("glass", "Glass"), ("solid", "Solid"), ("transparent", "Transparent")]),
        "\"glass\"",
    ),
    field("radius", "Corner radius", "Of pills and panels; 0 is square", number(0.0, 48.0, 1.0, "px"), "16"),
    field("gap", "Gap between pills", "0 joins the pills of a zone", number(0.0, 32.0, 1.0, "px"), "6"),
    field("font", "Font", "Mochi's own, or any installed on this PC", Kind::Font, "\"Nunito Sans\""),
    field("heading_font", "Heading font", "For the names of pages and panels", Kind::Font, "\"Fredoka\""),
    field("font_size", "Text size", "Every other size follows it", number(9.0, 24.0, 1.0, "px"), "13"),
    field("motion", "Animations", "Off also when Windows has them off", Kind::Switch, "true"),
];

/// `[glaze]` and each table that changes it for one part of the shell, such as `[glaze.blob]`.
pub const EFFECTS: &[Field] = &[
    field("blur", "Blur", "Over what is behind the glass", number(0.0, 60.0, 2.0, "px"), "18"),
    field("tint_opacity", "Tint", "How much the glass covers; 100 is opaque", number(0.0, 100.0, 5.0, "%"), "84"),
    field("border_width", "Border width", "0 for no borders", number(0.0, 4.0, 0.5, "px"), "0"),
    field("border_opacity", "Border strength", "How much of the border shows", number(0.0, 100.0, 5.0, "%"), "18"),
    field(
        "border_colour",
        "Border colour",
        "Or any #rrggbb",
        Kind::Colour(&[("auto", "Auto"), ("accent", "Accent"), ("white", "White"), ("black", "Black")]),
        "\"auto\"",
    ),
];

/// `[bar.<name>]`, without its zones.
pub const BAR: &[Field] = &[
    field("edge", "Edge", "The side of the screen the Bar is on", EDGES, "\"top\""),
    field(
        "screens",
        "Screens",
        "Every screen, or only the main one",
        Kind::Pick(&[("all", "All"), ("main", "Main only")]),
        "\"all\"",
    ),
    field(
        "thickness",
        "Thickness",
        "Height at the top or bottom, width at a side",
        number(24.0, 96.0, 2.0, "px"),
        "36",
    ),
    field(
        "max_width",
        "Widest",
        "How much of the width the Bits take, in the middle; a background goes from end to end",
        Kind::Number { min: 320.0, max: 32768.0, step: 40.0, unit: "px", zero: Some("Full width") },
        "0",
    ),
    field("margin", "Margin", "Between the Bar and the edge of the screen", number(0.0, 48.0, 1.0, "px"), "0"),
    field("radius", "Corner radius", "Of this Bar only; else as in Look", number(0.0, 48.0, 1.0, "px"), ""),
    field(
        "rail",
        "Background",
        "Behind the whole Bar, under the pills",
        Kind::Pick(&[("transparent", "None"), ("solid", "Solid"), ("glass", "Glass")]),
        "\"transparent\"",
    ),
    field(
        "pills",
        "Pills",
        "One for each Bit, or one for all Bits of a zone",
        Kind::Pick(&[("separate", "Separate"), ("joined", "Joined")]),
        "\"separate\"",
    ),
    field("reserve", "Keep windows off the Bar", "Off lets maximised windows go under it", Kind::Switch, "true"),
];

/// `[blob]`, without its tabs.
pub const BLOB: &[Field] = &[
    field(
        "style",
        "Shape",
        "Hidden stays out of sight until you point at the edge or something happens",
        Kind::Pick(&[("pill", "Pill"), ("notch", "Notch"), ("hidden", "Hidden")]),
        "\"pill\"",
    ),
    field(
        "surface",
        "Material",
        "Plain black, or the colour and glass of the rest",
        Kind::Pick(&[("black", "Black"), ("glaze", "As the rest")]),
        "\"black\"",
    ),
    field(
        "edge",
        "Edge",
        "With a Bar at the left or right side",
        Kind::Pick(&[("top", "Top"), ("bottom", "Bottom")]),
        "\"top\"",
    ),
    field("rest", "At rest", "What shows while nothing is going on", Kind::Choose(Source::Rest), "\"home\""),
    field("keep_rest", "Keep it beside activities", "Such as the time beside a song", Kind::Switch, "false"),
    field("width", "Width at rest", "Also the gap the Bar keeps for it", number(60.0, 400.0, 10.0, "px"), "160"),
    field("peek", "News stays for", "From 1s to 60s", Kind::Text("4s"), "\"4s\""),
    field("open_on_hover", "Open on hover", "When the pointer rests on it", Kind::Switch, "false"),
];

/// `[puff]`.
pub const PUFF: &[Field] = &[
    field(
        "show",
        "Pop up for",
        "None switches Puff off",
        Kind::Several(&[
            ("volume", "Volume"),
            ("microphone", "Microphone"),
            ("brightness", "Brightness"),
            ("caps_lock", "Caps Lock"),
            ("battery", "Battery"),
            ("devices", "Devices"),
        ]),
        "[\"volume\", \"microphone\", \"brightness\", \"caps_lock\", \"battery\", \"devices\"]",
    ),
    field(
        "position",
        "Place",
        "In the Blob, at the end of the Bar, or at an edge of the main screen",
        Kind::Pick(&[
            ("blob", "Blob"),
            ("bar", "Bar"),
            ("top-left", "Top left"),
            ("top", "Top"),
            ("top-right", "Top right"),
            ("bottom-left", "Bottom left"),
            ("bottom", "Bottom"),
            ("bottom-right", "Bottom right"),
        ]),
        "\"blob\"",
    ),
    field("stay", "Stays for", "From 500ms to 10s", Kind::Text("2s"), "\"2s\""),
    field(
        "hide_windows",
        "Hide Windows' own volume pop-up",
        "Mochi then takes the volume keys itself",
        Kind::Switch,
        "true",
    ),
];

/// `[pop]`.
pub const POP: &[Field] = &[
    field("enabled", "Pop", "The launcher, on Alt+Space", Kind::Switch, "true"),
    field(
        "files",
        "Files from",
        "Auto takes Everything while it runs, else Windows' index",
        Kind::Pick(&[("auto", "Auto"), ("everything", "Everything"), ("windows", "Windows"), ("off", "Off")]),
        "\"auto\"",
    ),
    field("browsers", "Browsers", "Bookmarks, history and profiles", Kind::Switch, "true"),
    field("learn", "Learn", "What you pick ranks higher next time", Kind::Switch, "true"),
    field(
        "currency",
        "Exchange rates",
        "Online: 100 eur in pln asks the European Central Bank for its daily rates",
        Kind::Switch,
        "false",
    ),
    field("width", "Width", "", number(480.0, 960.0, 20.0, "px"), "640"),
    field("rows", "Results at once", "More of them scroll", number(4.0, 12.0, 1.0, ""), "8"),
    field(
        "search",
        "Web search",
        "The web shortcut offered as the last result",
        Kind::Choose(Source::WebKeyword),
        "\"g\"",
    ),
    field(
        "web",
        "Web shortcuts",
        "Type the keyword, a space and what to look for. {query} stands for it in the address.",
        Kind::Map("Keyword", "https://example.com/?q={query}"),
        "",
    ),
    field(
        "snippets",
        "Snippets",
        "Enter pastes the text into the window you came from",
        Kind::Map("Name", "Text to paste"),
        "",
    ),
    field(
        "scripts",
        "Scripts",
        "Command lines, run without a window. {args} stands for what you type after the keyword.",
        Kind::Map("Keyword", "pwsh -File C:\\tools\\deploy.ps1 {args}"),
        "",
    ),
];

/// `[box]`.
pub const BOX: &[Field] = &[
    field("enabled", "Box", "The start menu", Kind::Switch, "true"),
    field("win_key", "Open with the Win key", "Off leaves the key to Windows' Start", Kind::Switch, "true"),
    field("recent", "Recent files", "The files you opened last", Kind::Switch, "true"),
    field(
        "position",
        "Place",
        "On the screen under the pointer",
        Kind::Pick(&[
            ("centre", "Centre"),
            ("top-left", "Top left"),
            ("top", "Top"),
            ("top-right", "Top right"),
            ("bottom-left", "Bottom left"),
            ("bottom", "Bottom"),
            ("bottom-right", "Bottom right"),
        ]),
        "\"centre\"",
    ),
    field("width", "Width", "", number(480.0, 1200.0, 20.0, "px"), "720"),
    field("height", "Height", "", number(360.0, 1000.0, 20.0, "px"), "560"),
];

/// `[flip]`.
pub const FLIP: &[Field] = &[
    field("enabled", "Flip", "The window switcher on Alt+Tab", Kind::Switch, "true"),
    field(
        "layout",
        "Layout",
        "Grid and strip show live previews",
        Kind::Pick(&[("grid", "Grid"), ("strip", "Strip"), ("list", "List"), ("icons", "Icons")]),
        "\"grid\"",
    ),
    field("delay", "Show after", "0ms to 1s; a quicker Alt+Tab just switches", Kind::Text("100ms"), "\"100ms\""),
    field("desktops", "Desktops", "Whose windows are listed", SCOPES, "\"all\""),
    field("screens", "Screens", "Whose windows are listed", SCOPES, "\"all\""),
];

/// `[spread]`.
pub const SPREAD: &[Field] = &[
    field("enabled", "Spread", "Every window at once, with your desktops", Kind::Switch, "true"),
    field("win_tab", "Open with Win+Tab", "Off leaves the keys to Windows' Task View", Kind::Switch, "true"),
    field("edge", "Desktops at", "The side they are listed on", EDGES, "\"top\""),
    field("desktops", "Windows of", "All desktops, or only the one shown", SCOPES, "\"all\""),
    field(
        "move_windows",
        "Drag windows to a desktop",
        "Experimental: a Windows update can stop it working",
        Kind::Switch,
        "false",
    ),
];

/// `[snap]`, without the user's own layouts.
pub const SNAP: &[Field] = &[
    field("enabled", "Snap", "Zones for windows, and saved sets of windows", Kind::Switch, "true"),
    field("drag", "Zones while dragging", "Hold Shift while you drag a window", Kind::Switch, "true"),
    field(
        "layout",
        "Zones",
        "Side by side, or one above the other on an upright screen",
        Kind::Choose(Source::SnapLayout),
        "\"halves\"",
    ),
    field("gap", "Gap", "Between the zones and around them", number(0.0, 64.0, 2.0, "px"), "8"),
    field(
        "screens",
        "Zones by screen",
        "For screens that need others. 1 is the main one.",
        Kind::Map("Screen", "thirds"),
        "",
    ),
];

/// A layout's zones, `[snap.layouts.<name>]`: every key is a zone.
pub const ZONE: Field = field("", "Zone", "", Kind::Text("0 0 50 100"), "");
/// An entry of a `Kind::Map`.
pub const ENTRY: Field = field("", "Entry", "", Kind::Text(""), "");

/// `[fresh]`.
pub const FRESH: &[Field] = &[field(
    "check",
    "Look for updates",
    "They install only after you click Install",
    Kind::Pick(&[("manual", "When I ask"), ("daily", "Once a day")]),
    "\"manual\"",
)];

/// The conditions of `[profile.<name>]`.
pub const PROFILE: &[Field] = &[
    field("screens", "Screens connected", "Exactly this many", number(1.0, 16.0, 1.0, ""), ""),
    field("time", "Time of day", "It may cross midnight", Kind::Text("09:00-17:00"), ""),
    field("apps", "App in front", "Any one of these, by the name of its program", Kind::Words("code"), ""),
    field(
        "windows",
        "Windows",
        "Saved with the Window sets Bit; open ones go in place as the profile starts. Not with an app in front",
        Kind::Choose(Source::WindowSet),
        "\"\"",
    ),
];

/// What every Bit takes besides its own options.
pub const CLICKS: &[Field] = &[
    field("on_click", "Click", "Instead of what the Bit does by itself", Kind::Text("bit.clock.open"), ""),
    field("on_right_click", "Right click", "", Kind::Text("ms-settings:display"), ""),
    field("on_middle_click", "Middle click", "", Kind::Text("media.play_pause"), ""),
    field("on_wheel_up", "Wheel up", "", Kind::Text("notepad"), ""),
    field("on_wheel_down", "Wheel down", "", Kind::Text("https://example.com"), ""),
];

/// The options of a kind of Bit.
pub fn of_bit(kind: &str) -> &'static [Field] {
    match kind {
        "clock" => CLOCK,
        "media" => MEDIA,
        "calendar" => CALENDAR,
        "weather" => WEATHER,
        "world" => WORLD,
        "notes" => NOTES,
        "capture" => CAPTURE,
        "wallpapers" => WALLPAPERS,
        "mirror" => MIRROR,
        "timers" => TIMERS,
        "clipboard" => CLIPBOARD,
        "pings" => PINGS,
        "ai" => AI,
        "system" => SYSTEM,
        "status" => STATUS,
        "tasks" => TASKS,
        "workspaces" => WORKSPACES,
        "launcher" => LAUNCHER,
        "custom" => CUSTOM,
        "mod" => MOD,
        _ => &[],
    }
}

const MOD: &[Field] = &[
    field("mod", "Mod", "The name of its folder in the Mods folder", Kind::Text("builds"), ""),
    field(
        "options",
        "Its options",
        "Handed to the Mod as they are; its description says which it knows",
        Kind::Map("Name", "Value"),
        "",
    ),
];
const CLOCK: &[Field] = &[field(
    "format",
    "Format",
    "Windows' date and time letters, such as HH:mm:ss or h:mm tt. Text goes in single quotes.",
    Kind::Text("HH:mm  ddd d MMM"),
    "",
)];
const MEDIA: &[Field] = &[
    field("bars", "Moving bars", "Beside what plays; for show only", Kind::Switch, "true"),
    field("lyrics", "Lyrics", "Online: sends the artist, title, album and length to lrclib.net", Kind::Switch, "false"),
];
const CALENDAR: &[Field] = &[
    field(
        "links",
        "Calendars",
        "Online: ICS addresses, fetched from their servers",
        Kind::Words("https://example.com/basic.ics"),
        "[]",
    ),
    field("every", "Fetch them every", "At least 1m", Kind::Text("15m"), "\"15m\""),
];
const WEATHER: &[Field] = &[
    field(
        "place",
        "Place",
        "Online: open-meteo.com is asked about it. A city, one in a region, or 50.06, 19.94.",
        Kind::Text("Springfield, Illinois"),
        "",
    ),
    field("units", "Units", "", Kind::Pick(&[("celsius", "Celsius"), ("fahrenheit", "Fahrenheit")]), "\"celsius\""),
    field("every", "Fetch it every", "At least 10m", Kind::Text("30m"), "\"30m\""),
];
const WORLD: &[Field] = &[field(
    "places",
    "Places",
    "Large cities; the Bar shows the first two. For a name of your own, write Ana = Lisbon.",
    Kind::Words("Tokyo"),
    "[\"London\", \"New York\", \"Tokyo\"]",
)];
const NOTES: &[Field] = &[field(
    "folder",
    "Folder",
    "Where the notes are, as .md and .txt files. Left out, Mochi keeps them itself.",
    Kind::Text("C:\\Users\\Ana\\Notes"),
    "",
)];
const CAPTURE: &[Field] = &[
    field("folder", "Folder", "Left out, Windows' Screenshots", Kind::Text("D:\\Screenshots"), ""),
    field("copy", "Copy too", "Puts each picture on the clipboard as well", Kind::Switch, "true"),
];
const WALLPAPERS: &[Field] = &[
    field("folder", "Folder", "Left out, the pictures that come with Windows", Kind::Text("D:\\Wallpapers"), ""),
    field("every", "A new one every", "At least 1m; left out, only when you ask", Kind::Text("24h"), ""),
    field("shuffle", "In any order", "Else by name", Kind::Switch, "false"),
];
const MIRROR: &[Field] = &[
    field("camera", "Camera", "Part of its name; left out, the first one", Kind::Text("Logitech"), ""),
    field("flip", "Like a mirror", "Off shows you as others see you", Kind::Switch, "true"),
];
const TIMERS: &[Field] = &[
    field("focus", "Focus", "1m to 4h", Kind::Text("25m"), "\"25m\""),
    field("short_break", "Short break", "", Kind::Text("5m"), "\"5m\""),
    field("long_break", "Long break", "", Kind::Text("15m"), "\"15m\""),
    field("rounds", "Sessions before a long break", "", number(1.0, 12.0, 1.0, ""), "4"),
];
const CLIPBOARD: &[Field] = &[
    field("keep", "Entries kept", "Pinned ones do not count", number(1.0, 500.0, 10.0, ""), "50"),
    field(
        "secrets",
        "From password managers",
        "",
        Kind::Pick(&[("skip", "Skip"), ("encrypt", "Keep hidden")]),
        "\"skip\"",
    ),
    field("save", "Keep after a restart", "Encrypted for your Windows user", Kind::Switch, "false"),
];
const PINGS: &[Field] = &[
    field("keep", "Notifications kept", "As history", number(1.0, 500.0, 10.0, ""), "100"),
    field("save", "Keep after a restart", "Encrypted for your Windows user", Kind::Switch, "false"),
    field("quiet_hours", "Quiet hours", "Nothing pops up then", Kind::Text("22:00-07:00"), ""),
    field("quiet_in_focus", "Quiet while you focus", "In a focus session of the timers", Kind::Switch, "true"),
    field("quiet_in_fullscreen", "Quiet in fullscreen", "Games, films and presentations", Kind::Switch, "true"),
];
const AI: &[Field] = &[field(
    "period",
    "The Bar shows",
    "How much of the limit is used",
    Kind::Pick(&[("5h", "Five hours"), ("week", "The week")]),
    "\"5h\"",
)];
const SYSTEM: &[Field] = &[
    field(
        "show",
        "The Bar shows",
        "Open, it shows all of them. Temperature is the graphics card's; disk is how full Windows' drive is.",
        Kind::Several(&[
            ("cpu", "Processor"),
            ("memory", "Memory"),
            ("network", "Network"),
            ("gpu", "Graphics"),
            ("temperature", "Temperature"),
            ("disk", "Disk"),
        ]),
        "[\"cpu\", \"memory\"]",
    ),
    field("every", "Measure every", "At least 500ms", Kind::Text("2s"), "\"2s\""),
];
const STATUS: &[Field] = &[
    field(
        "tiles",
        "Tiles",
        "Those this PC has no use for stay away",
        Kind::Several(&[
            ("wifi", "Wi-Fi"),
            ("bluetooth", "Bluetooth"),
            ("vpn", "VPN"),
            ("hotspot", "Hotspot"),
            ("airplane", "Airplane"),
            ("night_light", "Night light"),
            ("dark", "Dark mode"),
            ("projection", "Project"),
            ("power_mode", "Power mode"),
            ("keep_awake", "Keep awake"),
        ]),
        "[\"wifi\", \"bluetooth\", \"vpn\", \"hotspot\", \"airplane\", \"night_light\", \"dark\", \"projection\", \"power_mode\", \"keep_awake\"]",
    ),
    field(
        "sliders",
        "Sliders",
        "",
        Kind::Several(&[("volume", "Volume"), ("microphone", "Microphone"), ("brightness", "Brightness")]),
        "[\"volume\", \"microphone\", \"brightness\"]",
    ),
    field("custom", "Tiles of your own", "Each runs a command, an app or a link", Kind::Tiles, "[]"),
];
const TASKS: &[Field] = &[
    field("numbers", "Win+1 to Win+0", "Bring up or start the first ten apps", Kind::Switch, "true"),
    field("progress", "Badges and progress", "As apps give them to the taskbar", Kind::Switch, "true"),
    field("labels", "Window titles", "Beside the icons of running apps", Kind::Switch, "false"),
];
const WORKSPACES: &[Field] = &[field(
    "slots",
    "Numbers always there",
    "As dots while empty; with separate numbers, on each screen",
    Kind::Number { min: 1.0, max: 9.0, step: 1.0, unit: "", zero: None },
    "5",
)];
const LAUNCHER: &[Field] = &[
    field("opens", "Opens", "", Kind::Pick(&[("pop", "Pop"), ("box", "Box")]), "\"pop\""),
    field("text", "Words beside the icon", "", Kind::Text("Search"), ""),
    field("query", "Pop starts with", "Such as > for commands or / for files", Kind::Text(">"), ""),
];
const CUSTOM: &[Field] = &[
    field("source", "Command", "Its output is what the Bit shows", Kind::Text("pwsh -File vpn-status.ps1"), ""),
    field("file", "File", "Instead of a command", Kind::Text("C:\\builds\\status.txt"), ""),
    field("url", "Web address", "Online: instead of a command", Kind::Text("https://example.com/status"), ""),
    field("every", "Every", "At least 1s; left out, it runs once", Kind::Text("30s"), ""),
    field("text", "Text", "{output}, {line1}, or a field such as {name}", Kind::Text("{output}"), "\"{output}\""),
    field("icon", "Icon", "A Segoe Fluent Icons code or a character", Kind::Text("E705"), ""),
    field("tooltip", "Tooltip", "Like the text; else the first lines", Kind::Text("{output}"), ""),
    field("details", "Click lists the lines", "Else a click runs it again", Kind::Switch, "false"),
    field("title", "Name of its tab", "In the Blob", Kind::Text("VPN"), ""),
    field("live", "Show in the Blob", "While there is some text", Kind::Switch, "false"),
    field("peek", "Pop up in the Blob", "When the text changes", Kind::Switch, "false"),
];

/// The option at `path` (its table's names, then its key), with `kind_of` giving a Bit's kind.
pub fn find(path: &[String], kind_of: impl Fn(&str) -> String) -> Option<&'static Field> {
    let (key, table) = path.split_last()?;
    let table: Vec<&str> = table.iter().map(String::as_str).collect();
    let among = |fields: &'static [Field]| fields.iter().find(|field| field.key == key);
    match table[..] {
        ["glaze"] => among(LOOK).or_else(|| among(EFFECTS)),
        ["glaze", ..] => among(EFFECTS),
        ["bar", _] => among(BAR),
        ["blob"] => among(BLOB),
        ["puff"] => among(PUFF),
        ["pop"] => among(POP),
        ["pop", "web" | "snippets" | "scripts"] | ["snap", "screens"] => Some(&ENTRY),
        ["box"] => among(BOX),
        ["flip"] => among(FLIP),
        ["spread"] => among(SPREAD),
        ["snap"] => among(SNAP),
        ["snap", "layouts", _] => Some(&ZONE),
        ["fresh"] => among(FRESH),
        ["profile", _] => among(PROFILE),
        ["bit", id] => among(of_bit(&kind_of(id))).or_else(|| among(CLICKS)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use mochi_core::config::{Config, TEMPLATE};
    use mochi_core::edit;
    use toml::Value;

    use super::*;
    use crate::edits;

    const BUILDS: &str = "[bit.builds]\ntype = \"mod\"\nmod = \"x\"\n";
    const VPN: &str = "[bit.mine]\ntype = \"custom\"\nsource = \"x\"\n";

    /// The keys a table takes, from the parser's own message about one it does not know.
    fn keys_of(table: &str) -> Vec<String> {
        let blob = |id: &str| format!("[blob]\nbits = [\"{id}\"]\n");
        let text = match table.strip_prefix("bit.") {
            Some("mine") => format!("{}{VPN}zzz = 1\n", blob("mine")),
            Some("builds") => format!("{}{BUILDS}zzz = 1\n", blob("builds")),
            Some(id) => format!("{}[{table}]\nzzz = 1\n", blob(id)),
            None => format!("[{table}]\nzzz = 1\n"),
        };
        let error = edits::check(&text).unwrap_err();
        if error.contains("no options") {
            return Vec::new();
        }
        match error.split_once("known: ") {
            Some((_, known)) => known.split(", ").map(|key| key.trim_end_matches('.').to_string()).collect(),
            None => {
                let (_, known) = error.split_once("expected").unwrap_or_else(|| panic!("{table}: {error}"));
                known.split('`').skip(1).step_by(2).map(String::from).collect()
            }
        }
    }

    /// Every table with its options, and the keys Tune shows some other way than as a row.
    fn tables() -> Vec<(String, Vec<&'static Field>, &'static [&'static str])> {
        let all = |fields: &'static [Field]| fields.iter().collect::<Vec<_>>();
        let glaze = LOOK.iter().chain(EFFECTS).collect();
        let mut out = vec![
            ("bar.main".to_string(), all(BAR), &["left", "centre", "right"][..]),
            ("blob".into(), all(BLOB), &["bits", "priority", "mute"]),
            ("glaze".into(), glaze, &["bar", "bit", "blob", "pop", "puff"]),
            ("puff".into(), all(PUFF), &[]),
            ("pop".into(), all(POP), &[]),
            ("box".into(), all(BOX), &[]),
            ("flip".into(), all(FLIP), &[]),
            ("spread".into(), all(SPREAD), &[]),
            ("snap".into(), all(SNAP), &["layouts"]),
            ("fresh".into(), all(FRESH), &[]),
        ];
        for effects in ["glaze.bar.main", "glaze.bit.clock", "glaze.blob", "glaze.pop", "glaze.puff"] {
            out.push((effects.into(), all(EFFECTS), &[]));
        }
        for kind in mochi_bits::KINDS {
            let id = match kind.name {
                "custom" => "mine",
                "mod" => "builds",
                name => name,
            };
            out.push((format!("bit.{id}"), all(of_bit(kind.name)), &[]));
        }
        out
    }

    #[test]
    fn tune_has_every_option_the_shell_reads() {
        for (table, fields, elsewhere) in tables() {
            let mut known = keys_of(&table);
            known.retain(|key| !elsewhere.contains(&key.as_str()) && key != "type");
            let mut shown: Vec<String> = fields.iter().map(|field| field.key.to_string()).collect();
            // A Bit's click options are read before its own.
            let clicks: Vec<&str> = CLICKS.iter().map(|field| field.key).collect();
            known.retain(|key| !clicks.contains(&key.as_str()));
            known.sort();
            shown.sort();
            assert_eq!(shown, known, "[{table}]");
        }
    }

    /// The template's commented-out options, by table.
    fn described() -> Vec<(String, String)> {
        let mut table = String::new();
        let mut out = Vec::new();
        for line in TEMPLATE.lines() {
            let Some(line) = line.strip_prefix('#').map(str::trim_start) else { continue };
            if let Some(name) = line.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
                table = name.0.to_string();
            } else if let Some((key, _)) = line.split_once(" = ")
                && !key.trim_matches('"').contains(|c: char| c.is_whitespace() || c == '`')
            {
                out.push((table.clone(), key.trim_matches('"').to_string()));
            }
        }
        out
    }

    #[test]
    fn the_template_describes_every_option() {
        let described = described();
        let has = |table: &str, key: &str| described.iter().any(|(t, k)| t == table && k == key);
        for (table, fields, elsewhere) in tables() {
            // One table shows all five effects; the others say they take the same.
            if table.starts_with("glaze.") && table != "glaze.bar.main" {
                continue;
            }
            let table = table.replace("bit.mine", "bit.vpn");
            for key in fields.iter().map(|field| field.key).chain(elsewhere.iter().copied()) {
                let own_table = described
                    .iter()
                    .any(|(t, _)| t.starts_with(&format!("{table}.{key}")) || *t == format!("{table}.{key}"));
                assert!(has(&table, key) || own_table, "[{table}] {key} is not in the template");
            }
        }
        for field in PROFILE {
            assert!(["laptop", "desk"].iter().any(|p| has(&format!("profile.{p}"), field.key)), "{}", field.key);
        }
        for field in CLICKS {
            assert!(has("bit.power", field.key), "[bit.power] {}", field.key);
        }
    }

    #[test]
    fn the_template_says_what_each_line_does() {
        let lines: Vec<&str> = TEMPLATE.lines().collect();
        let mut seen = 0;
        for (at, line) in lines.iter().enumerate() {
            let inner = line.trim_start_matches('#').trim_start();
            let table = inner.starts_with('[');
            let option = inner.split_once(" = ").is_some_and(|(key, _)| !key.contains(' ')) && !inner.starts_with('`');
            if !table && !option {
                continue;
            }
            seen += 1;
            // Words after it, or in the line above for one too long to have them.
            let prose = |line: &str| line.len() > 2 && !line.contains(" = ") && !line.starts_with("# [");
            let above = at > 0 && prose(lines[at - 1]);
            assert!(inner.contains("  # ") || above, "line {}: {line}", at + 1);
        }
        assert!(seen > 150, "{seen}");
        for kind in mochi_bits::KINDS.iter().filter(|kind| !["custom", "mod"].contains(&kind.name)) {
            let id = format!("  {}  ", kind.name);
            let listed = lines.iter().any(|line| line.starts_with("#   ") && line.contains(&id));
            assert!(listed, "{} is not in the list of Bits", kind.name);
        }
    }

    /// A text with `value` for `field` in `table`, and what that needs around it.
    fn with(table: &str, key: &str, value: &str) -> String {
        match table.strip_prefix("bit.") {
            Some("mine") if ["file", "url", "source"].contains(&key) => {
                format!("[blob]\nbits = [\"mine\"]\n[bit.mine]\ntype = \"custom\"\n{key} = {value}\n")
            }
            Some("mine") => format!("[blob]\nbits = [\"mine\"]\n{VPN}{key} = {value}\n"),
            Some("builds") if key == "mod" => {
                format!("[blob]\nbits = [\"builds\"]\n[bit.builds]\ntype = \"mod\"\n{key} = {value}\n")
            }
            Some("builds") => format!("[blob]\nbits = [\"builds\"]\n{BUILDS}{key} = {value}\n"),
            Some(id) => format!("[blob]\nbits = [\"{id}\"]\n[{table}]\n{key} = {value}\n"),
            None => format!("[{table}]\n{key} = {value}\n"),
        }
    }

    #[test]
    fn every_control_offers_what_the_shell_accepts() {
        for (table, fields, _) in tables() {
            for field in fields {
                let accepts = |value: &str| edits::check(&with(&table, field.key, value));
                let at = format!("[{table}] {}", field.key);
                if !field.default.is_empty() {
                    assert_eq!(accepts(field.default), Ok(()), "{at} at its default");
                }
                match field.kind {
                    Kind::Pick(options) | Kind::Colour(options) => {
                        for (value, _) in options {
                            assert_eq!(accepts(&edit::string(value)), Ok(()), "{at} = {value}");
                        }
                        assert!(accepts("\"nothing\"").is_err(), "{at}");
                    }
                    Kind::Several(options) => {
                        let all: Vec<&str> = options.iter().map(|(value, _)| *value).collect();
                        assert_eq!(accepts(&edit::strings(&all)), Ok(()), "{at}");
                    }
                    Kind::Number { min, max, zero, .. } => {
                        for value in [min, max] {
                            assert_eq!(accepts(&value.to_string()), Ok(()), "{at} = {value}");
                        }
                        assert!(accepts(&(max + 1.0).to_string()).is_err(), "{at} above {max}");
                        assert!(accepts(&(min - 1.0).to_string()).is_err(), "{at} below {min}");
                        assert_eq!(min > 0.0 && accepts("0").is_ok(), zero.is_some(), "{at} = 0");
                    }
                    Kind::Text(hint) => assert_eq!(accepts(&edit::string(hint)), Ok(()), "{at} = {hint}"),
                    _ => {}
                }
            }
        }
    }

    #[test]
    fn defaults_are_the_shells_own() {
        for (table, fields, _) in tables() {
            if table.starts_with("bit.") || table.starts_with("glaze.") {
                continue;
            }
            for field in fields.into_iter().filter(|field| !field.default.is_empty()) {
                let config = Config::parse(&with(&table, field.key, field.default)).unwrap();
                assert_eq!(config, Config::default(), "[{table}] {} = {}", field.key, field.default);
            }
        }
        for kind in mochi_bits::KINDS {
            for field in of_bit(kind.name).iter().filter(|field| !field.default.is_empty()) {
                let documented =
                    TEMPLATE.lines().skip_while(|line| !line.starts_with(&format!("# [bit.{}]", kind.name)));
                let line = documented.skip(1).find(|line| line.starts_with(&format!("# {} = ", field.key)));
                let Some(line) = line.filter(|_| !matches!(field.kind, Kind::Tiles) && kind.name != "custom") else {
                    continue;
                };
                let value = |text: &str| -> Value { text.parse::<toml::Table>().unwrap()[field.key].clone() };
                let default = value(&format!("{} = {}", field.key, field.default));
                assert_eq!(value(line.trim_start_matches("# ")), default, "[bit.{}] {}", kind.name, field.key);
            }
        }
    }

    #[test]
    fn every_place_finds_its_option() {
        let find = |path: &[&str]| {
            let path: Vec<String> = path.iter().map(|name| name.to_string()).collect();
            find(&path, |id| if id == "vpn" { "custom".into() } else { id.into() }).map(|field| field.key)
        };
        assert_eq!(find(&["bar", "work", "edge"]), Some("edge"));
        assert_eq!(find(&["bit", "vpn", "source"]), Some("source"));
        assert_eq!(find(&["bit", "clock", "on_click"]), Some("on_click"));
        assert_eq!(find(&["glaze", "bit", "vpn", "blur"]), Some("blur"));
        assert_eq!(find(&["glaze", "bit", "vpn", "font"]), None);
        assert_eq!(find(&["pop", "web", "gh"]), Some(""));
        assert_eq!(find(&["blob", "bits"]), None, "the tabs have a page of their own");
    }
}
