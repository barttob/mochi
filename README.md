<div align="center">

<picture>
<source media="(prefers-color-scheme: dark)" srcset="assets/brand/logo-dark.svg">
<img src="assets/brand/logo.svg" alt="Mochi Shell" height="130">
</picture>

### Windows, reimagined.

A small, soft desktop shell for Windows 11. One native Rust program for your taskbar, Start menu,<br>
Alt+Tab and quick settings, with a launcher and an island, all lit by your wallpaper.

[![CI](https://github.com/barttob/mochi/actions/workflows/ci.yml/badge.svg)](https://github.com/barttob/mochi/actions/workflows/ci.yml)
![Windows 11](https://img.shields.io/badge/Windows-11-82a5ff?labelColor=12131c)
![Rust 1.88+](https://img.shields.io/badge/Rust-1.88%2B-82a5ff?labelColor=12131c)
[![MIT license](https://img.shields.io/badge/License-MIT-82a5ff?labelColor=12131c)](LICENSE)
![Status: alpha](https://img.shields.io/badge/Status-alpha-d68662?labelColor=12131c)

**[Website](https://barttob.github.io/mochi/)** · **[Install](#install)** · **[First steps](#first-steps)** · **[Shortcuts](#shortcuts)** · **[Customise](#customise)** · **[Privacy](#privacy)** · **[Build](#build-from-source)**

<img src="docs/screenshots/desktop.png" alt="Mochi's Bar along the top of the screen, with the Blob open on its Home tab, weather, a to-do list and quick settings" width="100%">

</div>

## Why Mochi

- **Light.** A 5 MB program using about 30 MB of memory and 0.05% of the processor when idle, measured with the default
  settings on two screens ([measurements](docs/footprint.md)). No web view and no extra runtime.
- **Private.** No account, no telemetry. With the default settings, it goes online only when you check for updates.
- **Yours.** Every option is in a settings window and in one text file. Switch off any part you do not want.
- **Made for the keyboard, too.** Every action has a command that a shortcut or a script can run.

## What is inside

| Part | What it does | Takes the place of |
| --- | --- | --- |
| **Bar** | Apps, tray icons, quick settings and small widgets called Bits | Taskbar |
| **Blob** | An island for music, calendar, timers, clipboard and files | |
| **Pop** | Finds apps, files, settings and answers | Windows Search |
| **Box** | Pinned apps, all apps, recent files and power | Start menu |
| **Flip** | Switches windows in the order you last used them | Alt+Tab |
| **Spread** | Shows every window and virtual desktop at once | Task View |
| **Snap** | Puts windows into zones and reopens saved sets | Snap layouts |
| **Puff** | Quiet pop-ups for volume, brightness, battery and devices | Volume pop-up |
| **Tune** | Settings, looks and profiles | |

### The Blob

It rests as a small pill, shows what is running, and peeks when something happens. Click it for your day at a glance,
with tabs for media, calendar, timers, clipboard history and Pocket.

<img src="docs/screenshots/blob.png" alt="The Blob at rest, with live activities and peeks, and its media, clipboard, calendar, timers and Pocket tabs" width="100%">

- **Media** with a seek bar, output devices and optional synced lyrics.
- **Calendar** with ICS feeds and reminders in plain words, such as `call Ana tomorrow 5pm`.
- **Timers** with a stopwatch and focus sessions.
- **Clipboard** history with search and pins. It skips what password managers copy.
- **Pocket** holds files, text, links and pictures. Drag them onto the Blob, and drag them out where you need them.

### Pop and Box

Pop finds apps, files, bookmarks, open windows and settings pages, and learns what you pick. It also works out sums,
units, dates and time zones. Box keeps your pinned apps in groups and folders; start typing in it and Pop takes over.

<img src="docs/screenshots/pop-and-box.png" alt="Pop with search results and a calculation, beside Box with pinned apps, recent files and power buttons" width="100%">

### Quick settings, notifications and tray

Control sound, Wi-Fi, Bluetooth, brightness and power from the Bar. Pings groups notifications by app, has quiet hours
and copies login codes with a click. Crumbs lets you choose which tray icons stay in sight.

<img src="docs/screenshots/panel.png" alt="The sound page, notifications grouped by app, and tray icon rules" width="100%">

> [!NOTE]
> Pings is not on by default. Add it in Tune, then allow Mochi to read notifications when Windows asks. Some Windows
> builds also need a signed identity package, which releases do not include yet.

### Flip and Snap

Flip lists windows across screens and virtual desktops as a grid with live previews, a strip, a list or icons. Snap
offers halves, thirds, quarters, two wider layouts or zones of your own, set per screen. An upright screen is divided
from top to bottom.

<img src="docs/screenshots/windows.png" alt="Flip's list layout, beside Snap's zones with one chosen" width="100%">

### Puff

<img src="docs/screenshots/puff.png" alt="Puff's pop-ups for volume, brightness, charging, headphones, Caps Lock and the microphone" width="100%">

### More Bits

<img src="docs/screenshots/bits.png" alt="Notes, a Mod that watches builds, screenshots, and wallpapers to choose from" width="100%">

Also there to add: weather, to-do, notes, screenshots, wallpapers, a mirror, world clock, processor, memory and graphics
readings, [Codex and Claude Code usage](docs/config.md#ai), and
[your own](docs/config.md#custom), fed by a command, a file or a web address. Or [make one](docs/create.md), such as a [Mod](docs/mods.md): a Bit from a
program in any language, which runs fenced in and only once you have seen what it asks for.

<sub>Pictures are drawn by Mochi itself with sample data. The apps' icons in them are made up; Mochi shows the real ones.</sub>

## Install

> [!WARNING]
> **Mochi is an alpha.** It hides the Windows taskbar while it runs and puts it back when it stops. Expect rough edges,
> and please [report them](https://github.com/barttob/mochi/issues/new/choose).

1. Download [`MochiShellSetup.exe`](https://github.com/barttob/mochi/releases/latest/download/MochiShellSetup.exe) from
   the [latest release](https://github.com/barttob/mochi/releases/latest).
2. Run it. It has no code signing certificate yet, so Windows SmartScreen may warn you first.
3. Choose whether Mochi starts when you sign in, click **Install**, then **Start Mochi**.

Mochi installs for your user only and needs no administrator rights.

**Want Mochi Files and Mochi Tiles too?** See all three on the [Mochi Suite website](https://barttob.github.io/mochi-suite/).
The [Mochi Suite installer](https://github.com/barttob/mochi-suite#install) installs
whichever of the three you choose, all at once:
[`MochiSuiteSetup.exe`](https://github.com/barttob/mochi-suite/releases/latest/download/MochiSuiteSetup.exe).

**Update:** open **Tune → General** and click **Check for updates**. Updates are signed with Mochi's own key, and install
only after you click.

**Uninstall:** open Windows **Settings → Apps → Installed apps** and remove Mochi Shell. You choose whether to keep your
settings.

## First steps

1. **Find something.** Press <kbd>Alt</kbd>+<kbd>Space</kbd>, type a few letters, and press <kbd>Enter</kbd>.
2. **Open the Blob.** Click the pill in the middle of the Bar, or press <kbd>Win</kbd>+<kbd>Alt</kbd>+<kbd>O</kbd>.
3. **Pin your apps.** Press <kbd>Win</kbd>, open **All apps**, and right-click an app to pin it to Box. Right-click a
   running app on the Bar to keep it there.
4. **Set up your Bar.** Open **Mochi Tune** from the Start menu, go to **Bar**, and drag Bits where you want them.
5. **Place a window.** Hold <kbd>Shift</kbd> while you drag it, and let go over a zone.

### Things to type in Pop

| Type | To |
| --- | --- |
| `20% of 80`, `5 km in mi`, `time in tokyo` | Get an answer; <kbd>Enter</kbd> copies it |
| `timer 10 min`, `focus 45` | Start a timer or a focus session |
| `gh mochi` | Search GitHub in your browser |
| `/report` | Look only for files and folders |
| `@mail` | Look only through open windows |
| `>` | List Mochi's commands |
| `?` | See every prefix |

### Stop Mochi, or keep the Windows taskbar

- **Quit:** open Pop, type `>quit`, and choose **Quit Mochi**. The Windows taskbar comes back.
- **Use both:** quit Mochi, then start it with the Windows taskbar left alone:

  ```powershell
  & "$env:LOCALAPPDATA\Programs\MochiShell\mochi.exe" --show-taskbar
  ```

- **Taskbar still missing?** Put it back by hand:

  ```powershell
  & "$env:LOCALAPPDATA\Programs\MochiShell\mochi.exe" taskbar restore
  ```

## Shortcuts

| Press | To |
| --- | --- |
| <kbd>Alt</kbd>+<kbd>Space</kbd> | Open Pop. <kbd>Ctrl</kbd>+<kbd>K</kbd> lists what a result can do |
| <kbd>Win</kbd> | Open or close Box |
| <kbd>Alt</kbd>+<kbd>Tab</kbd> | Switch windows with Flip. Keep <kbd>Alt</kbd> held and type to filter |
| <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Tab</kbd> | Open Flip and keep it open |
| <kbd>Win</kbd>+<kbd>Tab</kbd> | Open or close Spread |
| <kbd>Win</kbd>+<kbd>1</kbd> … <kbd>0</kbd> | Go to one of the first ten apps on the Bar |
| <kbd>Win</kbd>+<kbd>Ctrl</kbd>+<kbd>Alt</kbd>+arrows | Move the window in front to the next zone |
| <kbd>Win</kbd>+<kbd>Alt</kbd>+<kbd>O</kbd> | Open or close the Blob |
| <kbd>Win</kbd>+<kbd>Alt</kbd>+<kbd>Z</kbd> | Move the keyboard to the Bar; arrows move, <kbd>Enter</kbd> opens, <kbd>Esc</kbd> leaves |
| <kbd>Ctrl</kbd>+<kbd>Esc</kbd> | Open Windows' own Start menu |

While a program running as administrator is in front, Windows keeps these keys from Mochi, so its own Start and Alt+Tab
open instead.

## Customise

**Mochi Tune** has every option, with search and undo. Pick one of five flavours (Mochi, Matcha, Sakura, Kuro or Yuzu),
import one from a file, or make profiles that change settings by time, app or number of screens.

<div align="center">
<img src="docs/screenshots/tune.png" alt="Tune's Flavours section, with a small desktop for each of the five looks" width="75%">
</div>

Prefer a text file? Tune writes to `%APPDATA%\MochiShell\mochi.toml` and keeps your comments. Mochi applies the file each
time you save it, and if there is a mistake, it keeps the last settings that worked and names the line.

```toml
flavour = "matcha"

[bar.main]
edge = "bottom"
right = ["weather", "tray", "status", "clock"]

[bit.weather]
place = "Kraków"          # goes online: asks open-meteo.com for the forecast

[flip]
layout = "list"

[snap.screens]
2 = "thirds"              # the second screen gets its own zones
```

**[See every option →](docs/config.md)**

### Commands and scripts

Send any command to the running shell from PowerShell:

```powershell
Set-Alias mochi "$env:LOCALAPPDATA\Programs\MochiShell\mochi.exe"

mochi commands                       # list every command and kind of Bit
mochi run blob.open calendar         # open the Blob on a tab
mochi run blob.peek "Build finished" # show a message for a moment
mochi run snap.save Work             # remember the open windows and their places
mochi open calendar                  # open a Bit, or pop, blob, box, flip, spread, tune, config
mochi flavour kuro                   # change the look; without a name, list them
mochi profile laptop                 # hold a profile on; --auto lets its conditions choose again
mochi flavour --json | ConvertFrom-Json
```

[More about scripts](docs/config.md#commands-and-scripts)

## Privacy

Mochi has no account, telemetry, analytics or ads. Lyrics, weather, calendar feeds, AI usage checks and web Bits go
online only after you set them up. [The privacy page](docs/privacy.md) lists every request Mochi can make and every file
it keeps.

## Build from source

You need Windows 11, Rust 1.88 or newer, and the MSVC toolchain.

```powershell
git clone https://github.com/barttob/mochi.git
cd mochi
cargo run --release                  # start the shell
cargo run --release -- tune          # open the settings window
```

Work happens on the `dev` branch, so start there and send pull requests to it. Every merge to `main` is published as a
new version. Before you send a change:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

| Read | For |
| --- | --- |
| [AGENTS.md](AGENTS.md) | How the code is laid out, and its conventions |
| [docs/create.md](docs/create.md) | How to make your own Bits and Mods, for people and AI agents |
| [ROADMAP.md](ROADMAP.md) | What is done and what comes next |
| [docs/decisions](docs/decisions/README.md) | Why things are the way they are, and known limits |

## License

[MIT](LICENSE). The bundled fonts, Nunito Sans and Fredoka, are under the
[SIL Open Font License](assets/fonts).

Mochi Shell is not affiliated with Microsoft. Windows is a trademark of Microsoft.
