//! The status Bit's looks: network, sound and battery glyphs on the Bar, and the Panel (tiles, sliders, footer and
//! pages) when open.

use mochi_core::command::Action;
use mochi_core::events::{AudioDevice, PowerState, ScreenBrightness, VolumeLevel, WifiState};
use mochi_glaze::TextSize;
use mochi_ui::layout::BUTTON_PAD as PAD;
use mochi_ui::node::GroupStyle;
use mochi_ui::{Align, ListItem, Node, Tone, glyph};

use super::config::Config;
use super::logic::{self, POWER_MODES, PROJECTIONS, Page, Slider, State, TileLook, icon, with_arg};

/// Fits the Bar's 380-DIP popover content area.
const WIDTH: f32 = 376.0;
/// A card insets its contents by 10 DIPs on either side.
const INNER: f32 = WIDTH - 20.0;
const TILE_GAP: f32 = 8.0;
const CHEVRON: f32 = 36.0;
/// How tall the content of large and small tiles is.
const LARGE_TILE: f32 = 76.0;
const SMALL_TILE: f32 = 50.0;
/// An icon button with a body-sized glyph: the glyph's box and the padding.
const ICON_BUTTON: f32 = 47.0;
const ROW_GAP: f32 = 6.0;
/// Reserve the same space for every percentage so moving a slider never moves the controls around it.
const READOUT: f32 = 40.0;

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

fn wide(width: f32, content: Node) -> Node {
    Node::Column { children: vec![hstrut(width), content], gap: Some(0.0), align: Align::Start }
}

/// A full-width group, even when a row has no trailing chevron or contains only a short status message.
fn group(children: Vec<Node>) -> Node {
    Node::card(wide(INNER, Node::Column { children, gap: Some(8.0), align: Align::Start }))
}

fn row(children: impl IntoIterator<Item = Node>, gap: f32) -> Node {
    Node::Row { children: children.into_iter().collect(), gap: Some(gap) }
}

fn caption(text: impl Into<String>, tone: Tone) -> Node {
    Node::text(text).size(TextSize::Caption).tone(tone).max_width(INNER).into()
}

fn toggle(content: Node, label: impl Into<String>, action: Action, on: bool) -> Node {
    Node::Button { content: Box::new(content), action, label: label.into(), filled: on, on: Some(on) }
}

fn tinted(content: Node, tone: Tone) -> Node {
    Node::Group { style: GroupStyle::Tile(tone), content: Box::new(content) }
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
        && let Some((glyph, percent, _)) = crate::power::battery(power)
    {
        children.push(Node::icon(glyph));
        children.push(Node::text(format!("{percent}%")).into());
    }
    Node::row(children)
}

/// The tiles, the sliders and the footer; or `page` when it has something to show.
pub fn open(state: &State, config: &Config, id: &str, page: Option<Page>) -> Node {
    if let Some(page) = page {
        return self::page(state, id, page);
    }
    let mut children = vec![header(state.power.as_ref())];
    let (large, small): (Vec<_>, Vec<_>) = state.tiles(config, id).into_iter().partition(|look| look.page.is_some());
    let mut rows = Vec::new();
    for (looks, most) in [(large, 2), (small, 4)] {
        // As even as they get: nine small tiles make three rows of three, not a row with one.
        let count = looks.len().div_ceil(most);
        let mut looks = looks.into_iter();
        for left in (1..=count).rev() {
            let n = looks.len().div_ceil(left);
            let width = (WIDTH - TILE_GAP * (n - 1) as f32) / n as f32;
            rows.push(row(looks.by_ref().take(n).map(|look| tile(look, id, width)), TILE_GAP));
        }
    }
    if !rows.is_empty() {
        children.push(Node::Column { children: rows, gap: Some(TILE_GAP), align: Align::Start });
    }
    let has_volume =
        config.sliders.contains(&Slider::Volume) && state.audio.as_ref().is_some_and(|a| a.output.is_some());
    let sliders: Vec<_> = config.sliders.iter().filter_map(|&s| slider(state, s, id, has_volume)).collect();
    if !sliders.is_empty() {
        children.push(group(sliders));
    }
    children.push(footer());
    Node::Column { children, gap: Some(10.0), align: Align::Start }
}

/// A tile `width` wide, filled with the accent colour while it is on. A large one shows its state and has a chevron to
/// its page; a small one has its glyph over a word.
fn tile(look: TileLook, id: &str, width: f32) -> Node {
    let label = if look.state.is_empty() { look.name.clone() } else { format!("{}: {}", look.name, look.state) };
    let content = if let Some(page) = look.page {
        let inner = width - CHEVRON - 2.0 * PAD;
        let words = Node::Column {
            children: vec![
                Node::icon_sized(look.glyph, TextSize::Title, Tone::Normal),
                Node::Spacer(8.0),
                Node::text(look.name).size(TextSize::Subtitle).bold().max_width(inner).into(),
                Node::text(look.state).size(TextSize::Caption).tone(Tone::Muted).max_width(inner).into(),
            ],
            gap: Some(0.0),
            align: Align::Start,
        };
        // Only the arrow opens the page; the rest of the tile is the switch.
        let face = wide(inner, row([vstrut(LARGE_TILE), words], 0.0));
        let arrow = Node::icon_sized(glyph::CHEVRON_RIGHT, TextSize::Body, Tone::Normal);
        let more =
            Node::button(boxed(CHEVRON - 2.0 * PAD, LARGE_TILE, arrow), page.label(), logic::page_action(id, page));
        row([Node::button(face, label, look.action), more], 0.0)
    } else {
        let inner = width - 2.0 * PAD;
        let face = Node::Column {
            children: vec![
                Node::icon_sized(look.glyph, TextSize::Subtitle, Tone::Normal),
                Node::text(look.short).size(TextSize::Caption).max_width(inner).into(),
            ],
            gap: Some(4.0),
            align: Align::Centre,
        };
        Node::button(boxed(inner, SMALL_TILE, face), label, look.action)
    };
    if look.on { Node::Group { style: GroupStyle::Filled, content: Box::new(content) } } else { Node::cell(content) }
}

/// Reserve the chevron lane even on rows without a page so tracks and readouts line up.
fn slider(state: &State, slider: Slider, id: &str, has_volume: bool) -> Option<Node> {
    let chevron = |page: Page| Node::icon_button(glyph::CHEVRON_RIGHT, page.label(), logic::page_action(id, page));
    let width = INNER - 2.0 * (ICON_BUTTON + ROW_GAP);
    Some(match slider {
        Slider::Volume => {
            let level = state.audio.as_ref()?.output?;
            row(
                [
                    mute(level, "sound", "audio.mute"),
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
            let mute = audio_button(glyph, label, logic::switch("audio.mic_mute", !level.muted), level.muted);
            let mut children = vec![mute, volume(level, "audio.mic_volume", "Microphone volume", width)];
            if !has_volume {
                children.push(chevron(Page::Sound));
            }
            row(children, ROW_GAP)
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

fn audio_button(glyph: char, label: impl Into<String>, action: Action, muted: bool) -> Node {
    let tone = if muted { Tone::Muted } else { Tone::Normal };
    Node::button(tinted(Node::icon_sized(glyph, TextSize::Body, tone), tone), label, action)
}

fn mute(level: VolumeLevel, what: &str, command: &str) -> Node {
    let label = if level.muted { format!("Unmute {what}") } else { format!("Mute {what}") };
    audio_button(logic::volume_glyph(Some(level)), label, logic::switch(command, !level.muted), level.muted)
}

fn volume(level: VolumeLevel, command: &str, label: &str, width: f32) -> Node {
    meter(level.level, command.into(), label.into(), width, level.muted)
}

fn meter(value: f32, command: String, label: String, width: f32, muted: bool) -> Node {
    let tone = if muted { Tone::Muted } else { Tone::Normal };
    let slider = Node::Slider { value, command, label, width: width - READOUT - ROW_GAP, duration_ms: None, tone };
    let text = Node::text(format!("{}%", (100.0 * value).round())).tone(tone).bold().max_width(READOUT);
    row([slider, boxed(READOUT, 0.0, text.into())], ROW_GAP)
}

/// The brightness glyph (where a mute button would be) and the screen's slider.
fn brightness(screen: &ScreenBrightness, width: f32) -> Node {
    let slider = meter(
        f32::from(screen.level) / 100.0,
        format!("display.brightness {}", screen.id),
        format!("Brightness of {}", screen.name),
        width,
        false,
    );
    let icon = tinted(Node::icon(glyph::BRIGHTNESS), Tone::Normal);
    row([boxed(ICON_BUTTON, ICON_BUTTON - PAD, icon), slider], ROW_GAP)
}

/// Keep the session controls in the same order on laptops and desktops.
const SESSION: [(char, &str, &str); 5] = [
    (glyph::LOCK, "Lock", "power.lock"),
    (glyph::SLEEP, "Sleep", "power.sleep"),
    (glyph::RESTART, "Restart", "power.restart"),
    (glyph::POWER, "Shut down", "power.shutdown"),
    (glyph::SIGN_OUT, "Sign out", "power.signout"),
];

fn header(power: Option<&PowerState>) -> Node {
    let title = wide(166.0, Node::text("Quick settings").size(TextSize::Title).heading().into());
    let mut status = vec![hstrut(WIDTH - 166.0 - 40.0 - 2.0 * ROW_GAP)];
    if let Some(p) = power
        && let Some((glyph, percent, tone)) = crate::power::battery(p)
    {
        let mut battery =
            vec![Node::icon_sized(glyph, TextSize::Body, tone), Node::text(format!("{percent}%")).bold().into()];
        if p.charging {
            battery.push(caption("Charging", Tone::Muted));
        } else if p.saver {
            battery.push(caption("Saver on", Tone::Muted));
        }
        status.push(row(battery, 5.0));
    }
    let status = Node::Column { children: status, gap: Some(0.0), align: Align::End };
    let settings = Node::button(
        Node::icon_sized(glyph::SETTINGS, TextSize::Body, Tone::Muted),
        "All settings",
        Action::Open("ms-settings:".into()),
    );
    Node::Wrap { children: vec![title, status, settings], gap: Some(ROW_GAP) }
}

fn footer() -> Node {
    let gap = 4.0;
    let width = (WIDTH + gap) / SESSION.len() as f32 - gap;
    let children = SESSION
        .iter()
        .map(|&(g, label, command)| {
            let tone = if g == glyph::POWER { Tone::Danger } else { Tone::Normal };
            let face = Node::Column {
                children: vec![Node::icon_sized(g, TextSize::Body, tone), caption(label, Tone::Normal)],
                gap: Some(4.0),
                align: Align::Centre,
            };
            Node::button(boxed(width - 2.0 * PAD, 0.0, face), label, Action::command(command))
        })
        .collect();
    Node::Wrap { children, gap: Some(gap) }
}

/// One row of a page's list: the content, at the list's full width.
fn item(content: Node, label: impl Into<String>, action: Action, selected: bool) -> ListItem {
    let content = wide(INNER - 2.0 * PAD, content);
    ListItem { content, action: Some(action), label: label.into(), selected }
}

/// A glyph, a name and a muted line under it.
fn entry(glyph: char, name: &str, detail: &str, detail_tone: Tone) -> Node {
    let text = Node::Column {
        children: vec![
            Node::text(name).bold().max_width(INNER - 2.0 * PAD - 29.0).into(),
            caption(detail, if detail_tone == Tone::Accent { Tone::Normal } else { detail_tone }),
        ],
        gap: Some(0.0),
        align: Align::Start,
    };
    row([tinted(Node::icon_sized(glyph, TextSize::Body, detail_tone), detail_tone), text], 10.0)
}

/// A choice: its name, with a check when it is the current one.
fn choice(name: &str, current: bool) -> Node {
    let text = Node::text(name).max_width(INNER - 84.0);
    let text = if current { text.bold() } else { text };
    let mut children = vec![wide(INNER - 84.0, text.into())];
    if current {
        children.push(Node::icon_sized(icon::CHECK, TextSize::Caption, Tone::Accent));
    }
    row(children, 8.0)
}

fn link(text: &str, label: impl Into<String>, uri: &str) -> Node {
    let face = row([Node::icon_sized(glyph::SETTINGS, TextSize::Caption, Tone::Muted), Node::text(text).into()], 6.0);
    Node::button(face, label, Action::Open(uri.into()))
}

fn page(state: &State, id: &str, page: Page) -> Node {
    let title = page.title();
    let mut header = vec![
        Node::icon_button(glyph::CHEVRON_LEFT, "Back", Action::command(format!("bit.{id}.back"))),
        wide(WIDTH - 156.0, Node::text(title).size(TextSize::Title).heading().into()),
    ];
    let switch = |on: bool, command: &str| {
        let text = Node::text(if on { "On" } else { "Off" }).bold().into();
        let label = format!("Turn {title} {}", if on { "off" } else { "on" });
        let toggle = toggle(boxed(36.0, 20.0, text), label, logic::switch(command, !on), on);
        if on { toggle } else { Node::raised(toggle) }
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
                                let verb = if d.connected { "Disconnect" } else { "Connect" };
                                let label = format!("{verb} {}, {detail}", d.name);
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
                    let mut apps = vec![Node::text("Apps").heading().into()];
                    let width = INNER - ICON_BUTTON - ROW_GAP;
                    apps.extend(audio.apps.iter().map(|app| {
                        let level = app.volume;
                        let label =
                            if level.muted { format!("Unmute {}", app.name) } else { format!("Mute {}", app.name) };
                        let word = if level.muted { "off" } else { "on" };
                        let mute = audio_button(
                            logic::volume_glyph(Some(level)),
                            label,
                            with_arg("audio.app_mute", &format!("{} {word}", app.id)),
                            level.muted,
                        );
                        let slider = meter(
                            level.level,
                            format!("audio.app_volume {}", app.id),
                            format!("Volume of {}", app.name),
                            width,
                            level.muted,
                        );
                        let name = Node::text(&app.name).bold().max_width(width).into();
                        let named = Node::Column { children: vec![name, slider], gap: Some(2.0), align: Align::Start };
                        row([mute, named], ROW_GAP)
                    }));
                    body.push(group(apps));
                }
            }
        }
        Page::Brightness => {
            let screens = state.display.as_ref().map(|d| d.screens.as_slice()).unwrap_or_default();
            for screen in screens {
                body.push(Node::column([
                    Node::text(&screen.name).bold().max_width(INNER).into(),
                    brightness(screen, INNER - ICON_BUTTON - ROW_GAP),
                ]));
            }
        }
    }
    let mut children = vec![wide(WIDTH, Node::Wrap { children: header, gap: Some(ROW_GAP) })];
    if page == Page::Sound {
        children.extend(body);
    } else if !body.is_empty() {
        children.push(group(body));
    }
    let mut links = vec![link("More settings", format!("More {title} settings"), page.settings())];
    if page == Page::Sound {
        links.push(link("Volume mixer", "Windows' volume mixer", "ms-settings:apps-volume"));
    }
    children.push(Node::Wrap { children: links, gap: Some(ROW_GAP) });
    Node::Column { children, gap: Some(8.0), align: Align::Start }
}

fn wifi_body(wifi: &WifiState) -> Vec<Node> {
    if !wifi.on {
        return vec![caption("Wi-Fi is off", Tone::Muted)];
    }
    let mut body = Vec::new();
    // The connection and the scan are separate readings. An unlisted network's security is unknown, not open.
    let listed = &wifi.networks;
    let current = wifi.connected.as_deref().or_else(|| listed.iter().find(|n| n.connected).map(|n| n.ssid.as_str()));
    let mut networks = Vec::new();
    if let Some(ssid) = current {
        let scanned = listed.iter().find(|n| n.ssid == ssid);
        let detail = match scanned {
            Some(n) if n.secured => "Connected · Secured",
            Some(_) => "Connected · Open",
            None => "Connected",
        };
        let signal = scanned.map_or(wifi.signal, |n| n.signal);
        networks.push(item(
            entry(logic::signal_glyph(signal), ssid, detail, Tone::Accent),
            format!("Disconnect {ssid}, {detail}, signal {signal}%"),
            Action::command("network.disconnect"),
            true,
        ));
    }
    for n in listed.iter().filter(|n| Some(n.ssid.as_str()) != current) {
        let detail = if n.secured { "Secured" } else { "Open" };
        networks.push(item(
            entry(logic::signal_glyph(n.signal), &n.ssid, detail, Tone::Muted),
            format!("Connect to {}, {detail}, signal {}%", n.ssid, n.signal),
            with_arg("network.connect", &n.ssid),
            false,
        ));
    }
    if !networks.is_empty() {
        body.push(Node::List(networks));
    }
    if wifi.list_denied {
        body.push(caption("Turn on location access to see nearby networks.", Tone::Muted));
        body.push(link("Location settings", "Location privacy settings", "ms-settings:privacy-location"));
    } else if listed.is_empty() && current.is_none() {
        body.push(caption("No networks found yet", Tone::Muted));
    }
    body
}

/// A heading and the devices, the default one marked; clicking one makes it the default.
fn devices(heading: &str, devices: &[AudioDevice], default: Option<&str>, glyph: char, command: &str) -> Option<Node> {
    if devices.is_empty() {
        return None;
    }
    let items = devices
        .iter()
        .map(|d| {
            let on = default == Some(d.id.as_str());
            let tone = if on { Tone::Accent } else { Tone::Muted };
            let icon = tinted(Node::icon_sized(glyph, TextSize::Body, tone), tone);
            let content = row([icon, choice(&d.name, on)], 10.0);
            let label = if on { format!("{}, default", d.name) } else { format!("Use {}", d.name) };
            item(content, label, with_arg(command, &d.id), on)
        })
        .collect();
    Some(group(vec![Node::text(heading).heading().into(), Node::List(items)]))
}
