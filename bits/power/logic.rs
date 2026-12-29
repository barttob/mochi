//! The power menu's entries and the battery text.

use mochi_core::events::{PowerMode, PowerState};
use mochi_ui::{Tone, glyph};

/// Glyph, label and command of a power menu entry.
pub type Entry = (char, &'static str, &'static str);

/// The large buttons.
pub const MAIN: [Entry; 3] = [
    (glyph::SLEEP, "Sleep", "power.sleep"),
    (glyph::RESTART, "Restart", "power.restart"),
    (glyph::POWER, "Shut down", "power.shutdown"),
];

/// The small ones under them.
pub const OTHERS: [Entry; 3] = [
    (glyph::LOCK, "Lock", "power.lock"),
    (glyph::HIBERNATE, "Hibernate", "power.hibernate"),
    (glyph::SIGN_OUT, "Sign out", "power.signout"),
];

pub(crate) fn mode_name(mode: PowerMode) -> &'static str {
    match mode {
        PowerMode::BestEfficiency => "Efficiency",
        PowerMode::Balanced => "Balanced",
        PowerMode::BestPerformance => "Performance",
    }
}

/// Power and the Panel use the same Windows battery glyphs and low-charge threshold.
pub(crate) fn battery(power: &PowerState) -> Option<(char, u8, Tone)> {
    let percent = power.battery_percent?.min(100);
    let tenth = u32::from(percent) / 10;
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
    let tone = if power.on_battery && percent <= 20 { Tone::Warning } else { Tone::Normal };
    Some((char::from_u32(code)?, percent, tone))
}

pub fn tooltip(state: &PowerState) -> String {
    let Some(percent) = state.battery_percent else { return "Power".into() };
    let mut text = format!("Battery {percent}%");
    if state.charging {
        text.push_str(", charging");
    } else if !state.on_battery {
        text.push_str(", plugged in");
    }
    if state.saver {
        text.push_str(", battery saver on");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_levels_and_modes() {
        let reading = |percent, charging, saver| {
            battery(&PowerState {
                battery_percent: Some(percent),
                charging,
                on_battery: !charging,
                saver,
                ..Default::default()
            })
            .unwrap()
        };
        assert_eq!(reading(100, false, false).0, '\u{E83F}');
        assert_eq!(reading(76, false, false).0, '\u{E857}');
        assert_eq!(reading(95, true, false).0, '\u{E83E}');
        assert_eq!(reading(5, true, false), ('\u{E85A}', 5, Tone::Normal));
        assert_eq!(reading(42, false, true).0, '\u{E867}');
        assert_eq!(reading(20, false, false).2, Tone::Warning);
        assert_eq!(reading(21, false, false).2, Tone::Normal);
        let mut s = PowerState::default();
        assert_eq!(battery(&s), None);
        assert_eq!(tooltip(&s), "Power");
        s.battery_percent = Some(76);
        s.on_battery = true;
        assert_eq!(tooltip(&s), "Battery 76%");
        s.charging = true;
        s.on_battery = false;
        assert_eq!(tooltip(&s), "Battery 76%, charging");
    }
}
