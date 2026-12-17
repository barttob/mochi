//! The Network service's pure rules: one entry per Wi-Fi network, strongest first, and one per VPN name.

use mochi_core::events::{VpnConnection, WifiNetwork};

/// Windows' list as the Panel shows it: one entry per name (a network with a saved profile is listed twice),
/// keeping the best signal and what any entry knows; strongest first, then by name.
pub(crate) fn networks(listed: Vec<WifiNetwork>) -> Vec<WifiNetwork> {
    let mut merged: Vec<WifiNetwork> = Vec::with_capacity(listed.len());
    for network in listed {
        if network.ssid.is_empty() {
            continue;
        }
        match merged.iter_mut().find(|m| m.ssid == network.ssid) {
            Some(m) => {
                m.signal = m.signal.max(network.signal);
                m.secured |= network.secured;
                m.known |= network.known;
                m.connected |= network.connected;
            }
            None => merged.push(network),
        }
    }
    merged.sort_by(|a, b| b.signal.cmp(&a.signal).then_with(|| a.ssid.cmp(&b.ssid)));
    merged
}

/// One entry per VPN name (the user's and all users' phonebooks can share one), in Windows' order.
pub(crate) fn vpns(entries: impl IntoIterator<Item = (String, bool)>) -> Vec<VpnConnection> {
    let mut vpns: Vec<VpnConnection> = Vec::new();
    for (name, connected) in entries {
        match vpns.iter_mut().find(|v| v.name == name) {
            Some(v) => v.connected |= connected,
            None => vpns.push(VpnConnection { name, connected }),
        }
    }
    vpns
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(ssid: &str, signal: u8, known: bool, connected: bool) -> WifiNetwork {
        WifiNetwork { ssid: ssid.into(), signal, secured: true, known, connected }
    }

    #[test]
    fn a_network_listed_twice_becomes_one_with_the_best_of_both() {
        let merged = networks(vec![net("Home", 40, true, true), net("Home", 70, false, false)]);
        assert_eq!(merged, vec![net("Home", 70, true, true)]);
    }

    #[test]
    fn strongest_first_then_by_name() {
        let merged = networks(vec![
            net("Cafe", 90, false, false),
            net("Home", 30, true, true),
            net("Bus", 50, false, false),
            net("Attic", 50, false, false),
        ]);
        let names: Vec<_> = merged.iter().map(|n| n.ssid.as_str()).collect();
        assert_eq!(names, ["Cafe", "Attic", "Bus", "Home"]);
    }

    #[test]
    fn hidden_networks_are_left_out() {
        assert!(networks(vec![net("", 99, false, false)]).is_empty());
    }

    #[test]
    fn a_vpn_in_two_phonebooks_is_one_and_connected_if_either_is() {
        let list = vpns([("Work".to_string(), false), ("Lab".to_string(), false), ("Work".to_string(), true)]);
        assert_eq!(
            list,
            vec![
                VpnConnection { name: "Work".into(), connected: true },
                VpnConnection { name: "Lab".into(), connected: false }
            ]
        );
    }
}
