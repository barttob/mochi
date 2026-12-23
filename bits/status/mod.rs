//! The status Bit: network, sound and battery on the Bar, and the Panel (quick settings tiles, sliders, session
//! buttons and pages for networks, devices and modes) when open.

mod config;
mod logic;
mod view;

use mochi_core::command::Action;
use mochi_core::events::{
    AppVolume, AudioDevice, AudioState, BluetoothDevice, BluetoothKind, BluetoothState, DisplayState, Event, Need,
    NetworkState, PowerMode, PowerState, Projection, ScreenBrightness, VolumeLevel, VpnConnection, WifiNetwork,
    WifiState,
};
use mochi_ui::Node;

use crate::bit::{Bit, BitContext, Kind};
use crate::options::{OptionError, Options};
use config::Config;
use logic::{Page, State};

pub const KIND: Kind = Kind {
    name: "status",
    summary: "Network, sound and battery, and the Panel: quick settings tiles, volume and brightness, session buttons",
    create,
    sample,
};

/// Every page's name, as `bit.<id>.page` takes it.
pub const PAGES: [&str; 7] = ["wifi", "bluetooth", "vpn", "projection", "power_mode", "sound", "brightness"];

/// How much one wheel notch on the pill changes the volume.
const WHEEL_STEP: f32 = 0.02;

fn sample() -> Vec<Event> {
    let net = |ssid: &str, signal, secured, connected| WifiNetwork {
        ssid: ssid.into(),
        signal,
        secured,
        known: connected,
        connected,
    };
    let device = |id: &str, name: &str, kind, connected, battery| BluetoothDevice {
        id: id.into(),
        name: name.into(),
        kind,
        connected,
        battery,
    };
    let audio = |id: &str, name: &str| AudioDevice { id: id.into(), name: name.into() };
    let level = |level, muted| VolumeLevel { level, muted };
    vec![
        Event::Network(NetworkState {
            wifi: Some(WifiState {
                on: true,
                connected: Some("Home 5G".into()),
                signal: 82,
                networks: vec![
                    net("Home 5G", 82, true, true),
                    net("Café Guest", 64, false, false),
                    net("NETGEAR-7C", 38, true, false),
                ],
                list_denied: false,
            }),
            wired: false,
            internet: true,
            vpns: vec![VpnConnection { name: "Work".into(), connected: false }],
            hotspot: Some(false),
            airplane: Some(false),
        }),
        Event::Bluetooth(BluetoothState {
            radio: Some(true),
            devices: vec![
                device("bt-1", "WH-1000XM4", BluetoothKind::Audio, true, Some(70)),
                device("bt-2", "MX Keys", BluetoothKind::Input, false, None),
                device("bt-3", "Pixel 8", BluetoothKind::Phone, false, None),
            ],
        }),
        Event::Display(DisplayState {
            screens: vec![
                ScreenBrightness { id: "internal".into(), name: "Built-in display".into(), internal: true, level: 70 },
                ScreenBrightness {
                    id: "\\\\.\\DISPLAY2".into(),
                    name: "DELL U2720Q".into(),
                    internal: false,
                    level: 40,
                },
            ],
            night_light: Some(false),
            dark: true,
            projection: Some(Projection::Extend),
        }),
        Event::Audio(AudioState {
            devices: vec![audio("{speakers}", "Speakers (Realtek(R) Audio)"), audio("{headphones}", "WH-1000XM4")],
            default: Some("{speakers}".into()),
            inputs: vec![audio("{array}", "Microphone Array"), audio("{headset}", "Headset Microphone")],
            default_input: Some("{array}".into()),
            output: Some(level(0.42, false)),
            input: Some(level(0.8, false)),
            apps: vec![
                AppVolume { id: "spotify".into(), name: "Spotify".into(), volume: level(0.7, false) },
                AppVolume { id: "firefox".into(), name: "Firefox".into(), volume: level(1.0, true) },
            ],
        }),
        Event::Power(PowerState {
            on_battery: true,
            battery_percent: Some(76),
            charging: false,
            saver: false,
            mode: Some(PowerMode::Balanced),
            keep_awake: false,
        }),
        Event::Output { key: "status:tile1".into(), result: Ok("on\n".into()) },
    ]
}

fn create(options: &Options, ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    let config = Config::read(options)?;
    let state = State { custom: vec![None; config.custom.len()], ..State::default() };
    Ok(Box::new(Status { id: ctx.id.to_string(), config, state, page: None }))
}

struct Status {
    id: String,
    config: Config,
    state: State,
    /// The page shown instead of the grid. Opening the Panel always starts on the grid.
    page: Option<Page>,
}

/// Replaces `slot` with `value` when they differ; true when it did.
fn set<T: PartialEq + Clone>(slot: &mut Option<T>, value: &T) -> bool {
    if slot.as_ref() == Some(value) {
        return false;
    }
    *slot = Some(value.clone());
    true
}

impl Status {
    fn custom_result(&mut self, key: &str, result: &Result<String, String>) -> bool {
        let Some(n) = key.strip_prefix(self.id.as_str()).and_then(|k| k.strip_prefix(":tile")) else { return false };
        let Some(slot) = n.parse::<usize>().ok().and_then(|n| self.state.custom.get_mut(n.wrapping_sub(1))) else {
            return false;
        };
        let value = result.as_deref().ok().and_then(logic::parse_switch);
        let changed = *slot != value;
        *slot = value;
        changed
    }
}

impl Bit for Status {
    fn title(&self) -> String {
        "Panel".into()
    }

    fn needs(&self) -> Vec<Need> {
        logic::needs(&self.config, &self.id)
    }

    fn update(&mut self, event: &Event) -> bool {
        let state = &mut self.state;
        let changed = match event {
            Event::Network(network) => set(&mut state.network, network),
            Event::Bluetooth(bluetooth) => set(&mut state.bluetooth, bluetooth),
            Event::Display(display) => set(&mut state.display, display),
            Event::Audio(audio) => set(&mut state.audio, audio),
            Event::Power(power) => set(&mut state.power, power),
            Event::Output { key, result } => return self.custom_result(key, result),
            Event::Command(invocation) if invocation.name == format!("bit.{}.open", self.id) => {
                return self.page.take().is_some();
            }
            _ => return false,
        };
        // Losing a device returns to the grid. Reconnecting it should not reopen its page over the user's work.
        if changed && self.page.is_some_and(|page| !state.has_page(page)) {
            self.page = None;
        }
        changed
    }

    fn closed(&self) -> Node {
        view::closed(&self.state)
    }

    fn open(&self) -> Option<Node> {
        Some(view::open(&self.state, &self.config, &self.id, self.page))
    }

    fn tooltip(&self) -> Option<String> {
        let text = self.state.tooltip();
        (!text.is_empty()).then_some(text)
    }

    fn command(&mut self, name: &str, arg: Option<&str>) -> bool {
        let page = match name {
            "page" => match arg.and_then(Page::parse) {
                Some(page) if self.state.has_page(page) => Some(page),
                _ => return false,
            },
            "back" => None,
            _ => return false,
        };
        let changed = self.page != page;
        self.page = page;
        changed
    }

    fn wheel(&self, steps: i32) -> Option<Action> {
        let level = self.state.audio.as_ref()?.output?.level;
        let next = (level + steps as f32 * WHEEL_STEP).clamp(0.0, 1.0);
        Some(logic::with_arg("audio.volume", &format!("{next:.2}")))
    }

    fn refresh_on_open(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use mochi_core::command::Invocation;

    use super::*;

    fn bit(options: &str) -> Box<dyn Bit> {
        let locale = mochi_core::time::LocaleNames::english();
        let context = BitContext { id: "status", locale: &locale };
        let mut bit = create(&toml::from_str(options).unwrap(), &context).unwrap();
        for event in sample() {
            bit.update(&event);
        }
        bit
    }

    fn command(text: &str) -> String {
        text.to_string()
    }

    /// What each control does, written as in mochi.toml (a slider as its command).
    fn does(node: &Node) -> Vec<String> {
        node.actions()
            .into_iter()
            .map(|action| match action {
                Action::Command(invocation) => invocation.to_string(),
                Action::Open(text) | Action::Run(text) => text,
            })
            .collect()
    }

    #[test]
    fn closed_look_and_tooltip() {
        let bit = bit("");
        assert_eq!(bit.closed().texts(), ["76%"]);
        assert_eq!(bit.tooltip().as_deref(), Some("Wi-Fi Home 5G (82%)\nVolume 42%\nBattery 76%"));
        assert_eq!(bit.wheel(1), Some(Action::Command(Invocation::parse("audio.volume 0.44"))));
        assert!(bit.refresh_on_open());
    }

    #[test]
    fn grid_sliders_and_footer() {
        let open = bit("").open().unwrap();
        let texts = open.texts();
        for name in ["Wi-Fi", "Bluetooth", "VPN", "Hotspot", "Airplane", "Night", "Dark"] {
            assert!(texts.contains(&name), "{name} in {texts:?}");
        }
        assert!(texts.contains(&"Home 5G") && texts.contains(&"WH-1000XM4"));
        let mut labels = Vec::new();
        open.visit(&mut |node| {
            if let Node::Button { label, .. } = node {
                labels.push(label.clone());
            }
        });
        assert!(labels.contains(&"Project: Extend".to_string()), "small tiles say their state to a screen reader");
        let actions = does(&open);
        for expected in [
            "network.wifi off",
            "bit.status.page wifi",
            "bluetooth.power off",
            "network.vpn_connect Work",
            "network.hotspot on",
            "display.dark off",
            "bit.status.page projection",
            "bit.status.page power_mode",
            "power.keep_awake on",
            "audio.mute on",
            "audio.volume",
            "bit.status.page sound",
            "audio.mic_volume",
            "display.brightness internal",
            "bit.status.page brightness",
            "power.lock",
            "power.signout",
        ] {
            assert!(actions.contains(&command(expected)), "{expected} in {actions:?}");
        }
        assert!(actions.contains(&"ms-settings:".to_string()));
    }

    #[test]
    fn options_choose_tiles_and_sliders() {
        let open = bit("tiles = [\"dark\"]\nsliders = [\"microphone\"]").open().unwrap();
        let actions = does(&open);
        assert!(actions.contains(&command("display.dark off")));
        assert!(!actions.contains(&command("network.wifi off")));
        assert!(actions.contains(&command("audio.mic_volume")) && !actions.contains(&command("audio.volume")));
    }

    #[test]
    fn pages_open_go_back_and_reset() {
        let mut bit = bit("");
        assert!(bit.command("page", Some("wifi")));
        assert!(!bit.command("page", Some("wifi")));
        let wifi = bit.open().unwrap();
        assert!(wifi.texts().contains(&"Café Guest"));
        let actions = does(&wifi);
        assert!(actions.contains(&command("network.disconnect")));
        assert!(actions.contains(&command("network.connect Café Guest")));
        assert!(actions.contains(&command("bit.status.refresh")));
        assert!(actions.contains(&command("bit.status.back")));
        assert!(actions.contains(&"ms-settings:network-wifi".to_string()));

        assert!(bit.command("page", Some("bluetooth")));
        let actions = does(&bit.open().unwrap());
        assert!(actions.contains(&command("bluetooth.disconnect bt-1")));
        assert!(actions.contains(&command("bluetooth.connect bt-3")));

        assert!(bit.command("page", Some("sound")));
        let actions = does(&bit.open().unwrap());
        for expected in [
            "media.output {headphones}",
            "audio.input {headset}",
            "audio.app_volume spotify",
            "audio.app_mute spotify on",
            "audio.app_mute firefox off",
        ] {
            assert!(actions.contains(&command(expected)), "{expected} in {actions:?}");
        }
        assert!(actions.contains(&"ms-settings:apps-volume".to_string()));

        assert!(bit.command("page", Some("projection")));
        assert!(does(&bit.open().unwrap()).contains(&command("display.projection duplicate")));
        assert!(bit.command("page", Some("power_mode")));
        assert!(does(&bit.open().unwrap()).contains(&command("power.mode performance")));
        assert!(bit.command("page", Some("brightness")));
        assert!(does(&bit.open().unwrap()).contains(&command("display.brightness \\\\.\\DISPLAY2")));

        assert!(!bit.command("page", Some("toaster")));
        assert!(bit.command("back", None));
        assert!(!bit.command("back", None));
        assert!(bit.command("page", Some("vpn")));
        assert!(bit.update(&Event::Command(Invocation::new("bit.status.open"))), "opening starts on the grid");
        assert!(bit.open().unwrap().texts().contains(&"Night"));
        assert!(!bit.update(&Event::Command(Invocation::new("bit.status.open"))));

        // A page for something the PC lacks is not shown.
        let mut bare = super::tests::bit("");
        bare.update(&Event::Bluetooth(BluetoothState::default()));
        assert!(!bare.command("page", Some("bluetooth")));
        for page in PAGES {
            assert_eq!(Page::parse(page).map(Page::name), Some(page));
        }
    }

    #[test]
    fn wifi_page_explains_a_denied_list() {
        let mut bit = bit("");
        let mut network = match &sample()[0] {
            Event::Network(network) => network.clone(),
            _ => unreachable!(),
        };
        let wifi = network.wifi.as_mut().unwrap();
        wifi.networks.clear();
        wifi.list_denied = true;
        assert!(bit.update(&Event::Network(network)));
        bit.command("page", Some("wifi"));
        let open = bit.open().unwrap();
        assert!(open.texts().contains(&"Home 5G"), "the network in use shows without the list");
        assert!(!open.texts().contains(&"Connected · Open"), "security is unknown without a scan");
        assert!(does(&open).contains(&"ms-settings:privacy-location".to_string()));
    }

    #[test]
    fn wifi_shows_a_long_scan_without_duplicating_the_current_network() {
        let mut bit = bit("");
        let networks = (0..15)
            .map(|i| WifiNetwork {
                ssid: format!("Cafe {i}"),
                signal: 80,
                secured: true,
                known: false,
                connected: false,
            })
            .collect();
        let wifi = WifiState { on: true, connected: Some("Cafe 3".into()), networks, ..WifiState::default() };
        bit.update(&Event::Network(NetworkState { wifi: Some(wifi), ..NetworkState::default() }));
        bit.command("page", Some("wifi"));
        let open = bit.open().unwrap();
        assert_eq!(open.texts().iter().filter(|&&s| s == "Cafe 3").count(), 1);
        assert!(does(&open).contains(&command("network.connect Cafe 14")));
        assert!(!does(&open).contains(&command("network.connect Cafe 3")));
    }

    #[test]
    fn microphone_only_has_sound_settings_and_does_not_reopen_after_reconnecting() {
        let mut bit = bit("sliders = [\"microphone\"]");
        let microphone = Event::Audio(AudioState {
            input: Some(VolumeLevel { level: 0.73, muted: false }),
            inputs: vec![AudioDevice { name: "USB microphone".into(), id: "mic".into() }],
            ..AudioState::default()
        });
        bit.update(&microphone);
        let grid = bit.open().unwrap();
        assert!(grid.texts().contains(&"73%"));
        assert!(does(&grid).contains(&command("bit.status.page sound")));
        assert!(bit.command("page", Some("sound")));
        assert!(does(&bit.open().unwrap()).contains(&command("audio.input mic")));
        bit.update(&Event::Audio(AudioState::default()));
        bit.update(&microphone);
        assert!(bit.open().unwrap().texts().contains(&"73%"));
    }

    #[test]
    fn custom_tiles_follow_their_check() {
        let mut bit = bit(concat!(
            "tiles = []\ncustom = [{ name = \"Work VPN\", glyph = \"shield\", on = \"vpn up\", off = \"vpn down\", ",
            "check = \"vpn state\", every = \"30s\" }]"
        ));
        assert!(does(&bit.open().unwrap()).contains(&"vpn down".to_string()), "the sample says on");
        let output = |key: &str, text: &str| Event::Output { key: key.into(), result: Ok(text.into()) };
        assert!(bit.update(&output("status:tile1", "off")));
        assert!(!bit.update(&output("status:tile1", "0")));
        assert!(!bit.update(&output("status:tile2", "on")), "no such tile");
        assert!(!bit.update(&output("other:tile1", "on")));
        assert!(does(&bit.open().unwrap()).contains(&"vpn up".to_string()));
        assert!(bit.update(&Event::Output { key: "status:tile1".into(), result: Err("exit code 1".into()) }));
        assert!(bit.open().unwrap().texts().contains(&"Work VPN …"), "unknown after a failed check");
    }
}
