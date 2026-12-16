//! Puff's decisions that need no window: what it asks of services and where the main Bar is.

use mochi_core::config::{Config, PuffConfig};
use mochi_core::events::{Need, PuffKind};

use crate::geometry::MainBar;

/// The Puff service for the kinds shown, keeping the volume keys only when volume pops up here and Windows' own
/// pop-up is to stay hidden; nothing when Puff is off.
pub fn needs(config: &PuffConfig) -> Vec<Need> {
    let kinds = config.kinds();
    if kinds.is_empty() {
        return Vec::new();
    }
    let volume_keys = config.hide_windows && kinds.contains(&PuffKind::Volume);
    vec![Need::Puff { kinds, volume_keys }]
}

/// The Bar named `main`, else the first one, if any.
pub fn main_bar(config: &Config) -> Option<MainBar> {
    let bar = config.bar.get("main").or_else(|| config.bar.values().next())?;
    let covers = if bar.reserve { 0.0 } else { bar.thickness.get_ref() + bar.margin.get_ref() };
    Some(MainBar { edge: bar.edge, covers })
}

#[cfg(test)]
mod tests {
    use mochi_core::config::{BarConfig, Edge};

    use super::*;

    fn shown(names: &[&str], hide_windows: bool) -> PuffConfig {
        let mut config = PuffConfig { hide_windows, ..PuffConfig::default() };
        config.show.retain(|name| names.contains(&name.get_ref().as_str()));
        config
    }

    #[test]
    fn keeps_the_volume_keys_only_while_volume_pops_up() {
        let all = PuffConfig::default();
        assert_eq!(needs(&all), vec![Need::Puff { kinds: PuffKind::ALL.to_vec(), volume_keys: true }]);
        let no_volume = shown(&["caps_lock", "battery"], true);
        let kinds = vec![PuffKind::CapsLock, PuffKind::Battery];
        assert_eq!(needs(&no_volume), vec![Need::Puff { kinds, volume_keys: false }]);
        let windows_too = shown(&["volume"], false);
        assert_eq!(needs(&windows_too), vec![Need::Puff { kinds: vec![PuffKind::Volume], volume_keys: false }]);
    }

    #[test]
    fn needs_nothing_when_off() {
        assert!(needs(&shown(&[], true)).is_empty());
    }

    #[test]
    fn finds_the_main_bar() {
        let mut config = Config::default();
        assert_eq!(main_bar(&config), Some(MainBar { edge: Edge::Top, covers: 0.0 }));
        let side = BarConfig { edge: Edge::Left, reserve: false, ..BarConfig::default() };
        config.bar.insert("aside".into(), side);
        assert_eq!(main_bar(&config).map(|b| b.edge), Some(Edge::Top));
        config.bar.remove("main");
        assert_eq!(main_bar(&config), Some(MainBar { edge: Edge::Left, covers: 36.0 }));
        config.bar.clear();
        assert_eq!(main_bar(&config), None);
    }
}
