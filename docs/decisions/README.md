# Decisions

One file per choice, numbered in the order made. Each says what was chosen, what was measured or found, the limits
found, and what was turned down and why. Superseded decisions stay; the newer one links back.

| # | Decision | Status |
| --- | --- | --- |
| [0001](0001-workspace-and-dependencies.md) | Cargo workspace, `windows` crate as the only dependency, unsafe confined to `mochi-windows` | Accepted, amended by 0008 |
| [0002](0002-drawing-with-composition.md) | Draw with Windows.UI.Composition on a no-redirection-bitmap window | Accepted |
| [0003](0003-keyboard-hook.md) | Low-level keyboard hook on its own thread, masked releases, constant reinstalling | Accepted |
| [0004](0004-elevated-windows-and-uiaccess.md) | Accept the gaps around elevated windows; UIAccess as the later fix | Accepted, UIAccess run pending |
| [0005](0005-taskbar-and-bounce.md) | Hide the taskbar with auto-hide plus `SW_HIDE`, saved state on disk, Bounce as watchdog | Accepted |
| [0006](0006-live-previews.md) | Live previews through DWM thumbnails | Accepted |
| [0007](0007-phase-0-outcome.md) | Phase 0 outcome: go on as planned | Accepted |
| [0008](0008-config.md) | mochi.toml read with `toml` and `serde`, errors with line numbers, live reload | Accepted, amends 0001 |
| [0009](0009-bar-and-bits.md) | Bar, Bits and services: one interface thread, pure Bits, services by need | Accepted |
| [0010](0010-blob.md) | The Blob as its own surface in a gap a Bar keeps, sprung by Windows | Accepted |
| [0011](0011-blob-bits.md) | Bits for the Blob: text fields, services owning their data, `IPolicyConfig`, `windows-core` | Accepted, amends 0001 |
| [0012](0012-pocket.md) | Pocket: OLE drag and drop through the shell, references instead of copies | Accepted |
| [0013](0013-puff.md) | Puff: one news service, Blob peek or click-through bubble, volume keys taken from Windows | Accepted |
| [0014](0014-tune-and-fresh.md) | Tune and Fresh: settings in their own process, per-user installer, signed updates, local crash reports | Accepted |
| [0015](0015-name-and-trademarks.md) | Name, domains and trademarks: keep "Mochi Shell" for the alpha, settle one class 9 mark before 1.0 | Checked |
| [0016](0016-tasks-and-crumbs.md) | Tasks and Crumbs: a `Shell_TrayWnd` of Mochi's own above Explorer's, everything passed on to Explorer | Accepted |
| [0017](0017-panel.md) | Panel: the Status Bit's open look, five services, Windows' settings pages when a switch fails | Accepted |
| [0018](0018-pop.md) | Pop: a launcher surface, one service that searches and learns, a small SQLite reader for browser history | Accepted |
| [0019](0019-pings.md) | Pings: Windows' notification listener, a signed identity package registered per user, peeks with quiet times | Accepted, signing certificate pending |
| [0020](0020-full-tune.md) | Full Tune: Bar layout with live looks, search, undo and reset, profiles laid over the everyday settings | Accepted |
| [0021](0021-flavours.md) | Flavours: looks laid under the user's settings, kept in mochi.toml, every command shown before import | Accepted |
| [0022](0022-ai.md) | AI usage: provider-owned sign-in and opt-in subscription checks | Accepted |
| [0023](0023-flip.md) | Flip: Alt+Tab taken by the keyboard hook, windows by last use, a hand-over to Windows' switcher | Accepted |
| [0024](0024-box.md) | Box: the start menu on the Win key, one keyboard hook for the whole shell, one app list for Pop and Box | Accepted, amends 0003 |
| [0025](0025-spread.md) | Spread: every window on Win+Tab, virtual desktops through the registry and Windows' own shortcuts | Accepted |
| [0026](0026-snap.md) | Snap: named zones by Shift-drag or keyboard, and sets of windows kept by app | Accepted |
| [0027](0027-blob-shape.md) | The Blob's shape and motion: plain black, a notch with ears, measured springs | Accepted, amends 0010 |
| [0028](0028-covers.md) | Covers: pictures from the media session, their light behind the player, bars Windows moves | Accepted |
| [0029](0029-look-and-home.md) | The default look lit by the wallpaper, the home tab, and a default Bar with apps and tray | Accepted, amends 0010 and 0027 |
| [0030](0030-weather-todo-world.md) | Weather from Open-Meteo once a place is named, a to-do list in a text file, a world clock without a timer | Accepted |
| [0031](0031-system-readings.md) | Graphics card and drive readings from the kernel; no processor temperature | Accepted |
| [0032](0032-tune-options.md) | Tune drawn from one list of every option, checked against the parser and the template | Accepted, amends 0020 |
| [0033](0033-brand.md) | Mochi's character as logo and icon, Nunito Sans and Fredoka inside the program | Accepted, amends 0021 |
| [0034](0034-releases.md) | Work on `dev`; every merge to `main` is built, signed and published by GitHub as the next version | Accepted, amends 0014 |
| [0035](0035-website.md) | The website is one static page on a branch of its own, `website`, published from there to GitHub Pages | Accepted |
| [0036](0036-poke.md) | Poke: every command from a terminal, answered with what came of it, for the signed-in user only | Accepted, amends 0009 |
| [0037](0037-notes-capture-wallpapers-mirror.md) | Notes as text files, screenshots, wallpapers from a folder, and a camera that is on only while the mirror is open | Accepted, amends 0009 |
| [0038](0038-mods.md) | Mods: Bits in their own process, fenced in by an AppContainer and a window station of their own, sending looks as JSON | Accepted |
| [0039](0039-keyboard-layouts.md) | The Keyboard Bit looks at the layout in use while it shows, and asks the window in front to switch | Accepted |
| [0040](0040-text-and-money.md) | Text from the screen with Windows' own recognition and a picker of Mochi's; exchange rates from the European Central Bank | Accepted |
| [0041](0041-profile-windows-and-backup.md) | Profiles put saved windows in place without starting programs; a backup is one TOML file, restored while the shell is stopped | Accepted |
| [0042](0042-tiles-workspaces.md) | Windows on hidden workspaces of Mochi Tiles stay in Flip, Spread, Pop and the taskbar: Tiles marks them, and shows one when asked; the Workspaces Bit asks it what there is | Accepted |
| [0043](0043-screen-readers.md) | Screen readers are answered from a scene, the window in words, made from the labels there were | Accepted |
| [0044](0044-one-thing-first.md) | Each panel shows one thing first, the accent marks what is on, chosen or moving, and row buttons wait for the pointer | Accepted, amends 0029 |
| [0045](0045-popovers-from-their-pill.md) | Popovers grow out of the pill they belong to, in a window larger than their panel | Accepted, amends 0009 |
| [0046](0046-flavours-with-an-accent.md) | Flavours have an accent and a glow of their own on nearly black or white panels | Accepted, amends 0021 |

All measurements were taken on one machine: Windows build 26300, 20 logical processors, main screen 3440×1440 at
100%, second screen 1440×2560 left of it. Rerun them on other machines before relying on exact numbers.
