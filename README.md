<h1>
<picture>
<source media="(prefers-color-scheme: dark)" srcset="assets/brand/logo-dark.svg">
<img src="assets/brand/logo.svg" alt="Mochi Shell" height="120">
</picture>
</h1>

A small, fast desktop shell for Windows 11, written in native Rust. Mochi adds a Bar along a screen edge and the
Blob, an island at the top of the screen that grows into media controls, a calendar, timers, clipboard history and
Pocket, a shelf for files, Pop, a launcher, Flip, a window switcher on Alt+Tab, Box, a start menu on the Win key,
Spread, every window and desktop at once on Win+Tab, and Snap, zones for windows.
The Bar has your running apps, tray icons and quick settings, and everything takes its colour from your wallpaper.

> **Alpha.** Mochi hides the Windows taskbar by default and restores it on exit.
> Run `mochi --show-taskbar` to keep the Windows taskbar alongside Mochi. Expect rough edges, and
> please [report them](https://github.com/barttob/mochi/issues/new/choose).

![The Bar: the launcher, the window in front, the Blob at rest, media, processor and memory, quick settings and the clock](docs/screenshots/bar.png)

<p>
<img src="docs/screenshots/blob.png" alt="The Blob at rest, with two live activities, peeking a notification, and open on the home tab" width="30%">
<img src="docs/screenshots/bits.png" alt="Open looks of the media, calendar, timers, clipboard, Pocket and system Bits" width="68%">
</p>

![Puff pop-ups for volume, brightness, battery, Caps Lock, a USB drive and the microphone](docs/screenshots/puff.png)

*Drawn by `mochi render` with sample data, at 150%.*

## What it does

- **Bar** with Bits: the window in front, media, clock with a calendar, power, processor, memory, graphics card (with its
  temperature), drives and network, and your own Bits fed by a command, a file or a web address.
- **Weather, to-do and world clock**: Bits for the Bar or the Blob. Weather asks nobody until you name a place.
- **[AI usage](docs/config.md#ai)** shows subscription usage and resets for Codex and Claude Code.
- **Blob**: the date and time, activities side by side (music, timers, reminders) and short notifications. It opens on
  your day at a glance: the song, this week, timers, clipboard and Pocket, with tabs for media with lyrics
  and output devices, a calendar with ICS feeds and plain-words reminders ("call Ana tomorrow 5pm"), timers and
  focus sessions, clipboard history with search and pins, and Pocket.
- **Pocket**: drag files, text, links and pictures onto the Blob, and drag them out again, in named pockets.
- **Tasks and Tray**: pin apps, preview windows, use jump lists and choose which tray icons to show.
- **Panel and Pings**: adjust sound, connectivity and power from the Status Bit. Pings groups notifications
  by app and supports quiet hours. Reading notifications needs permission and, on some Windows builds,
  a signed identity package.
- **Puff**: quiet pop-ups for volume, brightness, the microphone, Caps Lock, battery and devices, with the battery of
  Bluetooth headphones as they connect.
- **Pop**: a launcher on Alt+Space for apps, files (through Everything or Windows' index), bookmarks and history,
  settings pages, windows and Mochi commands, with a calculator, units, dates, time zones, colours, web shortcuts
  (`gh mochi`), snippets and scripts. `timer 10 min` and `focus 45` start one. It learns what you pick.
- **Flip**: Alt+Tab with live previews of every window in order of last use, across screens and virtual desktops, in
  a grid, a strip, a list or icons. A quick Alt+Tab switches without drawing; typing filters; close, minimise or pin
  a window from it.
- **Box**: the start menu. Pin apps and files in groups and folders, browse every app, and reach recent files, your
  account and power. Start typing and Pop takes over. Windows' own Start stays on Ctrl+Esc.
- **Spread**: every window at once with live previews on Win+Tab, with your virtual desktops along an edge. Type to
  find a window. The Desktops Bit shows a dot per desktop.
- **Snap**: hold Shift while dragging a window to drop it into a zone, or use Win+Ctrl+Alt with the arrows. Set zones
  per screen, and save a set of windows to open again in place.
- **Tune**: a settings window with every option; everything is also in one text file, `mochi.toml`, reloaded as you save it.
- One native executable, no extra runtime. See [footprint measurements](docs/footprint.md) for tested builds.

## Install

Download `MochiShellSetup.exe` from [Releases](https://github.com/barttob/mochi/releases) and run it. It installs
for your user only, without administrator rights, into `%LOCALAPPDATA%\Programs\MochiShell`, and adds Mochi to the
Start menu and to Settings → Apps, where you can uninstall it.

Updates are signed and installed only after you click Install in Tune. By default Mochi looks for them only when you
ask.

## Use

| Keys | Does |
| --- | --- |
| Alt+Space | Open Pop; type, then Enter. Ctrl+K lists what a result can do, `?` the prefixes |
| Alt+Tab | Flip between windows; keep Alt held to see them all and type to filter. Ctrl+Alt+Tab keeps Flip open |
| Win | Open or close Box; arrows and Enter pick, typing searches, the Menu key or a right-click lists what an item can do |
| Win+Tab | Open or close Spread; type to filter, Enter switches, Ctrl+1 to 9 show a desktop |
| Win+Ctrl+Alt+arrows | Move the window in front to the next zone; or drag it with Shift held |
| Win+Alt+O | Open or close the Blob |
| Win+Alt+Z | Move keyboard focus to the Bar; arrows move, Enter opens, Escape leaves |

Open **Mochi Tune** from the Start menu to choose what shows, arrange the Bar by dragging its Bits, pick a flavour
(Mochi, Matcha, Sakura, Kuro or Yuzu, or one shared with you) and the shortcuts, take your colours to Windows
Terminal and VS Code, and set up profiles that change settings by screen setup, time or app. Every option, and every
Bit, is in [docs/config.md](docs/config.md). Every action has a command name that a shortcut or a script can use:

```powershell
mochi commands                 # every command and kind of Bit
mochi run blob.open            # send one to the running shell
mochi run bit.clock.open
```

## Privacy

No account, no telemetry. With the default settings, Mochi goes online only when you check for updates. Lyrics,
calendar feeds and web Bits go online only when you turn them on. [docs/privacy.md](docs/privacy.md) lists all of it.

## Build

Windows 11, the MSVC Rust toolchain, Rust 1.88 or newer.

```powershell
cargo run                                   # the shell, with %APPDATA%\MochiShell\mochi.toml
cargo run -- tune                           # the settings window
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo run -- render --open --scale 150      # PNGs of every Bit in target\render
```

[ROADMAP.md](ROADMAP.md) says what comes next; [docs/decisions/](docs/decisions/README.md) says why things are the
way they are, with measurements and known limits. [AGENTS.md](AGENTS.md) describes the code.

## License

MIT; see [LICENSE](LICENSE). The fonts in [assets/fonts](assets/fonts), Nunito Sans and Fredoka, are under the SIL Open
Font License, which is beside them.
