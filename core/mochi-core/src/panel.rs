//! The Panel's commands (`audio.*`, `network.*`, `bluetooth.*`, `display.*`, `power.mode`, `power.keep_awake`):
//! which service each goes to and what it asks for.

use crate::events::{Need, PowerMode, Projection, ServiceCommand};

/// The Panel's commands, with what they do, for `mochi commands`.
pub const COMMANDS: &[(&str, &str)] = &[
    ("audio.volume", "Set the default output's volume: 0 to 1"),
    ("audio.mute", "Mute the default output: on, off, or nothing to toggle"),
    ("audio.mic_volume", "Set the default microphone's volume: 0 to 1"),
    ("audio.mic_mute", "Mute the default microphone: on, off, or nothing to toggle"),
    ("audio.input", "Make a microphone the default: argument is its device id"),
    ("audio.app_volume", "Set an app's volume: its id, then 0 to 1"),
    ("audio.app_mute", "Mute an app: its id, then on, off, or nothing to toggle"),
    ("network.wifi", "Turn Wi-Fi on or off"),
    ("network.connect", "Connect to a Wi-Fi network: argument is its name (SSID)"),
    ("network.disconnect", "Disconnect from the Wi-Fi network"),
    ("network.vpn_connect", "Connect a VPN: argument is its name"),
    ("network.vpn_disconnect", "Disconnect a VPN: argument is its name"),
    ("network.hotspot", "Turn the mobile hotspot on or off"),
    ("network.airplane", "Turn airplane mode on or off"),
    ("bluetooth.power", "Turn Bluetooth on or off"),
    ("bluetooth.connect", "Connect a paired Bluetooth device: argument is its id"),
    ("bluetooth.disconnect", "Disconnect a Bluetooth device: argument is its id"),
    ("display.brightness", "Set a screen's brightness: its id, then 0 to 1"),
    ("display.night_light", "Turn night light on or off"),
    ("display.dark", "Turn dark mode on or off"),
    ("display.projection", "Use the screens as Win+P does: pc, duplicate, extend or second"),
    ("power.mode", "Set Windows' power mode: efficiency, balanced or performance"),
    ("power.keep_awake", "Keep the PC and screen awake (on) or let them sleep (off)"),
];

/// The service and request for Panel command `name` with `arg`; None when `name` is not one of them, an error
/// when its argument is wrong.
pub fn service_command(name: &str, arg: Option<&str>) -> Option<Result<(Need, ServiceCommand), String>> {
    if !COMMANDS.iter().any(|(n, _)| *n == name) {
        return None;
    }
    let arg = arg.map(str::trim).filter(|a| !a.is_empty());
    Some(parse(name, arg).map_err(|problem| format!("{name} {problem}")))
}

fn parse(name: &str, arg: Option<&str>) -> Result<(Need, ServiceCommand), &'static str> {
    use ServiceCommand as C;
    let text = || arg.map(str::to_string).ok_or("needs an argument");
    let fraction = |text: Option<&str>| -> Result<f32, &'static str> {
        let value: f32 = text.and_then(|t| t.parse().ok()).ok_or("needs a number from 0 to 1")?;
        Ok(value.clamp(0.0, 1.0))
    };
    let switch = |text: Option<&str>| -> Result<bool, &'static str> {
        match text {
            Some("on") => Ok(true),
            Some("off") => Ok(false),
            _ => Err("needs on or off"),
        }
    };
    let optional_switch = |text: Option<&str>| text.map(|t| switch(Some(t))).transpose();
    // An id, then a value: the id may hold spaces, the value is the last word.
    let split = || -> Result<(String, Option<&str>), &'static str> {
        let rest = arg.ok_or("needs an id")?;
        Ok(match rest.rsplit_once(char::is_whitespace) {
            Some((id, value)) => (id.trim().to_string(), Some(value)),
            None => (rest.to_string(), None),
        })
    };
    Ok(match name {
        "audio.volume" => (Need::Audio, C::SetVolume { input: false, level: fraction(arg)? }),
        "audio.mic_volume" => (Need::Audio, C::SetVolume { input: true, level: fraction(arg)? }),
        "audio.mute" => (Need::Audio, C::SetMute { input: false, muted: optional_switch(arg)? }),
        "audio.mic_mute" => (Need::Audio, C::SetMute { input: true, muted: optional_switch(arg)? }),
        "audio.input" => (Need::Audio, C::SetInput(text()?)),
        "audio.app_volume" => {
            let (id, value) = split()?;
            (Need::Audio, C::SetAppVolume(id, fraction(value)?))
        }
        "audio.app_mute" => {
            // A last word that is not on or off belongs to the id.
            let (id, muted) = match split()? {
                (id, Some(value @ ("on" | "off"))) => (id, Some(value == "on")),
                _ => (text()?, None),
            };
            (Need::Audio, C::SetAppMute(id, muted))
        }
        "network.wifi" => (Need::Network, C::WifiPower(switch(arg)?)),
        "network.connect" => (Need::Network, C::WifiConnect(text()?)),
        "network.disconnect" => (Need::Network, C::WifiDisconnect),
        "network.vpn_connect" => (Need::Network, C::VpnConnect(text()?)),
        "network.vpn_disconnect" => (Need::Network, C::VpnDisconnect(text()?)),
        "network.hotspot" => (Need::Network, C::Hotspot(switch(arg)?)),
        "network.airplane" => (Need::Network, C::Airplane(switch(arg)?)),
        "bluetooth.power" => (Need::Bluetooth, C::BluetoothPower(switch(arg)?)),
        "bluetooth.connect" => (Need::Bluetooth, C::BluetoothConnect(text()?)),
        "bluetooth.disconnect" => (Need::Bluetooth, C::BluetoothDisconnect(text()?)),
        "display.brightness" => {
            let (id, value) = split()?;
            (Need::Display, C::SetBrightness(id, (fraction(value)? * 100.0).round() as u8))
        }
        "display.night_light" => (Need::Display, C::NightLight(switch(arg)?)),
        "display.dark" => (Need::Display, C::DarkMode(switch(arg)?)),
        "display.projection" => {
            let mode = match arg {
                Some("pc") => Projection::PcOnly,
                Some("duplicate") => Projection::Duplicate,
                Some("extend") => Projection::Extend,
                Some("second") => Projection::SecondOnly,
                _ => return Err("needs pc, duplicate, extend or second"),
            };
            (Need::Display, C::SetProjection(mode))
        }
        "power.mode" => {
            let mode = match arg {
                Some("efficiency") => PowerMode::BestEfficiency,
                Some("balanced") => PowerMode::Balanced,
                Some("performance") => PowerMode::BestPerformance,
                _ => return Err("needs efficiency, balanced or performance"),
            };
            (Need::Power, C::SetPowerMode(mode))
        }
        "power.keep_awake" => (Need::Power, C::KeepAwake(switch(arg)?)),
        _ => unreachable!("every name in COMMANDS has a branch"),
    })
}

/// The argument word for a projection mode, as `display.projection` takes it.
pub fn projection_word(mode: Projection) -> &'static str {
    match mode {
        Projection::PcOnly => "pc",
        Projection::Duplicate => "duplicate",
        Projection::Extend => "extend",
        Projection::SecondOnly => "second",
    }
}

/// The argument word for a power mode, as `power.mode` takes it.
pub fn power_mode_word(mode: PowerMode) -> &'static str {
    match mode {
        PowerMode::BestEfficiency => "efficiency",
        PowerMode::Balanced => "balanced",
        PowerMode::BestPerformance => "performance",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ServiceCommand as C;

    fn ok(name: &str, arg: &str) -> (Need, ServiceCommand) {
        service_command(name, Some(arg)).expect("a Panel command").expect("a valid argument")
    }

    #[test]
    fn reads_values_ids_and_switches() {
        assert_eq!(ok("audio.volume", "0.42"), (Need::Audio, C::SetVolume { input: false, level: 0.42 }));
        assert_eq!(ok("audio.mic_volume", "7"), (Need::Audio, C::SetVolume { input: true, level: 1.0 }));
        assert_eq!(
            service_command("audio.mute", None),
            Some(Ok((Need::Audio, C::SetMute { input: false, muted: None })))
        );
        assert_eq!(ok("audio.mic_mute", "on"), (Need::Audio, C::SetMute { input: true, muted: Some(true) }));
        assert_eq!(ok("audio.app_volume", "{a b} 0.500"), (Need::Audio, C::SetAppVolume("{a b}".into(), 0.5)));
        assert_eq!(ok("audio.app_mute", "{a b} off"), (Need::Audio, C::SetAppMute("{a b}".into(), Some(false))));
        assert_eq!(ok("audio.app_mute", "{a b}"), (Need::Audio, C::SetAppMute("{a b}".into(), None)));
        assert_eq!(ok("network.connect", "My Home 5G"), (Need::Network, C::WifiConnect("My Home 5G".into())));
        assert_eq!(ok("network.wifi", "off"), (Need::Network, C::WifiPower(false)));
        assert_eq!(
            ok("display.brightness", "\\\\.\\DISPLAY1 0.333"),
            (Need::Display, C::SetBrightness("\\\\.\\DISPLAY1".into(), 33))
        );
        assert_eq!(ok("display.projection", "extend"), (Need::Display, C::SetProjection(Projection::Extend)));
        assert_eq!(ok("power.mode", "performance"), (Need::Power, C::SetPowerMode(PowerMode::BestPerformance)));
        assert_eq!(service_command("network.disconnect", None), Some(Ok((Need::Network, C::WifiDisconnect))));
    }

    #[test]
    fn says_what_is_wrong_and_leaves_other_commands_alone() {
        assert_eq!(service_command("power.lock", None), None);
        assert_eq!(service_command("network.wifi", Some("maybe")), Some(Err("network.wifi needs on or off".into())));
        assert_eq!(service_command("audio.volume", None), Some(Err("audio.volume needs a number from 0 to 1".into())));
        assert_eq!(
            service_command("display.brightness", Some("screen")),
            Some(Err("display.brightness needs a number from 0 to 1".into()))
        );
        for (name, _) in COMMANDS {
            // Every command answers, rightly or wrongly, without panicking.
            assert!(service_command(name, None).is_some());
        }
    }

    #[test]
    fn words_read_back() {
        for mode in [Projection::PcOnly, Projection::Duplicate, Projection::Extend, Projection::SecondOnly] {
            assert_eq!(ok("display.projection", projection_word(mode)).1, C::SetProjection(mode));
        }
        for mode in [PowerMode::BestEfficiency, PowerMode::Balanced, PowerMode::BestPerformance] {
            assert_eq!(ok("power.mode", power_mode_word(mode)).1, C::SetPowerMode(mode));
        }
    }
}
