# Mochi development roadmap

Mochi is a native Rust desktop shell for Windows 11. This file says what to build, in which order, and how to tell that each phase is finished.

**Current status: alpha.** The Bar, Blob, Pop, Poke, Phase 4 taskbar features, Flip, Box, Spread and Snap are
implemented, along with Tune profiles and Flavours. Earlier testing and release gates are still open.

## Overview

| Phase | Builds | Release | Weeks | Running total |
| --- | --- | --- | --- | --- |
| [0](#phase-0-proof-of-concept) | Risky parts, tested in isolation | none | 2–3 | 2–3 |
| [1](#phase-1-bar-and-the-first-bits) | Core, Glaze, Bar, first Bits | 0.1, private | 4–6 | 6–9 |
| [2](#phase-2-blob-pocket-and-puff) | Blob, Pocket, Puff, simple Tune, Fresh | 0.2, public alpha | 6–8 | 12–17 |
| [3](#phase-3-pop-and-poke) | Pop, Poke | 0.3 | 5–7 | 17–24 |
| [4](#phase-4-replace-the-taskbar) | Tasks, Crumbs, Panel, Pings | 0.4, beta | 6–8 | 23–32 |
| [5](#phase-5-flip-box-spread-and-snap) | Flip, Box, Spread, Snap | 0.5 | 6–8 | 29–40 |
| [6](#phase-6-customisation-and-10) | Full Tune, Mods, Flavours, remaining Bits | 1.0 | 6–8 | 35–48 |

The weeks are rough estimates for one experienced Rust developer working full time. In evenings and weekends, expect two to three times longer. Revise them after phase 0.

**What depends on what**

- Everything needs Core, Glaze and the drawing kit from phase 1.
- Pocket, Puff and the larger Bits need the Blob.
- Box needs Pop's app index. Spread needs the window list built for Tasks.
- Hiding the Windows taskbar for users (phase 4) needs Bounce, which is proven in phase 0.
- Flavours use the existing settings format. Mods have a format of their own (`docs/mods.md`).

## Rules for every change

A change is finished when all of these are true:

- [ ] It does one thing, and its logic has tests.
- [ ] Switched off, it creates no window, thread, timer or hook.
- [ ] It works at 100%, 150% and 200% scale, and on two screens with different scales.
- [ ] It works with the keyboard alone, and with animations switched off.
- [ ] Unsafe code and system calls are only in `mochi-windows`.
- [ ] `scripts/measure.ps1` shows no budget broken.
- [ ] New settings have a default, a check for bad values and a line in the docs.

**Budgets**

| What | Limit |
| --- | --- |
| Memory, idle, default Flavour, one screen | 45 MB |
| Memory, idle, everything on | 80 MB |
| Processor, idle | 0.1% average |
| Program size | 10 MB |
| Pop, key press to visible | 50 ms |
| Flip, key press to visible | 30 ms |

---

## Phase 0: proof of concept

**Goal:** find out whether the hard parts work before building on them. This code may be thrown away.

### Set up
- [x] Create the workspace: `app`, `mochi-core`, `mochi-windows`, `mochi-glaze`, `mochi-ui`
- [x] Run formatting, lints, tests and a release build on GitHub for every push (`.github/workflows/ci.yml`)
- [x] Write `scripts/measure.ps1` for memory, processor use, program size and start time
- [x] Start `docs/footprint.md` (measurements) and `docs/decisions/` (choices and reasons)

### Experiments
- [x] **Drawing:** one always-on-top window with a blurred Blob that springs open and closed
- [x] **Keyboard:** catch Win and Alt+Tab with a hook on its own thread, and recover when Windows removes it
- [ ] **Administrator windows:** list what fails while one is in front, and try a locally signed build with UIAccess (failures listed; the signed UIAccess run needs administrator rights, see `docs/decisions/0004-elevated-windows-and-uiaccess.md`)
- [x] **Taskbar:** hide it, save its original state first, and restore it
- [x] **Bounce:** a second process that restores the taskbar when the main one dies
- [x] **Previews:** show live previews of ten windows and measure the cost

### Done when
- [x] The taskbar returns after 20 forced crashes out of 20
- [x] Idle memory is under 25 MB
- [x] Every limit found is written down in `docs/decisions/`

### Decide before going on

| If this fails | Then |
| --- | --- |
| The taskbar does not always return | Mochi runs beside the Windows taskbar, and phase 4 shrinks |
| The Win key cannot be caught reliably | Pop and Box use other shortcuts by default |
| Alt+Tab cannot be caught reliably | Flip gets its own shortcut, and Alt+Tab stays with Windows |
| Memory is already over 25 MB | Fix the drawing layer before adding anything |

Outcome: no fallback needed; see `docs/decisions/0007-phase-0-outcome.md`.

---

## Phase 1: Bar and the first Bits

**Goal:** a bar good enough to use every day next to the Windows taskbar.

### Core
- [x] One interface thread that never waits, with slow work elsewhere answering through events
- [x] Services that start with their first user and stop with their last
- [x] `mochi.toml`: defaults, clear error messages, applied live on save
- [x] If a config file is broken, keep the last working one and say which line is wrong
- [x] Commands: every action has a name that a click, shortcut or script can use

### Glaze and the drawing kit
- [x] Named values for colour, shape, surface, text and motion
- [x] Light, dark, Windows accent and wallpaper colours
- [x] Text, icons, buttons, sliders, lists, popovers and tooltips
- [x] Render any element to an image, for visual tests

### Bar
- [x] Left, centre and right zones on any screen edge
- [x] Reserve space for maximised windows, or float over them
- [x] Hide behind fullscreen apps
- [ ] Follow screens being added, removed or rescaled (built: Bars are placed again after a display change; not yet tried on hardware, see `docs/decisions/0009-bar-and-bits.md`)

### Bits
- [x] The shared Bit interface: closed look, open look, click and wheel actions
- [x] Clock, Window, Media, System and Power
- [x] Custom: text template, icon, command, refresh time and click action

### Done when
- [ ] You have used it every day for a week without restarting it
- [x] Adding a new Bit takes one folder and one line in a list (`bits/<name>/` and `KINDS` in `bits/lib.rs`)
- [x] Budgets are met with five Bits running (`docs/footprint.md`)

---

## Phase 2: Blob, Pocket and Puff

**Goal:** the first version that other people can install.

### Blob
- [x] Pill, notch and hidden styles
- [x] Four states: rest, live, peek and open
- [x] Priorities, so a reminder outranks a song
- [x] Two live activities side by side
- [x] Tabs that can be reordered and switched off

### Bits for the Blob
- [x] Media: seek bar, output device and synced lyrics
- [x] Clipboard: history, search and pins; skip or encrypt password manager entries
- [x] Calendar: month view, reminders in plain words, calendar links
- [x] Timers: timer, stopwatch and focus sessions

### Pocket
- [x] Drag files, text, links and images in and out
- [x] Choose between copy and move, and never delete or overwrite a file
- [x] Several named pockets

### Puff
- [x] Volume, brightness, microphone, Caps Lock, battery and device pop-ups
- [x] Choice of position, and Windows' own pop-ups hidden while Puff is on

### Tune and Fresh
- [x] Simple settings window in its own process: switch elements, pick a style, change shortcuts
- [x] Installer and uninstaller that need no administrator rights
- [x] Signed updates, installed only after a click (0.1.0 to 0.1.1, on one PC)
- [ ] Crash reports saved locally, sent only if the user chooses to

### Before the alpha
- [x] Check the name, domain and trademarks
- [x] README, screenshots, privacy page and issue templates

### Done when
- [ ] It installs, updates and uninstalls cleanly on five other PCs
- [ ] Uninstalling leaves nothing behind except data the user chose to keep
- [ ] Nothing goes online without being listed on the privacy page

---

## Phase 3: Pop and Poke

**Goal:** a launcher fast enough to replace Windows Search.

### Pop
- [x] App index for desktop and Store apps, updated when apps change (Store installs and removals not yet tried, see `docs/decisions/0018-pop.md`)
- [x] Fuzzy search that learns from what you pick
- [ ] Files through Windows' search index, or Everything if installed (built; Everything only tested against a stand-in window, see `docs/decisions/0018-pop.md`)
- [x] Browser bookmarks, history and profiles
- [x] Web shortcuts such as `gh mochi`
- [x] Calculator, units, dates, time zones and colours
- [x] Commands, settings pages, open windows and processes
- [x] Snippets and scripts with arguments
- [x] Prefixes, and an action list on Ctrl+K
- [x] Launcher Bit for the Bar

### Optional, if time allows
- [ ] Browser picker that routes links by rule
- [ ] Browser extension for searching open tabs
- [x] Currency conversion with the European Central Bank's daily rates (off by default)

### Poke
- [x] `mochi open`, `mochi run`, `mochi flavour` and `mochi profile`
- [x] Local access only, limited to the signed-in user (a second account and a shell run as administrator not yet
  tried, see `docs/decisions/0036-poke.md`)
- [x] Output as plain text or JSON

### Done when
- [ ] Pop appears within 50 ms on an older laptop
- [ ] Results update without visible delay with 500 apps and 100,000 files indexed
- [x] Every Mochi action can be run from Poke

---

## Phase 4: replace the taskbar

**Goal:** switch the Windows taskbar off and not miss it. This is the riskiest phase.

### Tasks
- [x] Accurate list of windows, grouped by app
- [x] Pins, badges, progress, attention flashes and drag to reorder
- [x] Live previews and jump lists
- [x] Win+1 to Win+9

### Crumbs
- [x] Receive tray icons and their clicks, menus and tooltips
- [x] Promote, hide and reorder icons
- [x] Recover icons after Explorer restarts
- [x] One-click way back to the Windows tray

### Panel
- [x] Wi-Fi, Bluetooth, VPN, hotspot and airplane mode
- [x] Output device, volume per app and microphone
- [x] Brightness, night light, dark mode and projection
- [x] Battery, power mode, keep awake and session buttons
- [x] Custom tiles
- [x] Open the Windows settings page when a switch does not work

### Pings
- [ ] Small signed identity package, needed to read notifications (built, packed, signed and registered with a test certificate; a release needs a trusted signing certificate, see `docs/decisions/0019-pings.md`)
- [x] Grouped list, history, search and rules per app
- [x] Do not disturb by schedule, fullscreen app or focus session
- [x] Copy button for login codes

### Safety
- [ ] Off switch for each unofficial feature
- [x] Status, Tray and Keyboard Bits for the Bar
- [ ] Test sign-in, sleep, docking, remote desktop and Explorer restarts
- [ ] Test on Windows Insider builds before each release

### Done when
- [ ] Ten testers keep the Windows taskbar hidden for two weeks
- [ ] No tester has to restart or sign out to get the taskbar back

---

## Phase 5: Flip, Box, Spread and Snap

**Goal:** replace the remaining parts of the Windows shell. Build them in this order.

### 1. Flip
- [x] Windows in order of last use, across screens and desktops (other desktops and two screens not yet checked
  by hand, see `docs/decisions/0023-flip.md`)
- [x] Grid, strip, list and icon layouts
- [x] Quick tap that swaps windows without drawing anything
- [x] Type to filter, close, minimise and pin
- [x] Hand over to Windows' Alt+Tab when Mochi cannot act

### 2. Box
- [x] Pinned groups and folders, and a list of all apps
- [x] Side area for recent files, account and power
- [x] Opens on the Win key without breaking shortcuts such as Win+E (games and unlocking not yet checked by hand, see
  `docs/decisions/0024-box.md`)
- [x] Typing hands over to Pop

### 3. Spread
- [x] All windows at once, with search
- [x] Virtual desktops along one edge, and the Desktops Bit
- [ ] The workspaces of Mochi Tiles on the Bar, in Flip, Spread and Pop (workspaces Bit; see decision 0042; two screens not yet checked)
- [x] Experimental: drag windows between desktops (off by default, checked on Windows build 26300 only, see
  `docs/decisions/0025-spread.md`)

### 4. Snap
- [x] Zones per screen, by mouse or keyboard (screens with different scales not yet checked by hand)
- [x] Save and reopen a set of windows (checked with one closed app, see `docs/decisions/0026-snap.md`)

### Done when
- [ ] Alt+Tab never misses a key press in a week of use
- [x] Flip appears within 30 ms with 30 windows open (5 to 9 ms, debug build, `docs/decisions/0023-flip.md`)
- [ ] Fullscreen games run with the keyboard hook paused

---

## Phase 6: customisation and 1.0

**Goal:** make everything adjustable without editing files, and finish.

### Tune
- [x] Live preview with Bits dragged between zones
- [x] Search across all settings, undo, and reset per setting
- [x] Profiles by screen setup, time or app (screens checked with two screens only, see `docs/decisions/0020-full-tune.md`)
- [x] Settings written back without losing comments in `mochi.toml`
- [x] Profiles that put saved windows back in place (docking a laptop not tried)
- [x] Backup of the settings and lists in one file, restored after a review

### Flavours
- [x] Five built-in looks
- [x] Export and import as one file
- [x] Show every command a Flavour would run, and ask before importing
- [x] Colour templates for Windows Terminal and VS Code

### Mods
- [x] Separate process per plugin, with a documented message format (`docs/mods.md`)
- [x] Permissions shown before a Mod is switched on
- [x] Stop a Mod that hangs or uses too much memory
- [x] Three example Mods, in different languages (`examples/mods`: Rust, Node, Python)

### Remaining Bits
- [x] To-do, Weather, World clock
- [x] Notes, Capture
- [x] If time allows: Wallpapers, Mirror (not yet seen with a real camera), AI (usage readings)

### Release
- [x] Every surface can be read and used through UI Automation ([0043](docs/decisions/0043-screen-readers.md))
- [ ] Heard with Narrator and NVDA; high contrast; full keyboard use
- [ ] Translations
- [ ] Code signing or a Microsoft Store listing
- [ ] User guide and config reference
- [ ] Config format frozen, with automatic upgrades from older versions

### Done when
- [ ] Every budget is met
- [ ] No known crash or data loss bug is open
- [ ] A release candidate has run for two weeks without a serious new bug

---

## If time runs short

Cut in this order. None of these block anything else.

1. Snap
2. Spread
3. AI, Wallpapers and Mirror Bits
4. Browser picker and tab search
5. Box, since Pop covers most of it

Never cut Bounce, the off switches or the measurements.

## After 1.0

Ideas, not promises: a gallery for Flavours and Mods, desktop widgets, a native ARM build, syncing settings through the user's own cloud folder.

## Start this week

1. Create the workspace and the automatic checks.
2. Draw one blurred Blob and animate it.
3. Write the measuring script and record the first numbers.
4. Hide and restore the taskbar, then kill the program 20 times.
5. Catch Win and Alt+Tab, and write down where it fails.
