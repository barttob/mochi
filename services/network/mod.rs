//! The Network service: Wi-Fi, the cable, the internet connection, VPNs, the mobile hotspot and airplane mode, and
//! switching them, with Windows' own settings page whenever a switch does not work.
//!
//! Windows reports changes on its own threads; those only post a note to this service's thread, which reads the
//! state once per burst of notes and sends `Event::Network` when something differs. Wi-Fi networks in range are
//! listed after the first `Refresh` (opening the Panel scans). A VPN dial runs `rasdial` without a window and is
//! checked every half second until it ends; otherwise the thread sleeps until a note or command arrives.

mod logic;

use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use mochi_core::events::{Event, NetworkState, ServiceCommand, WifiState};
use mochi_windows::network::{self as net, Joining, Listing, NetworkWatcher};
use mochi_windows::shell;

use crate::worker::{Inbox, Wake, Worker};
use crate::{Service, Sink};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// How often a running VPN dial is checked.
const DIAL_CHECK: Duration = Duration::from_millis(500);

const WIFI_PAGE: &str = "ms-settings:network-wifi";
/// Windows' own list of networks, which asks for a password.
const NETWORKS_FLYOUT: &str = "ms-availablenetworks:";
const VPN_PAGE: &str = "ms-settings:network-vpn";
const HOTSPOT_PAGE: &str = "ms-settings:network-mobilehotspot";
const AIRPLANE_PAGE: &str = "ms-settings:network-airplanemode";

pub(crate) enum Note {
    Command(ServiceCommand),
    Changed,
}

pub(crate) struct Network(Worker<Note>);

impl Service for Network {
    fn command(&self, command: ServiceCommand) {
        self.0.post(Note::Command(command));
    }
}

pub(crate) fn start(sink: Sink) -> Network {
    Network(Worker::spawn("mochi-network", move |inbox| run(&inbox, &sink)))
}

/// What the thread remembers between reads.
#[derive(Default)]
struct Run {
    /// A `Refresh` asked for the networks in range.
    listing: bool,
    /// Windows refused the scan or the list.
    denied: bool,
    /// A VPN dial in progress.
    dial: Option<Child>,
}

fn run(inbox: &Inbox<Note>, sink: &Sink) {
    let poster = inbox.poster();
    let watcher = NetworkWatcher::start(move || poster.post(Note::Changed));
    let mut run = Run::default();
    let mut last: Option<NetworkState> = None;
    loop {
        let current = read(&watcher, &mut run);
        if last.as_ref() != Some(&current) {
            if !sink.send(Event::Network(current.clone())) {
                return;
            }
            last = Some(current);
        }
        // Wait for the next note, then take every note already queued so a burst costs one read.
        let mut wake = inbox.wait(run.dial.is_some().then_some(DIAL_CHECK));
        loop {
            match wake {
                Wake::Stop => return,
                Wake::Message(Note::Command(ServiceCommand::Refresh)) => {
                    run.listing = true;
                    run.denied = !watcher.scan();
                    last = None;
                }
                Wake::Message(Note::Command(command)) => act(&watcher, &mut run, command),
                Wake::Message(Note::Changed) | Wake::Timeout => {}
            }
            match inbox.try_next() {
                Some(next) => wake = next,
                None => break,
            }
        }
        check_dial(&mut run);
    }
}

fn read(watcher: &NetworkWatcher, run: &mut Run) -> NetworkState {
    let wifi = watcher.wifi().map(|reading| {
        let mut networks = Vec::new();
        if run.listing && reading.on {
            match watcher.networks() {
                Ok(Listing::Networks(listed)) => {
                    networks = logic::networks(listed);
                    run.denied = false;
                }
                Ok(Listing::Denied) => run.denied = true,
                // The adapter going away or restarting: the next change brings a fresh list.
                Err(_) => {}
            }
        }
        WifiState {
            on: reading.on,
            connected: reading.connected,
            signal: reading.signal,
            networks,
            list_denied: run.listing && run.denied,
        }
    });
    NetworkState {
        wifi,
        wired: net::wired(),
        internet: net::internet(),
        vpns: logic::vpns(net::vpns().into_iter().map(|v| (v.name, v.connected))),
        hotspot: net::hotspot(),
        airplane: net::airplane(),
    }
}

fn act(watcher: &NetworkWatcher, run: &mut Run, command: ServiceCommand) {
    match command {
        ServiceCommand::WifiPower(on) => {
            if net::set_wifi_power(on).is_err() {
                settings(WIFI_PAGE);
            }
        }
        ServiceCommand::WifiConnect(ssid) => {
            if !matches!(watcher.connect(&ssid), Ok(Joining::Started)) && shell::open(NETWORKS_FLYOUT).is_err() {
                settings(WIFI_PAGE);
            }
        }
        ServiceCommand::WifiDisconnect => {
            if watcher.disconnect().is_err() {
                settings(WIFI_PAGE);
            }
        }
        ServiceCommand::VpnConnect(name) => match dial(&name) {
            Some(child) => run.dial = Some(child),
            None => settings(VPN_PAGE),
        },
        ServiceCommand::VpnDisconnect(name) => {
            if net::vpn_hang_up(&name).is_err() {
                settings(VPN_PAGE);
            }
        }
        ServiceCommand::Hotspot(on) => {
            if net::set_hotspot(on).is_err() {
                settings(HOTSPOT_PAGE);
            }
        }
        // Windows has no public way to switch airplane mode.
        ServiceCommand::Airplane(_) => settings(AIRPLANE_PAGE),
        // Other services' commands never come here.
        _ => {}
    }
}

/// Starts dialing the VPN called `name` with the credentials Windows saved for it; None when it is unknown or
/// `rasdial` cannot start.
fn dial(name: &str) -> Option<Child> {
    let entry = net::vpns().into_iter().find(|v| v.name == name)?;
    let root = std::env::var_os("SystemRoot")?;
    let rasdial = std::path::Path::new(&root).join(r"System32\rasdial.exe");
    Command::new(rasdial)
        .arg(&entry.name)
        .arg(format!("/PHONEBOOK:{}", entry.phonebook))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()
}

/// Ends a finished dial; one that failed (no saved password, server refused) opens the VPN page.
fn check_dial(run: &mut Run) {
    let Some(child) = &mut run.dial else { return };
    match child.try_wait() {
        Ok(None) => {}
        Ok(Some(status)) => {
            if !status.success() {
                settings(VPN_PAGE);
            }
            run.dial = None;
        }
        Err(_) => run.dial = None,
    }
}

/// Opens Windows' settings page where the user can do what a switch could not; nothing else is left to try.
fn settings(page: &str) {
    let _ = shell::open(page);
}
