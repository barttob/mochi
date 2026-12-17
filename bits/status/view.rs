//! The status Bit's looks: network, sound and battery glyphs on the Bar, and the Panel (tiles, sliders, footer and
//! pages) when open.

use mochi_core::command::Action;
use mochi_core::events::{AudioDevice, PowerState, ScreenBrightness, VolumeLevel, WifiNetwork, WifiState};
use mochi_glaze::TextSize;
use mochi_ui::{Align, ListItem, Node, Tone, glyph};

use super::config::Config;
use super::logic::{self, POWER_MODES, PROJECTIONS, Page, Slider, State, TileLook, icon, with_arg};

/// The Panel's content width; with a popover's padding it is about 360 DIPs wide.
const WIDTH: f32 = 330.0;
/// Three tiles and two grid gaps (half the default gap of 6) fill the width.
const TILE: f32 = 108.0;
/// A tile's chevron button, and the space between it and the tile's switch.
const CHEVRON: f32 = 32.0;
const SPLIT_GAP: f32 = 2.0;
/// A tile button's content height.
const TILE_HEIGHT: f32 = 28.0;
/// Buttons pad their content by this on each side (`mochi_ui::layout::BUTTON_PAD`).
const PAD: f32 = 8.0;
/// An icon button with a body-sized glyph: the glyph's box and the padding.
const ICON_BUTTON: f32 = 35.0;
const ROW_GAP: f32 = 6.0;
/// The most networks, devices and apps a page lists.
const MAX_ROWS: usize = 8;

/// A box `width` wide and no height: keeps a column or row at least that wide.
fn hstrut(width: f32) -> Node {
    Node::Row { children: vec![Node::Spacer(0.0), Node::Spacer(0.0)], gap: Some(width) }
}

/// A box `height` tall and no width.
fn vstrut(height: f32) -> Node {
    Node::Column { children: vec![Node::Spacer(0.0), Node::Spacer(0.0)], gap: Some(height), align: Align::Start }
}

/// `content` centred in a box of at least `width` by `height`.
fn boxed(width: f32, height: f32, content: Node) -> Node {
    let middle = Node::Row { children: vec![vstrut(height), content], gap: Some(0.0) };
    Node::Column { children: vec![hstrut(width), middle], gap: Some(0.0), align: Align::Centre }
}

/// `content` at least the Panel's width.
fn wide(content: Node) -> Node {
    Node::Column { children: vec![hstrut(WIDTH), content], gap: Some(0.0), align: Align::Start }
}

fn row(children: impl IntoIterator<Item = Node>, gap: f32) -> Node {
    Node::Row { children: children.into_iter().collect(), gap: Some(gap) }
}

fn caption(text: impl Into<String>, tone: Tone) -> Node {
    Node::text(text).size(TextSize::Caption).tone(tone).max_width(WIDTH).into()
}

fn button(content: Node, label: impl Into<String>, action: Action, filled: bool) -> Node {
    Node::Button { content: Box::new(content), action, label: label.into(), filled }
}

/// A tile's button: accent-filled when on, raised when off (a one-row list whose row is marked).
fn tile_button(content: Node, label: &str, action: Action, on: bool) -> Node {
    match on {
        true => button(content, label, action, true),
        false => Node::List(vec![ListItem { content, action: Some(action), label: label.into(), selected: true }]),
    }
}

pub fn closed(state: &State) -> Node {
    let (network, dim) = state.network_glyph();
    let mut children = vec![Node::icon_sized(network, TextSize::Body, if dim { Tone::Muted } else { Tone::Normal })];
    if state.vpn().is_some() {
        children.push(Node::icon_sized(icon::VPN, TextSize::Caption, Tone::Accent));
    }
    let output = state.audio.as_ref().and_then(|a| a.output);
    children.push(Node::icon_sized(logic::volume_glyph(output), TextSize::Body, Tone::Normal));
    if let Some(power) = &state.power
        && let (Some(glyph), Some(percent)) = (logic::battery_glyph(power), power.battery_percent)
    {
        children.push(Node::icon(glyph));
        children.push(Node::text(format!("{percent}%")).into());
    }
    Node::row(children)
}

/// The grid, the sliders and the footer; or `page` when it has something to show.
pub fn open(state: &State, config: &Config, id: &str, page: Option<Page>) -> Node {
    if let Some(page) = page.filter(|&p| state.has_page(p)) {
        return self::page(state, id, page);
    }
    let mut children = Vec::new();
    let tiles = state.tiles(config, id);
    if !tiles.is_empty() {
        children.push(Node::Grid { columns: 3, cells: tiles.iter().map(|t| tile(t, id)).collect() });
    }
    children.extend(config.sliders.iter().filter_map(|&s| slider(state, s, id)));
    children.push(footer(state.power.as_ref()));
    Node::Column { children, gap: Some(10.0), align: Align::Start }
}

fn tile(look: &TileLook, id: &str) -> Node {
    let label = if look.state.is_empty() { look.name.clone() } else { format!("{}: {}", look.name, look.state) };
    let glyph = Node::icon(look.glyph);
    let switch = |width: f32| {
        tile_button(boxed(width - 2.0 * PAD, TILE_HEIGHT, glyph.clone()), &label, look.action.clone(), look.on)
    };
    let buttons = match look.page {
        Some(page) => {
            let chevron = Node::icon_sized(glyph::CHEVRON_RIGHT, TextSize::Caption, Tone::Normal);
            let more = tile_button(
                boxed(CHEVRON - 2.0 * PAD, TILE_HEIGHT, chevron),
                page.label(),
                logic::page_action(id, page),
                look.on,
            );
            row([switch(TILE - CHEVRON - SPLIT_GAP), more], SPLIT_GAP)
        }
        None => switch(TILE),
    };
    // A no-break space keeps tiles without a state line as tall as the others.
    let state = if look.state.is_empty() { "\u{A0}" } else { look.state.as_str() };
    Node::Column {
        children: vec![
            buttons,
            Node::text(&look.name).max_width(TILE).into(),
            Node::text(state).size(TextSize::Caption).tone(Tone::Muted).max_width(TILE).into(),
            // Room before the next row of tiles.
            vstrut(4.0),
        ],
        gap: Some(2.0),
        align: Align::Centre,
    }
}

/// Mute button, slider and (when there is more) a chevron into its page: a slider row is the Panel's width.
fn slider(state: &State, slider: Slider, id: &str) -> Option<Node> {
    let chevron = |page: Page| Node::icon_button(glyph::CHEVRON_RIGHT, page.label(), logic::page_action(id, page));
    let width = WIDTH - 2.0 * (ICON_BUTTON + ROW_GAP);
    Some(match slider {
        Slider::Volume => {
            let level = state.audio.as_ref()?.output?;
            row(
                [
                    mute(level, "Sound", "audio.mute"),
                    volume(level, "audio.volume", "Volume", width),
                    chevron(Page::Sound),
                ],
                ROW_GAP,
            )
        }
        Slider::Microphone => {
            let level = state.audio.as_ref()?.input?;
            let glyph = if level.muted { glyph::MICROPHONE_OFF } else { glyph::MICROPHONE };
            let label = if level.muted { "Unmute the microphone" } else { "Mute the microphone" };
            let mute = Node::icon_button(glyph, label, logic::switch("audio.mic_mute", !level.muted));
            row([mute, volume(level, "audio.mic_volume", "Microphone volume", width)], ROW_GAP)
        }
        Slider::Brightness => {
            let screens = &state.display.as_ref()?.screens;
            let first = screens.first()?;
            let mut children = vec![brightness(first, width)];
            if screens.len() > 1 {
                children.push(chevron(Page::Brightness));
            }
            row(children, ROW_GAP)
        }
    })
}

fn mute(level: VolumeLevel, what: &str, command: &str) -> Node {
    let label = if level.muted { format!("Unmute {what}") } else { format!("Mute {what}") };
    Node::icon_button(logic::volume_glyph(Some(level)), label, logic::switch(command, !level.muted))
}

fn volume(level: VolumeLevel, command: &str, label: &str, width: f32) -> Node {
    Node::Slider { value: level.level, command: command.into(), label: label.into(), width }
}

/// The brightness glyph (where a mute button would be) and the screen's slider.
fn brightness(screen: &ScreenBrightness, width: f32) -> Node {
    let slider = Node::Slider {
        value: f32::from(screen.level) / 100.0,
        command: format!("display.brightness {}", screen.id),
        label: format!("Brightness of {}", screen.name),
        width,
    };
    row([boxed(ICON_BUTTON, 0.0, Node::icon(glyph::BRIGHTNESS)), slider], ROW_GAP)
}

/// The session buttons, after Windows' settings, with the battery before them.
const SESSION: [(char, &str, &str); 5] = [
    (glyph::LOCK, "Lock", "power.lock"),
    (glyph::SLEEP, "Sleep", "power.sleep"),
    (glyph::RESTART, "Restart", "power.restart"),
    (glyph::POWER, "Shut down", "power.shutdown"),
    (glyph::SIGN_OUT, "Sign out", "power.signout"),
];

fn footer(power: Option<&PowerState>) -> Node {
    const GAP: f32 = 4.0;
    let battery_width = WIDTH - 6.0 * (ICON_BUTTON + GAP);
    let battery =
        power.and_then(|p| Some((p, logic::battery_glyph(p)?, p.battery_percent?))).map(|(p, glyph, percent)| {
            let mut text = vec![Node::text(format!("{percent}%")).into()];
            if p.charging {
                text.push(caption("Charging", Tone::Muted));
            } else if p.saver {
                text.push(caption("Saver on", Tone::Muted));
            }
            row([Node::icon(glyph), Node::Column { children: text, gap: Some(0.0), align: Align::Start }], GAP)
        });
    let mut children = vec![Node::Column {
        children: [hstrut(battery_width)].into_iter().chain(battery).collect(),
        gap: Some(0.0),
        align: Align::Start,
    }];
    children.extend(SESSION.iter().map(|&(g, label, command)| Node::icon_button(g, label, Action::command(command))));
    children.push(Node::icon_button(glyph::SETTINGS, "All settings", Action::Open("ms-settings:".into())));
    row(children, GAP)
}

/// One row of a page's list: the content, at the list's full width.
fn item(content: Node, label: impl Into<String>, action: Action, selected: bool) -> ListItem {
    let content =
        Node::Column { children: vec![hstrut(WIDTH - 2.0 * PAD), content], gap: Some(0.0), align: Align::Start };
    ListItem { content, action: Some(action), label: label.into(), selected }
}

/// A glyph, a name and a muted line under it.
fn entry(glyph: char, name: &str, detail: &str, detail_tone: Tone) -> Node {
    let text = Node::Column {
        children: vec![Node::text(name).max_width(WIDTH - 70.0).into(), caption(detail, detail_tone)],
        gap: Some(0.0),
        align: Align::Start,
    };
    row([Node::icon(glyph), text], 10.0)
}

/// A choice: its name, with a check when it is the current one.
fn choice(name: &str, current: bool) -> Node {
    let mut children = vec![Node::text(name).into()];
    if current {
        children.push(Node::icon_sized(icon::CHECK, TextSize::Caption, Tone::Accent));
    }
    row(children, 8.0)
}

fn link(text: &str, label: impl Into<String>, uri: &str) -> Node {
    button(Node::text(text).tone(Tone::Accent).into(), label, Action::Open(uri.into()), false)
}

fn page(state: &State, id: &str, page: Page) -> Node {
    let title = page.title();
    let mut header = vec![
        Node::icon_button(glyph::CHEVRON_LEFT, "Back", Action::command(format!("bit.{id}.back"))),
        Node::text(title).size(TextSize::Subtitle).bold().into(),
    ];
    let switch = |on: bool, command: &str| {
        let text = Node::text(if on { "On" } else { "Off" }).into();
        let label = format!("Turn {title} {}", if on { "off" } else { "on" });
        button(text, label, logic::switch(command, !on), on)
    };
    let mut body: Vec<Node> = Vec::new();
    match page {
        Page::Wifi => {
            if let Some(wifi) = state.network.as_ref().and_then(|n| n.wifi.as_ref()) {
                header.push(switch(wifi.on, "network.wifi"));
                if wifi.on {
                    header.push(Node::icon_button(
                        glyph::REFRESH,
                        "Look for networks",
                        Action::command(format!("bit.{id}.refresh")),
                    ));
                }
                body.extend(wifi_body(wifi));
            }
        }
        Page::Bluetooth => {
            if let Some(bluetooth) = &state.bluetooth
                && let Some(on) = bluetooth.radio
            {
                header.push(switch(on, "bluetooth.power"));
                let devices = &bluetooth.devices;
                if !on {
                    body.push(caption("Bluetooth is off", Tone::Muted));
                } else if devices.is_empty() {
                    body.push(caption("No paired devices", Tone::Muted));
                } else {
                    body.push(Node::List(
                        devices
                            .iter()
                            .take(MAX_ROWS)
                            .map(|d| {
                                let mut detail =
                                    if d.connected { "Connected".to_string() } else { "Not connected".to_string() };
                                if let Some(battery) = d.battery {
                                    detail.push_str(&format!(" · {battery}%"));
                                }
                                let tone = if d.connected { Tone::Accent } else { Tone::Muted };
                                let action = match d.connected {
                                    true => with_arg("bluetooth.disconnect", &d.id),
                                    false => with_arg("bluetooth.connect", &d.id),
                                };
                                let label = format!("{}, {}", d.name, detail);
                                item(
                                    entry(logic::bluetooth_glyph(d.kind), &d.name, &detail, tone),
                                    label,
                                    action,
                                    d.connected,
                                )
                            })
                            .collect(),
                    ));
                }
            }
        }
        Page::Vpn => {
            let vpns = state.network.as_ref().map(|n| n.vpns.as_slice()).unwrap_or_default();
            body.push(Node::List(
                vpns.iter()
                    .map(|v| {
                        let (detail, tone, action) = match v.connected {
                            true => ("Connected", Tone::Accent, with_arg("network.vpn_disconnect", &v.name)),
                            false => ("Not connected", Tone::Muted, with_arg("network.vpn_connect", &v.name)),
                        };
                        item(
                            entry(icon::VPN, &v.name, detail, tone),
                            format!("{}, {detail}", v.name),
                            action,
                            v.connected,
                        )
                    })
                    .collect(),
            ));
        }
        Page::Projection => {
            let current = state.display.as_ref().and_then(|d| d.projection);
            body.push(Node::List(
                PROJECTIONS
                    .iter()
                    .map(|&(mode, name)| {
                        let on = current == Some(mode);
                        item(choice(name, on), name, logic::projection_action(mode), on)
                    })
                    .collect(),
            ));
        }
        Page::PowerMode => {
            let current = state.power.as_ref().and_then(|p| p.mode);
            body.push(Node::List(
                POWER_MODES
                    .iter()
                    .map(|&(mode, name)| {
                        let on = current == Some(mode);
                        item(choice(name, on), name, logic::power_mode_action(mode), on)
                    })
                    .collect(),
            ));
        }
        Page::Sound => {
            if let Some(audio) = &state.audio {
                body.extend(devices(
                    "Output",
                    &audio.devices,
                    audio.default.as_deref(),
                    glyph::SPEAKERS,
                    "media.output",
                ));
                body.extend(devices(
                    "Input",
                    &audio.inputs,
                    audio.default_input.as_deref(),
                    glyph::MICROPHONE,
                    "audio.input",
                ));
                if !audio.apps.is_empty() {
                    body.push(caption("Apps", Tone::Muted));
                    let width = WIDTH - ICON_BUTTON - ROW_GAP;
                    body.extend(audio.apps.iter().take(MAX_ROWS).map(|app| {
                        let level = app.volume;
                        let label =
                            if level.muted { format!("Unmute {}", app.name) } else { format!("Mute {}", app.name) };
                        let word = if level.muted { "off" } else { "on" };
                        let mute = Node::icon_button(
                            logic::volume_glyph(Some(level)),
                            label,
                            with_arg("audio.app_mute", &format!("{} {word}", app.id)),
                        );
                        let slider = Node::Slider {
                            value: level.level,
                            command: format!("audio.app_volume {}", app.id),
                            label: format!("Volume of {}", app.name),
                            width,
                        };
                        let named = Node::Column {
                            children: vec![caption(&app.name, Tone::Normal), slider],
                            gap: Some(2.0),
                            align: Align::Start,
                        };
                        row([mute, named], ROW_GAP)
                    }));
                }
            }
        }
        Page::Brightness => {
            let screens = state.display.as_ref().map(|d| d.screens.as_slice()).unwrap_or_default();
            for screen in screens {
                body.push(caption(&screen.name, Tone::Normal));
                body.push(brightness(screen, WIDTH - ICON_BUTTON - ROW_GAP));
            }
        }
    }
    let mut children = vec![wide(row(header, ROW_GAP))];
    children.extend(body);
    let mut links = vec![link("More settings", format!("More {title} settings"), page.settings())];
    if page == Page::Sound {
        links.push(link("Volume mixer", "Windows' volume mixer", "ms-settings:apps-volume"));
    }
    children.push(row(links, ROW_GAP));
    Node::Column { children, gap: Some(8.0), align: Align::Start }
}

fn wifi_body(wifi: &WifiState) -> Vec<Node> {
    if !wifi.on {
        return vec![caption("Wi-Fi is off", Tone::Muted)];
    }
    let mut body = Vec::new();
    // The network in use comes first, also when the list is not known.
    let connected = wifi.connected.as_ref().map(|ssid| {
        wifi.networks.iter().find(|n| n.connected).cloned().unwrap_or(WifiNetwork {
            ssid: ssid.clone(),
            signal: wifi.signal,
            secured: false,
            known: true,
            connected: true,
        })
    });
    let networks: Vec<&WifiNetwork> =
        connected.iter().chain(wifi.networks.iter().filter(|n| !n.connected)).take(MAX_ROWS).collect();
    if !networks.is_empty() {
        body.push(Node::List(networks.into_iter().map(network).collect()));
    }
    if wifi.list_denied {
        body.push(caption("Windows lists networks only to apps", Tone::Muted));
        body.push(caption("that may use your location.", Tone::Muted));
        body.push(link("Location settings", "Location privacy settings", "ms-settings:privacy-location"));
    } else if wifi.networks.is_empty() {
        body.push(caption("No networks found yet", Tone::Muted));
    }
    body
}

fn network(network: &WifiNetwork) -> ListItem {
    let lock = if network.secured { "Secured" } else { "Open" };
    let (detail, tone, action) = match network.connected {
        true => (format!("Connected · {lock}"), Tone::Accent, Action::command("network.disconnect")),
        false => (lock.to_string(), Tone::Muted, with_arg("network.connect", &network.ssid)),
    };
    let label = format!("{}, {detail}, signal {}%", network.ssid, network.signal);
    item(entry(logic::signal_glyph(network.signal), &network.ssid, &detail, tone), label, action, network.connected)
}

/// A heading and the devices, the default one marked; clicking one makes it the default.
fn devices(heading: &str, devices: &[AudioDevice], default: Option<&str>, glyph: char, command: &str) -> Vec<Node> {
    if devices.is_empty() {
        return Vec::new();
    }
    let items = devices
        .iter()
        .map(|d| {
            let on = default == Some(d.id.as_str());
            let content = row([Node::icon(glyph), Node::text(&d.name).max_width(WIDTH - 70.0).into()], 10.0);
            item(content, &d.name, with_arg(command, &d.id), on)
        })
        .collect();
    vec![caption(heading, Tone::Muted), Node::List(items)]
}
