//! The status Bit's decisions: which tiles show and what clicking them asks for, the glyphs for the state, which
//! pages there are, and what a custom tile's check says.

use mochi_core::command::{Action, Invocation};
use mochi_core::events::{
    AudioState, BluetoothKind, BluetoothState, DisplayState, Need, NetworkState, PowerMode, PowerState, Projection,
    Source, VolumeLevel,
};
use mochi_core::panel::{power_mode_word, projection_word};

use super::config::{Config, CustomTile};

/// Glyphs in Segoe Fluent Icons that `mochi_ui::glyph` does not have.
pub mod icon {
    pub const WIFI: char = '\u{E701}';
    pub const WIFI_3: char = '\u{E874}';
    pub const WIFI_2: char = '\u{E873}';
    pub const WIFI_1: char = '\u{E872}';
    pub const WIFI_OFF: char = '\u{EB5E}';
    pub const NO_NETWORK: char = '\u{F384}';
    pub const ETHERNET: char = '\u{E839}';
    pub const AIRPLANE: char = '\u{E709}';
    pub const VPN: char = '\u{E705}';
    pub const HOTSPOT: char = '\u{E704}';
    pub const BLUETOOTH: char = '\u{E702}';
    pub const NIGHT_LIGHT: char = '\u{E708}';
    pub const DARK: char = '\u{E793}';
    pub const PROJECTION: char = '\u{EBC6}';
    pub const POWER_MODE: char = '\u{EC48}';
    pub const KEEP_AWAKE: char = '\u{EC32}';
    pub const VOLUME_0: char = '\u{E992}';
    pub const VOLUME_1: char = '\u{E993}';
    pub const VOLUME_2: char = '\u{E994}';
    pub const VOLUME_3: char = '\u{E995}';
    pub const PHONE: char = '\u{E8EA}';
    pub const DEVICES: char = '\u{E772}';
    pub const CHECK: char = '\u{E73E}';
}

/// A built-in tile of the Panel's grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tile {
    Wifi,
    Bluetooth,
    Vpn,
    Hotspot,
    Airplane,
    NightLight,
    Dark,
    Projection,
    PowerMode,
    KeepAwake,
}

impl Tile {
    pub const ALL: [Tile; 10] = [
        Tile::Wifi,
        Tile::Bluetooth,
        Tile::Vpn,
        Tile::Hotspot,
        Tile::Airplane,
        Tile::NightLight,
        Tile::Dark,
        Tile::Projection,
        Tile::PowerMode,
        Tile::KeepAwake,
    ];

    /// Its name in mochi.toml's `tiles`.
    pub fn name(self) -> &'static str {
        match self {
            Tile::Wifi => "wifi",
            Tile::Bluetooth => "bluetooth",
            Tile::Vpn => "vpn",
            Tile::Hotspot => "hotspot",
            Tile::Airplane => "airplane",
            Tile::NightLight => "night_light",
            Tile::Dark => "dark",
            Tile::Projection => "projection",
            Tile::PowerMode => "power_mode",
            Tile::KeepAwake => "keep_awake",
        }
    }
}

/// A slider row under the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slider {
    Volume,
    Microphone,
    Brightness,
}

impl Slider {
    pub const ALL: [Slider; 3] = [Slider::Volume, Slider::Microphone, Slider::Brightness];

    /// Its name in mochi.toml's `sliders`.
    pub fn name(self) -> &'static str {
        match self {
            Slider::Volume => "volume",
            Slider::Microphone => "microphone",
            Slider::Brightness => "brightness",
        }
    }
}

/// A page of the Panel, shown instead of the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Wifi,
    Bluetooth,
    Vpn,
    Projection,
    PowerMode,
    Sound,
    Brightness,
}

impl Page {
    pub const ALL: [Page; 7] =
        [Page::Wifi, Page::Bluetooth, Page::Vpn, Page::Projection, Page::PowerMode, Page::Sound, Page::Brightness];

    /// Its name, as `bit.<id>.page` takes it.
    pub fn name(self) -> &'static str {
        match self {
            Page::Wifi => "wifi",
            Page::Bluetooth => "bluetooth",
            Page::Vpn => "vpn",
            Page::Projection => "projection",
            Page::PowerMode => "power_mode",
            Page::Sound => "sound",
            Page::Brightness => "brightness",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.name() == name)
    }

    pub fn title(self) -> &'static str {
        match self {
            Page::Wifi => "Wi-Fi",
            Page::Bluetooth => "Bluetooth",
            Page::Vpn => "VPN",
            Page::Projection => "Project",
            Page::PowerMode => "Power mode",
            Page::Sound => "Sound",
            Page::Brightness => "Brightness",
        }
    }

    /// What the button into it says to a screen reader.
    pub fn label(self) -> &'static str {
        match self {
            Page::Wifi => "Wi-Fi networks",
            Page::Bluetooth => "Bluetooth devices",
            Page::Vpn => "VPN connections",
            Page::Projection => "Projection modes",
            Page::PowerMode => "Power modes",
            Page::Sound => "Sound devices and apps",
            Page::Brightness => "Every screen's brightness",
        }
    }

    /// Windows' settings page for more, as its More settings link opens.
    pub fn settings(self) -> &'static str {
        match self {
            Page::Wifi => "ms-settings:network-wifi",
            Page::Bluetooth => "ms-settings:bluetooth",
            Page::Vpn => "ms-settings:network-vpn",
            Page::Projection | Page::Brightness => "ms-settings:display",
            Page::PowerMode => "ms-settings:powersleep",
            Page::Sound => "ms-settings:sound",
        }
    }
}

/// The projection modes, in Win+P's order, with their names.
pub const PROJECTIONS: [(Projection, &str); 4] = [
    (Projection::PcOnly, "PC screen only"),
    (Projection::Duplicate, "Duplicate"),
    (Projection::Extend, "Extend"),
    (Projection::SecondOnly, "Second screen only"),
];

/// The power modes, in Settings' order, with their names.
pub const POWER_MODES: [(PowerMode, &str); 3] = [
    (PowerMode::BestEfficiency, "Best power efficiency"),
    (PowerMode::Balanced, "Balanced"),
    (PowerMode::BestPerformance, "Best performance"),
];

/// What the services last said; None until they have.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub network: Option<NetworkState>,
    pub bluetooth: Option<BluetoothState>,
    pub display: Option<DisplayState>,
    pub audio: Option<AudioState>,
    pub power: Option<PowerState>,
    /// Each custom tile's state, from its check; None while unknown (or for a tile without one).
    pub custom: Vec<Option<bool>>,
}

/// A tile as the grid shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct TileLook {
    pub glyph: char,
    pub name: String,
    /// A short line under the name: the network, `Off`, `2 connected`.
    pub state: String,
    /// Accent-filled.
    pub on: bool,
    pub action: Action,
    /// A page with more, reached by the chevron beside the tile.
    pub page: Option<Page>,
}

/// `command on` or `command off`.
pub fn switch(command: &str, on: bool) -> Action {
    Action::Command(Invocation::with_arg(command, if on { "on" } else { "off" }))
}

pub fn with_arg(command: &str, arg: &str) -> Action {
    Action::Command(Invocation::with_arg(command, arg))
}

/// The Bit command that shows `page`.
pub fn page_action(id: &str, page: Page) -> Action {
    with_arg(&format!("bit.{id}.page"), page.name())
}

/// The key of custom tile `n` (from 1)'s check, as `Need::Output` and `Event::Output` carry it.
pub fn tile_key(id: &str, n: usize) -> String {
    format!("{id}:tile{n}")
}

/// What the Bit needs: networks, sound and power for its Bar look, the rest only for tiles and sliders that use it,
/// and each custom tile's check.
pub fn needs(config: &Config, id: &str) -> Vec<Need> {
    let mut needs = vec![Need::Network, Need::Audio, Need::Power];
    if config.tiles.contains(&Tile::Bluetooth) {
        needs.push(Need::Bluetooth);
    }
    let display = config.tiles.iter().any(|t| matches!(t, Tile::NightLight | Tile::Dark | Tile::Projection))
        || config.sliders.contains(&Slider::Brightness);
    if display {
        needs.push(Need::Display);
    }
    needs.extend(config.custom.iter().enumerate().filter_map(|(n, tile)| {
        let check = tile.check.clone()?;
        Some(Need::Output { key: tile_key(id, n + 1), source: Source::Command(check), every_ms: tile.every_ms })
    }));
    needs
}

/// What a check's output says: its first line `on`, `true`, `yes` or `1` is on; `off`, `false`, `no` or `0` is
/// off; anything else is unknown.
pub fn parse_switch(output: &str) -> Option<bool> {
    let line = output.lines().map(str::trim).find(|l| !l.is_empty())?.to_ascii_lowercase();
    match line.as_str() {
        "on" | "true" | "yes" | "1" => Some(true),
        "off" | "false" | "no" | "0" => Some(false),
        _ => None,
    }
}

pub fn signal_glyph(signal: u8) -> char {
    match signal {
        75.. => icon::WIFI,
        50.. => icon::WIFI_3,
        25.. => icon::WIFI_2,
        _ => icon::WIFI_1,
    }
}

pub fn volume_glyph(level: Option<VolumeLevel>) -> char {
    match level {
        None => mochi_ui::glyph::VOLUME_MUTE,
        Some(v) if v.muted => mochi_ui::glyph::VOLUME_MUTE,
        Some(v) if v.level <= 0.0 => icon::VOLUME_0,
        Some(v) if v.level < 0.34 => icon::VOLUME_1,
        Some(v) if v.level < 0.67 => icon::VOLUME_2,
        Some(_) => icon::VOLUME_3,
    }
}

/// The battery's glyph by tenths, charging and saver; None without a battery.
pub fn battery_glyph(power: &PowerState) -> Option<char> {
    let tenth = u32::from(power.battery_percent?.min(100)) / 10;
    let code = match (power.charging, power.saver) {
        (true, _) => match tenth {
            10 => 0xEA93,
            9 => 0xE83E,
            n => 0xE85A + n,
        },
        (false, true) => match tenth {
            9.. => 0xEA95,
            n => 0xE863 + n,
        },
        (false, false) => match tenth {
            10 => 0xE83F,
            n => 0xE850 + n,
        },
    };
    char::from_u32(code)
}

pub fn bluetooth_glyph(kind: BluetoothKind) -> char {
    match kind {
        BluetoothKind::Audio => mochi_ui::glyph::HEADPHONES,
        BluetoothKind::Input => mochi_ui::glyph::KEYBOARD,
        BluetoothKind::Phone => icon::PHONE,
        BluetoothKind::Other => icon::DEVICES,
    }
}

impl State {
    /// The network's glyph on the Bar: airplane, cable, Wi-Fi strength, Wi-Fi off or nothing; and whether it is
    /// dimmed (no internet).
    pub fn network_glyph(&self) -> (char, bool) {
        let Some(network) = &self.network else { return (icon::NO_NETWORK, true) };
        let wifi = network.wifi.as_ref();
        if network.airplane == Some(true) {
            return (icon::AIRPLANE, false);
        }
        let glyph = if network.wired {
            icon::ETHERNET
        } else if let Some(wifi) = wifi.filter(|w| w.connected.is_some()) {
            signal_glyph(wifi.signal)
        } else if wifi.is_some_and(|w| !w.on) {
            return (icon::WIFI_OFF, true);
        } else {
            return (icon::NO_NETWORK, true);
        };
        (glyph, !network.internet)
    }

    /// The name of a connected VPN.
    pub fn vpn(&self) -> Option<&str> {
        self.network.as_ref()?.vpns.iter().find(|v| v.connected).map(|v| v.name.as_str())
    }

    /// The tooltip: network, VPN, volume and battery, one per line.
    pub fn tooltip(&self) -> String {
        let mut lines = Vec::new();
        if let Some(network) = &self.network {
            let wifi = network.wifi.as_ref().and_then(|w| w.connected.as_ref().map(|ssid| (ssid, w.signal)));
            let mut line = if network.airplane == Some(true) {
                "Airplane mode".to_string()
            } else if network.wired {
                "Ethernet".to_string()
            } else if let Some((ssid, signal)) = wifi {
                format!("Wi-Fi {ssid} ({signal}%)")
            } else if network.wifi.as_ref().is_some_and(|w| !w.on) {
                "Wi-Fi off".to_string()
            } else {
                "Not connected".to_string()
            };
            if (network.wired || wifi.is_some()) && !network.internet {
                line.push_str(", no internet");
            }
            lines.push(line);
        }
        if let Some(vpn) = self.vpn() {
            lines.push(format!("VPN {vpn}"));
        }
        if let Some(output) = self.audio.as_ref().and_then(|a| a.output) {
            lines.push(match output.muted {
                true => "Sound muted".to_string(),
                false => format!("Volume {}%", (output.level * 100.0).round()),
            });
        }
        if let Some(power) = self.power.as_ref()
            && let Some(percent) = power.battery_percent
        {
            let mut line = format!("Battery {percent}%");
            if power.charging {
                line.push_str(", charging");
            }
            if power.saver {
                line.push_str(", saver on");
            }
            lines.push(line);
        }
        lines.join("\n")
    }

    /// Whether `page` has something to show.
    pub fn has_page(&self, page: Page) -> bool {
        let network = self.network.as_ref();
        let display = self.display.as_ref();
        match page {
            Page::Wifi => network.is_some_and(|n| n.wifi.is_some()),
            Page::Bluetooth => self.bluetooth.as_ref().is_some_and(|b| b.radio.is_some()),
            Page::Vpn => network.is_some_and(|n| !n.vpns.is_empty()),
            Page::Projection => display.is_some_and(|d| d.projection.is_some()),
            Page::PowerMode => self.power.as_ref().is_some_and(|p| p.mode.is_some()),
            Page::Sound => self.audio.as_ref().is_some_and(|a| a.output.is_some() || !a.devices.is_empty()),
            Page::Brightness => display.is_some_and(|d| !d.screens.is_empty()),
        }
    }

    /// Built-in tile `tile`, or None when this PC lacks it (or its service has not said yet).
    pub fn tile(&self, tile: Tile, id: &str) -> Option<TileLook> {
        let on_off = |on: bool| if on { "On" } else { "Off" }.to_string();
        let look = |glyph, name: &str, state: String, on, action, page| TileLook {
            glyph,
            name: name.to_string(),
            state,
            on,
            action,
            page,
        };
        let network = self.network.as_ref();
        let display = self.display.as_ref();
        Some(match tile {
            Tile::Wifi => {
                let wifi = network?.wifi.as_ref()?;
                let (glyph, state) = match (&wifi.connected, wifi.on) {
                    (_, false) => (icon::WIFI_OFF, "Off".to_string()),
                    (Some(ssid), true) => (signal_glyph(wifi.signal), ssid.clone()),
                    (None, true) => (icon::WIFI, "Not connected".to_string()),
                };
                look(glyph, "Wi-Fi", state, wifi.on, switch("network.wifi", !wifi.on), Some(Page::Wifi))
            }
            Tile::Bluetooth => {
                let bluetooth = self.bluetooth.as_ref()?;
                let on = bluetooth.radio?;
                let connected: Vec<&str> =
                    bluetooth.devices.iter().filter(|d| d.connected).map(|d| d.name.as_str()).collect();
                let state = match (on, connected.as_slice()) {
                    (false, _) => "Off".to_string(),
                    (true, []) => "On".to_string(),
                    (true, [one]) => one.to_string(),
                    (true, many) => format!("{} connected", many.len()),
                };
                let action = switch("bluetooth.power", !on);
                look(icon::BLUETOOTH, "Bluetooth", state, on, action, Some(Page::Bluetooth))
            }
            Tile::Vpn => {
                let vpns = &network?.vpns;
                let connected = vpns.iter().find(|v| v.connected);
                let (state, action) = match (connected, vpns.as_slice()) {
                    (_, []) => return None,
                    (Some(vpn), _) => (vpn.name.clone(), with_arg("network.vpn_disconnect", &vpn.name)),
                    (None, [only]) => ("Not connected".to_string(), with_arg("network.vpn_connect", &only.name)),
                    // Which one to connect is a choice: the click shows them.
                    (None, _) => ("Not connected".to_string(), page_action(id, Page::Vpn)),
                };
                look(icon::VPN, "VPN", state, connected.is_some(), action, Some(Page::Vpn))
            }
            Tile::Hotspot => {
                let on = network?.hotspot?;
                look(icon::HOTSPOT, "Mobile hotspot", on_off(on), on, switch("network.hotspot", !on), None)
            }
            Tile::Airplane => {
                let on = network?.airplane?;
                look(icon::AIRPLANE, "Airplane mode", on_off(on), on, switch("network.airplane", !on), None)
            }
            Tile::NightLight => {
                let on = display?.night_light?;
                look(icon::NIGHT_LIGHT, "Night light", on_off(on), on, switch("display.night_light", !on), None)
            }
            Tile::Dark => {
                let on = display?.dark;
                look(icon::DARK, "Dark mode", on_off(on), on, switch("display.dark", !on), None)
            }
            Tile::Projection => {
                let mode = display?.projection?;
                let name = PROJECTIONS.iter().find(|(m, _)| *m == mode).map_or("", |(_, n)| *n);
                // Four choices, not a switch: the click shows them.
                look(icon::PROJECTION, "Project", name.to_string(), false, page_action(id, Page::Projection), None)
            }
            Tile::PowerMode => {
                let mode = self.power.as_ref()?.mode?;
                let name = match mode {
                    PowerMode::BestEfficiency => "Efficiency",
                    PowerMode::Balanced => "Balanced",
                    PowerMode::BestPerformance => "Performance",
                };
                look(icon::POWER_MODE, "Power mode", name.to_string(), false, page_action(id, Page::PowerMode), None)
            }
            Tile::KeepAwake => {
                let on = self.power.as_ref()?.keep_awake;
                look(icon::KEEP_AWAKE, "Keep awake", on_off(on), on, switch("power.keep_awake", !on), None)
            }
        })
    }

    /// Custom tile `n` (from 0): a switch shows its check's state, a button only its name.
    pub fn custom_tile(&self, n: usize, tile: &CustomTile) -> TileLook {
        let known = self.custom.get(n).copied().flatten();
        let on = known == Some(true);
        let state = match (&tile.check, known) {
            (None, _) => String::new(),
            (Some(_), Some(true)) => "On".into(),
            (Some(_), Some(false)) => "Off".into(),
            (Some(_), None) => "…".into(),
        };
        let action = match &tile.off {
            Some(off) if on => off.clone(),
            _ => tile.on.clone(),
        };
        TileLook { glyph: tile.glyph, name: tile.name.clone(), state, on, action, page: None }
    }

    /// Every tile the grid shows, in order: the chosen built-in ones this PC has, then the custom ones.
    pub fn tiles(&self, config: &Config, id: &str) -> Vec<TileLook> {
        let built_in = config.tiles.iter().filter_map(|&t| self.tile(t, id));
        built_in.chain(config.custom.iter().enumerate().map(|(n, t)| self.custom_tile(n, t))).collect()
    }
}

/// The argument of `display.projection` and `power.mode` for a choice, for the views.
pub fn projection_action(mode: Projection) -> Action {
    with_arg("display.projection", projection_word(mode))
}

pub fn power_mode_action(mode: PowerMode) -> Action {
    with_arg("power.mode", power_mode_word(mode))
}

#[cfg(test)]
mod tests {
    use mochi_core::events::{BluetoothDevice, VpnConnection, WifiState};

    use super::*;

    fn config(text: &str) -> Config {
        Config::read(&toml::from_str(text).unwrap()).unwrap()
    }

    fn wifi(on: bool, connected: Option<&str>) -> NetworkState {
        NetworkState {
            wifi: Some(WifiState { on, connected: connected.map(String::from), signal: 60, ..WifiState::default() }),
            internet: connected.is_some(),
            ..NetworkState::default()
        }
    }

    fn names(state: &State, config: &Config) -> Vec<String> {
        state.tiles(config, "status").into_iter().map(|t| t.name).collect()
    }

    #[test]
    fn needs_follow_tiles_and_sliders() {
        let all = needs(&config(""), "status");
        assert_eq!(all, [Need::Network, Need::Audio, Need::Power, Need::Bluetooth, Need::Display]);
        let few = needs(&config("tiles = [\"wifi\", \"keep_awake\"]\nsliders = [\"volume\"]"), "status");
        assert_eq!(few, [Need::Network, Need::Audio, Need::Power]);
        assert!(needs(&config("tiles = []\nsliders = [\"brightness\"]"), "s").contains(&Need::Display));
        let custom = needs(
            &config(concat!(
                "tiles = []\nsliders = []\n",
                "custom = [{ name = \"A\", on = \"a\" }, { name = \"B\", on = \"b\", check = \"c\" }]"
            )),
            "qs",
        );
        assert_eq!(
            custom[3..],
            [Need::Output { key: "qs:tile2".into(), source: Source::Command("c".into()), every_ms: 0 }],
            "only tiles with a check need one, keyed by their place"
        );
    }

    #[test]
    fn toggles_say_what_they_do() {
        let mut state = State { network: Some(wifi(true, Some("Home"))), ..State::default() };
        let tile = state.tile(Tile::Wifi, "status").unwrap();
        assert_eq!((tile.on, tile.state.as_str(), tile.page), (true, "Home", Some(Page::Wifi)));
        assert_eq!(tile.action, Action::Command(Invocation::with_arg("network.wifi", "off")));
        state.network = Some(wifi(false, None));
        let tile = state.tile(Tile::Wifi, "status").unwrap();
        assert_eq!((tile.on, tile.state.as_str(), tile.glyph), (false, "Off", icon::WIFI_OFF));
        assert_eq!(tile.action, switch("network.wifi", true));

        state.bluetooth = Some(BluetoothState {
            radio: Some(true),
            devices: vec![
                BluetoothDevice {
                    id: "a".into(),
                    name: "Buds".into(),
                    kind: BluetoothKind::Audio,
                    connected: true,
                    battery: Some(80),
                },
                BluetoothDevice {
                    id: "b".into(),
                    name: "Mouse".into(),
                    kind: BluetoothKind::Input,
                    connected: true,
                    battery: None,
                },
            ],
        });
        let tile = state.tile(Tile::Bluetooth, "status").unwrap();
        assert_eq!((tile.state.as_str(), tile.action.clone()), ("2 connected", switch("bluetooth.power", false)));

        state.display = Some(DisplayState { night_light: Some(false), dark: true, ..DisplayState::default() });
        assert_eq!(state.tile(Tile::NightLight, "s").unwrap().action, switch("display.night_light", true));
        assert_eq!(state.tile(Tile::Dark, "s").unwrap().action, switch("display.dark", false));
        state.power = Some(PowerState { keep_awake: true, ..PowerState::default() });
        assert_eq!(state.tile(Tile::KeepAwake, "s").unwrap().action, switch("power.keep_awake", false));
    }

    #[test]
    fn vpn_tile_connects_the_only_one_or_offers_a_choice() {
        let vpn = |name: &str, connected| VpnConnection { name: name.into(), connected };
        let mut network = NetworkState { vpns: vec![vpn("Work", false)], ..NetworkState::default() };
        let state = |network: &NetworkState| State { network: Some(network.clone()), ..State::default() };
        assert_eq!(state(&network).tile(Tile::Vpn, "s").unwrap().action, with_arg("network.vpn_connect", "Work"));
        network.vpns.push(vpn("Home", false));
        assert_eq!(state(&network).tile(Tile::Vpn, "s").unwrap().action, page_action("s", Page::Vpn));
        network.vpns[1].connected = true;
        let tile = state(&network).tile(Tile::Vpn, "s").unwrap();
        assert_eq!((tile.on, tile.action), (true, with_arg("network.vpn_disconnect", "Home")));
        assert_eq!(state(&network).vpn(), Some("Home"));
    }

    #[test]
    fn leaves_out_what_the_pc_lacks() {
        let all = config("");
        assert!(names(&State::default(), &all).is_empty(), "nothing before the services report");
        let state = State {
            network: Some(NetworkState::default()),
            bluetooth: Some(BluetoothState::default()),
            display: Some(DisplayState::default()),
            power: Some(PowerState::default()),
            ..State::default()
        };
        // No Wi-Fi adapter, Bluetooth, VPNs, hotspot, airplane switch, night light, second screen or power mode.
        assert_eq!(names(&state, &all), ["Dark mode", "Keep awake"]);
        let chosen = config("tiles = [\"keep_awake\", \"wifi\", \"dark\"]");
        let state = State { network: Some(wifi(true, None)), ..state };
        assert_eq!(names(&state, &chosen), ["Keep awake", "Wi-Fi", "Dark mode"], "in the order chosen");
    }

    #[test]
    fn choices_open_pages() {
        let state = State {
            display: Some(DisplayState { projection: Some(Projection::Extend), ..DisplayState::default() }),
            power: Some(PowerState { mode: Some(PowerMode::BestPerformance), ..PowerState::default() }),
            ..State::default()
        };
        let projection = state.tile(Tile::Projection, "qs").unwrap();
        assert_eq!((projection.state.as_str(), projection.action), ("Extend", page_action("qs", Page::Projection)));
        assert_eq!(page_action("qs", Page::Projection), Action::Command(Invocation::parse("bit.qs.page projection")));
        assert_eq!(state.tile(Tile::PowerMode, "qs").unwrap().state, "Performance");
        assert!(state.has_page(Page::Projection) && state.has_page(Page::PowerMode));
        assert!(!state.has_page(Page::Wifi) && !state.has_page(Page::Sound) && !state.has_page(Page::Brightness));
        for page in Page::ALL {
            assert_eq!(Page::parse(page.name()), Some(page));
            assert!(page.settings().starts_with("ms-settings:"));
        }
        assert_eq!(Page::parse("toaster"), None);
        assert_eq!(projection_action(Projection::PcOnly), Action::Command(Invocation::parse("display.projection pc")));
        assert_eq!(power_mode_action(PowerMode::Balanced), Action::Command(Invocation::parse("power.mode balanced")));
    }

    #[test]
    fn custom_tiles_read_their_check() {
        assert_eq!(parse_switch("on\n"), Some(true));
        assert_eq!(parse_switch("\n  True \nmore"), Some(true));
        assert_eq!(parse_switch("1"), Some(true));
        assert_eq!(parse_switch("OFF"), Some(false));
        assert_eq!(parse_switch("0"), Some(false));
        assert_eq!(parse_switch("no"), Some(false));
        assert_eq!(parse_switch("connected to Work"), None);
        assert_eq!(parse_switch(""), None);
        let config = config(concat!(
            "custom = [{ name = \"VPN\", on = \"vpn up\", off = \"vpn down\", check = \"vpn state\" },",
            " { name = \"Lock\", on = \"power.lock\" }]"
        ));
        let mut state = State::default();
        let unknown = state.custom_tile(0, &config.custom[0]);
        assert_eq!((unknown.on, unknown.state.as_str(), unknown.action), (false, "…", Action::Run("vpn up".into())));
        state.custom = vec![Some(true), None];
        let on = state.custom_tile(0, &config.custom[0]);
        assert_eq!((on.on, on.state.as_str(), on.action), (true, "On", Action::Run("vpn down".into())));
        let button = state.custom_tile(1, &config.custom[1]);
        assert_eq!((button.on, button.state.as_str(), button.action), (false, "", Action::command("power.lock")));
    }

    #[test]
    fn glyphs_follow_the_state() {
        assert_eq!(State::default().network_glyph(), (icon::NO_NETWORK, true));
        let state = |network| State { network: Some(network), ..State::default() };
        let mut network = wifi(true, Some("Home"));
        network.wifi.as_mut().unwrap().signal = 90;
        assert_eq!(state(network.clone()).network_glyph(), (icon::WIFI, false));
        network.internet = false;
        assert_eq!(state(network.clone()).network_glyph(), (icon::WIFI, true), "dimmed without internet");
        network.wired = true;
        network.internet = true;
        assert_eq!(state(network.clone()).network_glyph(), (icon::ETHERNET, false));
        network.airplane = Some(true);
        assert_eq!(state(network).network_glyph(), (icon::AIRPLANE, false));
        assert_eq!(state(wifi(false, None)).network_glyph(), (icon::WIFI_OFF, true));
        assert_eq!(signal_glyph(30), icon::WIFI_2);

        assert_eq!(volume_glyph(Some(VolumeLevel { level: 0.5, muted: true })), mochi_ui::glyph::VOLUME_MUTE);
        assert_eq!(volume_glyph(Some(VolumeLevel { level: 0.5, muted: false })), icon::VOLUME_2);
        assert_eq!(volume_glyph(Some(VolumeLevel { level: 0.0, muted: false })), icon::VOLUME_0);

        let battery = |percent, charging, saver| PowerState {
            battery_percent: Some(percent),
            charging,
            saver,
            ..PowerState::default()
        };
        assert_eq!(battery_glyph(&PowerState::default()), None);
        assert_eq!(battery_glyph(&battery(100, false, false)), Some('\u{E83F}'));
        assert_eq!(battery_glyph(&battery(76, false, false)), Some('\u{E857}'));
        assert_eq!(battery_glyph(&battery(95, true, false)), Some('\u{E83E}'));
        assert_eq!(battery_glyph(&battery(5, true, false)), Some('\u{E85A}'));
        assert_eq!(battery_glyph(&battery(42, false, true)), Some('\u{E867}'));
    }

    #[test]
    fn tooltip_sums_up() {
        let state = State {
            network: Some(wifi(true, Some("Home"))),
            audio: Some(AudioState {
                output: Some(VolumeLevel { level: 0.42, muted: false }),
                ..AudioState::default()
            }),
            power: Some(PowerState { battery_percent: Some(76), charging: true, ..PowerState::default() }),
            ..State::default()
        };
        assert_eq!(state.tooltip(), "Wi-Fi Home (60%)\nVolume 42%\nBattery 76%, charging");
    }
}
