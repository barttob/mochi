//! The power menu's entries and the battery text.

use mochi_core::events::PowerState;
use mochi_ui::glyph;

/// Glyph, label and command of every power menu entry, in menu order; the last opens Tune.
pub const ENTRIES: [(char, &str, &str); 7] = [
    (glyph::LOCK, "Lock", "power.lock"),
    (glyph::SLEEP, "Sleep", "power.sleep"),
    (glyph::HIBERNATE, "Hibernate", "power.hibernate"),
    (glyph::RESTART, "Restart", "power.restart"),
    (glyph::POWER, "Shut down", "power.shutdown"),
    (glyph::SIGN_OUT, "Sign out", "power.signout"),
    (glyph::SETTINGS, "Mochi settings", "tune.open"),
];

/// `76%`, with `⚡` while charging; None without a battery.
pub fn battery_text(state: &PowerState) -> Option<String> {
    let percent = state.battery_percent?;
    Some(if state.charging { format!("{percent}% ⚡") } else { format!("{percent}%") })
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
    fn battery() {
        let mut s = PowerState::default();
        assert_eq!(battery_text(&s), None);
        assert_eq!(tooltip(&s), "Power");
        s.battery_percent = Some(76);
        s.on_battery = true;
        assert_eq!(battery_text(&s).as_deref(), Some("76%"));
        assert_eq!(tooltip(&s), "Battery 76%");
        s.charging = true;
        s.on_battery = false;
        assert_eq!(battery_text(&s).as_deref(), Some("76% ⚡"));
        assert_eq!(tooltip(&s), "Battery 76%, charging");
    }
}
