# 0017: Panel: the Status Bit's open look, five services, settings pages as the fallback

## Decision

- **The Panel is the open look of a pure Bit, `status`** (`bits/status/`). There is no Panel surface of its own: the
  Bar's popover, or a Blob tab, already gives it focus, keys, sliders and buttons.
  - **Closed look:** network, volume and battery.
  - **Open look:** a grid of tiles, three sliders, pages for lists (`bit.<id>.page <name>`, `bit.<id>.back`), and a
    footer with the battery, session buttons and Settings.
  - **Tiles:** each sends an explicit command (`network.wifi off` while Wi-Fi is on), so the Bit never guesses.
  - **Missing hardware:** tiles for things the PC lacks are left out.
- **Commands go through Core.** `mochi_core::panel` maps every Panel command (`audio.*`, `network.*`,
  `bluetooth.*`, `display.*`, `power.mode`, `power.keep_awake`) to a `Need` and a `ServiceCommand`. The controller
  sends it to the running service. A slider runs its command with the value appended as the last word, so a command
  can carry an id (`audio.app_volume pid:42 0.5`).
- **One service per area, each on its own thread:**

  | Service | What it covers |
  | --- | --- |
  | Network (`services/network/`) | Wi-Fi through Native Wifi, the radio through `Windows.Devices.Radios`, VPNs through RAS, the hotspot through `NetworkOperatorTetheringManager`, airplane mode read from `SystemRadioState` |
  | Bluetooth (`services/bluetooth/`) | Radio, plus paired classic and LE devices through device watchers, with battery from the device node; connecting audio devices with the KS one-shot reconnect request |
  | Audio (`services/audio/`) | Outputs and inputs, default volumes, and per-app sessions grouped by process (`mochi_windows::mixer`) |
  | Display (`services/display/`) | DDC/CI brightness for external screens, power-plan brightness for a built-in one, night light, dark mode, and projection through `QueryDisplayConfig`/`SetDisplayConfig` |
  | Power (`services/power/`) | Power mode through the effective power mode notifications and powrprof's overlay calls, and keep awake through `SetThreadExecutionState` |

  Each service reads once per burst of changes and sends only what differs. Callbacks only post a note.
- **When a switch does not work, the service opens Windows' settings page for it.** This covers a refusal, an
  error, a change Windows undid, and airplane mode, which has no public switch at all. The service then sends the
  true state again.
- **Puff stays quiet for changes the Panel makes.** For 1.5 s after a Panel volume, microphone or brightness command,
  Puff drops its news of that kind, as Windows' quick settings show no pop-up for their own sliders.

## Amended 2026-12-23

- **Two sizes of tile.** Wi-Fi and Bluetooth, the tiles with a page behind a chevron, are large and come first. The
  others are a glyph over one word, in rows as even as they get, so twelve things no longer look equally important.
  A small tile shows on or off by its fill alone; its full name and state stay in its label for screen readers.
- **VPN without a chevron.** With one VPN a click connects or disconnects it; with several it opens the page, also
  while one is connected.

## Turned down

- **A separate Panel surface:** it would duplicate the popover's focus, keyboard and slider handling for no gain.
- **WMI for external brightness:** WMI covers only built-in screens; DDC/CI reaches external ones.
- **Writing airplane mode through the undocumented radio manager COM object:** it is not stable across builds, and
  a wrong call would cut the network. The tile opens Settings instead.
- **Dragging tiles to arrange them:** popovers have no item drag yet. The `tiles` option orders them.

## Limits

- **Undocumented parts**, each falling back to its settings page:
  - choosing the default input or output (`IPolicyConfig`)
  - the night light value in Windows' CloudStore
  - the power mode overlay calls
  - the Bluetooth battery property and the KS reconnect request
- Wi-Fi networks without a saved profile open Windows' own network list (`ms-availablenetworks:`) rather than
  asking for a password in the Panel. Listing networks needs location access for desktop apps; without it the Wi-Fi
  page says so and links to the privacy page.
- External screens report no brightness changes made with their own buttons: the Panel shows them after it opens
  again (opening refreshes).
- The hotspot has no change event; it is read again on network changes and after commands.
- Escape on a page closes the Panel rather than going back to the tiles; it opens on the tiles next time.
- A custom tile's state follows after its next `check` (its `every`, or opening the Panel), not right after a click.
  Clicking one closes the Panel, as every command line does (it may open a window); the new state shows when the
  Panel opens again.
- Puff stays quiet for `audio.*` and `display.brightness` commands from scripts and shortcuts too, for 1.5 s.

## Measured

| Run | Memory | Processor | Size | Start |
| --- | --- | --- | --- | --- |
| `shell`, `right = ["status", "system", "clock", "power"]` | 18.8 MB | 0.005 % | 2.01 MB | 391 ms |

## Checked on the desktop

Main screen at 100 %, with the Status Bit on the right of the Bar:
- **Panel:** showed Wi-Fi on (the connected network), Bluetooth on (MX Master 4), hotspot off, airplane off, night
  light off, dark mode on, projection Extend, power mode Balanced and keep awake off. The volume, microphone and
  brightness sliders showed their levels. VPN was left out (none set up).
- **Night light:** clicking the tile turned it on and then off, read back from Windows each time.
- **Keep awake:** clicking the tile turned it on, then off.
- **Custom tile:** a switch whose `check` read a file showed Off for `false`; clicking it ran its `on` command,
  which wrote `true`.
- **Settings fallback:** with Settings closed, clicking Airplane mode opened Settings on Network & internet >
  Airplane mode.
- **Volume slider:** moved the volume to 49 % with no Puff pop-up; `audio.volume 1` put it back. A series of
  `audio.volume` commands read back exactly through Windows' own API.
- **Pages:**
  - Wi-Fi: listed 5 networks with the connected one first.
  - Bluetooth: listed MX Master 4 (connected, 25 %) and CMF Buds 2a (not connected).
  - Sound: outputs, inputs and 7 apps with sliders.
  - Brightness: both screens (PL3481WQ at 56, BenQ at 100).
  - Power mode: Balanced checked.
- **Done by the service agents with live checks, each restored:**
  - DDC/CI brightness, night light and dark mode
  - power modes and keep awake
  - output volume, microphone mute, app volume and the default input
- **Never switched live**, because this PC's connection runs over Wi-Fi: Wi-Fi off, connect, disconnect, airplane
  mode, hotspot, the Bluetooth radio, Bluetooth connect and disconnect, VPN dialing and projection changes. They are
  covered by tests of their pure parts only.
