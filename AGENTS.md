# Repository Guidelines

## Project Overview

Mochi Shell is a lightweight native Rust desktop shell for Windows 11. It will replace the taskbar, Start, Alt+Tab, tray and quick settings, and adds a launcher (Pop) and a central island (the Blob). Phase 0 (proof of concept) is done; Phase 1 built the Bar and the first Bits (Clock, Window, Media, System, Power, Custom), configured by `mochi.toml`; Phase 2 has the Blob (styles, four states, activities, peeks, tabs) and its Bits (Media with output devices and lyrics, Calendar with reminders and ICS links, Timers, Clipboard, Pocket with drag and drop in and out) and Puff (volume, microphone, brightness, Caps Lock, battery and device pop-ups), Tune (the settings window, its own process) and Fresh (per-user installer and uninstaller, signed updates after a click, local crash reports). Phase 3 has Pop (the launcher: apps, files, browsers, settings, windows, processes, commands, answers, web shortcuts, snippets, scripts, learning; and the launcher Bit); Poke is not built yet. Phase 4 has Tasks (the taskbar's apps: pins, previews, jump lists, progress, Win+number), Crumbs (tray icons with rules, the way back to Windows' tray), the Panel and Pings (notifications by app, history, rules, quiet times, login code copying, and Mochi's identity package). Phase 5 has Flip (Alt+Tab: windows by last use across screens and desktops, four layouts, quick tap, filter, close/minimise/pin, hand-over to Windows' switcher) and Box (the start menu on Win: pinned groups and folders, all apps, recent files, account, power, typing into Pop), Spread (every window on Win+Tab, virtual desktops, the desktops Bit) and Snap (zones by Shift-drag or keyboard, saved sets of windows, the snap Bit). See `ROADMAP.md` for what is next and `docs/decisions/` for why things are the way they are.

## Architecture & Data Flow

```
services (threads) ─Event─▶ channel ─wake─▶ controller window (app/src/roles/shell.rs)
config watch, command pipe ───────────────▶        │ events, commands, Slot       ▲ Outgoing (actions, drops, Rearranged)
                                                   ▼                              │
                         Host (surfaces/bar) + Blob (surfaces/blob) + Puff ──▶ Bits (pure) ┘
```

- **One interface thread that never waits.** It owns the controller window, `mochi_bar::Host`, `mochi_blob::Blob`, every Bar, popover and Blob window, and every Bit. Blocking work runs on service threads that send `mochi_core::events::Event`s through a `mochi_services::Sink` (channel plus `Waker`). The controller drains them on `WindowEvent::Wake`.
- **Bits are pure** (`bits/`): `update(&Event) -> bool`, `closed()`/`open()` return `mochi_ui::Node` trees, and clicks return `Response`/`Action`. For the Blob they also give a `title()` (tab name), `live()` (an `Activity` while something runs) and `take_peek()` (a one-off `Activity`), each with a `Level`. They declare `Need`s. After each wake, the controller reconciles the needs of visible Bars and the placed Blob with `Services::reconcile`, so a service runs only while a visible Bit needs it.
- **Surfaces never call the app or each other.** Clicks and keys become `mochi_core::command::Outgoing` items collected by `take_outgoing()`. Window events that arrive while a surface is borrowed are queued and handled afterwards; keep this pattern and never call back into the app from a window handler.
- **Drag and drop (`mochi_windows::dragdrop`, OLE through the shell).** The Blob's window is a drop target while a tab's Bit says `takes_drops()`; a drop becomes `Outgoing::Dropped(Vec<Carried>)`, which the controller sends to the Pocket service. Buttons wrapped in `Node::draggable(Drag)` can be dragged out: the Blob records the drag in its window handler and runs `dragdrop::drag_out` (a modal loop) only once its state is released, then runs `Drag::after` with the drop's `Effect`. Drop targets offer copy, never move.
- **Puff** (`surfaces/puff/`, `services/puff/`): the Puff service sends `Event::Puff(PuffNews)` (news, not state); the controller gives it to `Blob::puff` as a peek that replaces Puff's previous one, or to `Puff::show` (a click-through overlay bubble). With `hide_windows`, `KeyPolicy::take_volume` makes the keyboard hook swallow the volume keys and the service steps the volume itself, so Windows' own pop-up never appears.
- **Items and the taskband (Phase 4).** A Bit's look can hold `Node::Item`s with a key; the Bar, popovers and the Blob give them hover, left/right/middle clicks, the keyboard ring, drag to reorder and peeks with live previews, and ask the pure Bit what each does (`item_click`, `item_look`, `item_moved`). The Tasks and Tray services share one `mochi_windows::taskband::Taskband`: a hidden topmost `Shell_TrayWnd` above Explorer's that receives tray icons and `ITaskbarList3` updates and forwards all of them to Explorer, so dropping it loses nothing. Never stop forwarding, and never terminate Explorer. Decision 0016.
- **Pop** (`surfaces/pop/`, `services/pop/`): a surface with its own focusable window that owns the query text and never searches. Each change goes out as `Outgoing::Request(ServiceCommand::PopQuery { seq, text })`; the Pop service (`Need::Pop(PopSettings)` from `Config::pop_settings`) answers with `Event::Pop(PopResults)` (older `seq`s are dropped) and a second one with the same `seq` once files arrive from Everything or Windows' index. The service owns the index (Start apps, browsers read with its own SQLite reader `services/pop/sqlite.rs`, windows, processes) and `pop.txt` (picks). Scoring, answers (calculator, units, dates, zones, colours), prefixes, settings pages and learning are pure in `mochi_core::pop`; ranking in `services/pop/index.rs`. Every result action is a command (`shell.launch`, `text.paste`, `window.focus` …). Decision 0018.
- **Flip** (`surfaces/flip/`, `services/flip/`): the Flip service (`Need::Flip(FlipSettings)` from `FlipConfig::settings`) owns a keyboard hook with `catch_alt_tab` and a foreground watch; it keeps the order of last use (`mochi_core::flip::Recent`), lists windows with `tasks::switch_windows` (plus other virtual desktops through `VirtualDesktops`), looks each window's app and icon up once, and sends `Event::Flip(FlipNews::Open/Step/Commit/Cancel)`. The surface keeps the choice and filter (pure `logic.rs`), shows after `[flip] delay` (a quicker release switches without drawing), takes the keyboard, and answers `Open` with `ServiceCommand::FlipAck`. Without an ack in 250 ms, on `FlipHandOver`, or in exclusive fullscreen, `KeyboardHook::hand_over` gives the Alt+Tab under way to Windows' switcher. Live previews use `mochi_windows::thumbnails::Previews`. Decision 0023.
- **Box** (`surfaces/box/`, `services/box/`): the Box service (`Need::Box(BoxSettings)` from `BoxConfig::settings`; the config field is `Config::start`, since `box` is a keyword) takes Win taps and sends the command `box.open`, and sends `Event::Box(BoxNews)` with apps, pins (`mochi_core::pins`, kept in `box.txt`), recent files, the account and the icons asked for. The surface applies each `PinEdit` to its own copy and sends the same edit as `ServiceCommand::BoxEdit`. Typing runs `pop.open` with all that was typed; the controller hands the window in front before on between Pop and Box (`previous`, `returns_to`). A surface that loses the keyboard to another of Mochi's must not hide inside `Activated(false)`, or keys are lost (`Inner::leave`). Decision 0024.
- **One keyboard hook.** Every `KeyboardHook` in the process shares one hook thread and one `KeyMachine` (`keyboard.rs`); a policy only says which shortcuts its owner wants. Start's apps are likewise read once, by `services/apps.rs`, for Pop and Box.
- **Spread** (`surfaces/spread/`, `services/spread/`): `spread.open` (Win+Tab through the shared hook) sends `ServiceCommand::SpreadList`; the answer `Event::Spread(SpreadNews)` opens the surface, or refreshes it when open. Its state wraps `mochi_flip::logic::State`, and its tiles are drawn by `mochi_flip::view::Draw`. Desktops are read from the registry (`mochi_windows::desktops::read`/`watch`) and changed by pressing Windows' shortcuts (`step`, `add`, `close`; the `desktops.*` commands run in the controller). `desktops::move_window` uses an undocumented interface: only ever call it in the `move-window` helper process. Decision 0025.
- **Snap** (`surfaces/snap/`, `services/snap/`): the service hears drags through `placement::MoveWatch`, moves windows (`placement::place`, async, repeated after 120 ms) and keeps `snap.txt`; it sends `Event::Snap(SnapNews)` for the click-through overlay and `Event::Workspaces` for the snap Bit. Zones, directions and matching saved windows are pure in `mochi_core::snap`. Decision 0026.
- **Pings** (`bits/pings/`, `services/pings/`, `mochi_windows::notifications`): the service reads Windows' `UserNotificationListener` every 2 s (its change event fails for desktop apps), merges the toasts into a history (`history.rs`, `pings.bin` with `save`, rules in `pings.txt`) and sends `Event::Pings`; `pings.*` commands are read by `mochi_core::pings::service_command`. The Bit decides peeks and quiet: manual, `quiet_hours`, fullscreen (`PingsState::busy`) and focus sessions, which the controller learns from `Bit::focusing` and sends to every Bit as `Event::Focus`. Login codes come from `mochi_core::pings::login_code`. Decision 0019.
- **Identity package** (`tools/fresh/identity.rs`, `mochi_windows::identity`): a package with external location `MochiShell.Identity` that Mochi packs itself; mochi.exe's manifest names it in an `<msix>` element whose publisher `app/build.rs` takes from `MOCHI_IDENTITY_PUBLISHER`. `release.ps1 -Certificate` signs it and embeds it (`MOCHI_IDENTITY_PACKAGE`); `install` registers it per user, `uninstall` removes it. Windows refuses to start an exe naming the unsigned-package OID publisher, so identity always needs a signed package.
- **The Panel is the Status Bit's open look** (`bits/status/`), not a surface. Its tiles and sliders send explicit commands (`network.wifi off`, `audio.volume 0.4`); `mochi_core::panel` maps each Panel command to a `Need` and a `ServiceCommand` for the network, bluetooth, audio, display or power service. A switch Windows refuses or undoes makes the service open its settings page and resend the true state. Decision 0017.
- **The Blob sits in a Bar's gap.** A Bar zone listing `"blob"` keeps a gap; `Host::blob_slot()` reports it as a `mochi_core::geometry::Slot`, and the controller calls `Blob::place` when it changes (`Outgoing::Rearranged`). No slot means no Blob window. State choice and activity ranking are pure (`surfaces/blob/logic.rs`); the shape is a `composition::Morph` (with ears for a notch, and a shadow when open) that Windows springs with `Motion::BLOB`, inside a fixed window (560×620 DIPs and a margin) whose input region follows the shape. It is black unless `[blob] surface = "glaze"` (`app/src/theme.rs` `blob`). Decision 0027.
- **Home and the wash.** The Blob's first tab is the `home` Bit (greeting, date, time) with the cards of the other tabs (`Bit::glance`: `Glance::Tile` or `Glance::Wide`) put under it by `mochi_bits::home::with_cards`; a new Bit for the Blob should offer one. `Theme::wash` holds two wallpaper colours; every surface draws `DrawOp::wash` under its own ops. Decision 0029.
- **Covers** (`mochi_windows::media`, `pictures`): the Media service reads a track's cover once per track into a `Picture` (cheap to clone, equal by content) with the colour that stands for it. `Node::Picture`, `Node::Glow` (light behind everything else, dimmed for the text on it) and `Node::Bars` draw it; moving bars are child visuals `Painter::draw` puts on the surface and Windows animates, kept while nothing about them changes. Decision 0028.
- **Drawing:** `Node` → `mochi_ui::layout` (pure, DIPs) → `DrawOp`s and `Hit`s → `mochi_windows::paint::Painter` (Direct2D/DirectWrite onto composition surfaces) or `render_png` (WIC, no GPU). Panels (glass or solid rounded rects) come from `composition::Layer`.
- **Commands:** every action has a name (`mochi_core::command::BUILT_IN`, plus `bit.<id>.<name>`). Clicks, `[keys]` hotkeys and `mochi run` (named pipe) all go through `Controller::command`. `blob.*` goes to the Blob; `bit.<id>.open` goes to the Bars first, then the Blob's tab; other Bit commands go to every copy of the Bit. `Action::parse` reads a command, a URI (`ms-settings:`, `https:`) or a command line.
- **Config:** `mochi_core::config::Config::parse` (serde + toml with `Spanned` values) then `mochi_bits::resolve::resolve`. Errors are `ConfigError { line, message }`; a broken file keeps the last good settings and shows a warning pill.
- **Tune and Fresh** (`tools/tune/`, `tools/fresh/`) are roles of the same `mochi.exe` (`tune`, `install [--update]`, `uninstall`, `release keygen|sign`); an executable named `*setup` installs when started without arguments. Tune never talks to the shell: each change re-reads mochi.toml, edits it with `mochi_core::edit` (comments kept), and writes it only if `Config::parse` accepts the result; the shell's file watch applies it. Its windows use `tools/tune/kit.rs` (`WindowKind::App`, a solid panel, `mochi_ui` layout and `controls`; blocking work on a thread that wakes the window).
- **Phase 0 experiments** remain as roles (`keys`, `taskbar`, `crash-test`, `previews`, `elevated`), and Bounce restores the taskbar if Mochi dies while hiding it.

## Key Directories

| Path | Responsibility |
| --- | --- |
| `app/` | `mochi.exe`: argument parsing (`src/args.rs`), roles (`src/roles/*.rs`), theme building (`src/theme.rs`), taskbar guard |
| `core/mochi-core/` | Platform-free: events/needs, commands/actions, config schema, hotkey parsing, time/locale types, key state machine |
| `core/mochi-windows/` | Every Windows call and all `unsafe`: windows, composition, paint, appbar, monitors, hotkeys, media, sysinfo, power, pipe, filewatch, http, clipboard, audio, volume, dragdrop, crypto (CNG SHA-256, ECDSA P-256), registry (HKCU), shortcut (.lnk), crash (native crash filter), taskband (Mochi's own `Shell_TrayWnd`), tasks, tray, jumplist, icons, network, bluetooth, display, mixer |
| `core/mochi-glaze/` | `Theme`, `Palette` (dark, light, tinted, wallpaper `dominant`), text sizes, springs |
|`core/mochi-ui/`|`Node`, `layout`, `DrawOp`/`Hit`/`Laid`, `Measure` trait, `glyph` constants, `controls` (focus, hover, slider and keep-open rules shared by popovers and the Blob)|
|`services/`|One folder per service (`clock/`, `foreground/`, `media/`, `system/`, `power/`, `output/`, `config/`, `commands/`, `audio/`, `clipboard/`, `reminders/`, `pocket/`, `puff/`, `tasks/`, `tray/`, `network/`, `bluetooth/`, `display/`, `pings/`, `flip/`, `box/`, `spread/`, `snap/`, `desktops/`); `windows.rs` (window names and icons for Flip and Spread); `store.rs` for files in `%LOCALAPPDATA%\MochiShell`|
| `bits/` | One folder per Bit with `mod.rs`, `config.rs`, `logic.rs`, `view.rs`; `KINDS` in `lib.rs`; `resolve.rs`, `options.rs` |
|`surfaces/bar/`|`Host`, `Bar` (window, app bar, pills, items and their drag, focus, Blob gap), `Popover`, `Peek` (live previews beside an item), `Tooltip`, pure `geometry.rs`|
|`surfaces/pop/`|`Pop` (launcher window, focus hand-back), pure `logic.rs` (selection, action list, keys), `view.rs` (drawing, render samples), `geometry.rs`|
|`surfaces/flip/`|`Flip` (switcher window, delay timer, previews, focus hand-back), pure `logic.rs` (choice, filter, keys, window buttons), `view.rs` (grid, strip, list, icons; render samples), `geometry.rs`|
|`surfaces/spread/`|`Spread` (overview window over a work area), pure `logic.rs` (desktops, dragging, over Flip's state), `view.rs` (tiles, desktop strip, render samples)|
|`surfaces/snap/`|`Snap` (click-through zones while dragging), `view.rs`|
|`surfaces/box/`|`BoxMenu` (start menu window), pure `layout.rs` (places, scrolling, arrow keys), `logic.rs` (pages, menus, naming, dragging), `view.rs` (drawing, render samples), `geometry.rs`|
|`services/pop/`|The Pop service: `index.rs` (sources and ranking), `browsers.rs` (Chromium and Firefox profiles, bookmarks, history), `sqlite.rs` (read-only SQLite and WAL reader), `fixtures/` (made by `make.py`)|
|`surfaces/puff/`|`Puff` (click-through bubble window, placement in `geometry.rs`, `view::look` shared with the Blob's peek)|
|`surfaces/blob/`|`Blob` (commands, events, tabs, peeks), `island.rs` (window, `Morph`, input region), pure `logic.rs`, `geometry.rs`, `view.rs`|
|`bits/{home,media,calendar,timers,clipboard,pocket}/`|The Blob's Bits; `calendar/ics.rs` reads ICS feeds (`mochi_core::json` reads JSON for Custom, lyrics and Pop's browsers)|
|`tools/tune/`|Tune, setup and uninstall windows: `kit.rs` (app window), `fields.rs` (every option with its name, range and default), `edits.rs` (pure mochi.toml changes, tested), `settings.rs` (state and actions), `settings/sections.rs` (what each section shows), `settings/page.rs` (layout), `setup.rs`|
|`tools/fresh/`|`install.rs` (per-user install, Run value, uninstall), `update.rs` (signed manifest, download checks), `crash.rs` (reports, issue URL), `release.rs` (key and signing), `identity.rs` (identity package: manifest, .msix writer, register and remove)|
|`assets/`|`make.py` draws the logo and icon (`brand/`), makes the embedded fonts (`fonts/`) and prints `Mark::Mochi`; run it with `uv run assets/make.py`, never edit its output. `screenshots.py` makes the README's pictures the same way|
|`site/`|The website (decision 0035): one static page, published to GitHub Pages by a push to `dev`. Describe only released features. `uv run assets/site.py` makes its `pictures/` and `fonts/`|
|`scripts/`, `docs/`|`measure.ps1`, `uiaccess.ps1`, `version.ps1` (the next release's version), `release.ps1` (release build, manifest, signature); `config.md` (every option), `privacy.md` (everything that goes online or is stored), `footprint.md`, `decisions/`, `screenshots/` (README images, made by `assets/screenshots.py` from `mochi render --scale 150`)|

## Development Commands

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run                                   # the Bar, with %APPDATA%\MochiShell\mochi.toml (defaults if missing)
cargo run -- --config my.toml --exit-after-ms 10000
cargo run -- run bit.clock.open             # send a command to the running shell
cargo run -- commands                       # every command and Bit kind
cargo run -- render [clock] [--open] --scale 150   # PNGs of Bits with sample data in target\render
cargo run -- render blob --scale 150               # the Blob's rest, live, peek and open looks
cargo run -- render puff                           # Puff's pop-ups, one per kind
cargo run -- render pop                            # Pop's looks: suggestions, answers, results, the action list
cargo run -- render flip                           # Flip's looks: each layout, a filter, no match, Ctrl+Alt+Tab
cargo run -- render spread                         # Spread's looks: all windows, a filter, dragging, desktops at the left
cargo run -- render snap                           # Snap's zones, one picture per built-in layout, and the snap Bit
cargo run -- render box                            # Box's looks: pins, all apps, a folder, a menu, naming, dragging
cargo run -- run flip.open                         # open Flip staying open (as Ctrl+Alt+Tab); Alt+Tab is the hook's
cargo run -- run pop.open ">"                      # open Pop with a prefix (the shortcut, Alt+Space, can take focus; this cannot)
cargo run -- run blob.peek Build finished          # drive the Blob: blob.open [id], blob.tab next, blob.close
cargo run -- render tune                           # Tune's sections and a search, with sample settings
cargo run -- tune                                  # the settings window; edits %APPDATA%\MochiShell\mochi.toml
cargo run -- install | uninstall                   # REAL per-user install/uninstall of this build (HKCU, Start menu)
cargo run -- identity                              # package identity: status; register [--package F.msix], remove, pack F
scripts/release.ps1 -Notes "..." [-Certificate <thumbprint>]   # dist\v<version>\: setup, mochi-update.txt and its .sig; with a certificate, the signed identity package embedded
scripts/measure.ps1 -MemoryBudgetMB 45 [-Record]
```

Only one shell runs per session (the command pipe refuses a second one). CI (`.github/workflows/ci.yml`) runs fmt, clippy, tests, a release build and a 10 MB size check.

**Branches and releases (decision 0034).** Work on `dev`, never on `main`. Every push to `main` that passes CI is published as the next version (0.1.0, 0.1.1 …, chosen by `scripts/version.ps1` from Cargo.toml and the tags), so merge `dev` into `main` only when the user asks for a release. Commit subjects become the release notes: write them for users. A new series starts by setting Cargo.toml's version, e.g. `0.2.0`. A push to `dev` publishes a preview installer.

## Code Conventions & Common Patterns

- Every file opens with a one-sentence `//!` doc stating its purpose. rustfmt: `max_width = 120`, `use_small_heuristics = "Max"`.
- `unsafe_code = "forbid"` everywhere except `mochi-windows`, which denies `unsafe_op_in_unsafe_fn`; give each unsafe call its own block and add `// SAFETY:` notes on pointer dereferences. WinRT calls count as system calls: they belong in `mochi-windows`.
- **Adding a Bit:** create `bits/<name>/` (`mod.rs` with `pub const KIND: Kind`, `config.rs` using `options::only/string/duration`, `logic.rs` with tests, `view.rs`), then add one entry to `KINDS`. Keep it pure: no I/O, threads or Windows calls. Return `true` from `update` only when a visible value changed. Give it a `title()` for its Blob tab; add `live()` for something running and `take_peek()` (hand each peek out once) when it has news. Give `sample()` events for `mochi render`, and document its options in `docs/config.md`.
- **Adding a service:** add a `Need` variant if needed, a folder in `services/`, and a branch in `start()`. Run on a named thread, send the current state at once, and stop and join promptly on drop. Never block in WinRT event handlers; forward the event to the service thread.
- **Adding a setting:** give it a default, a range or value check with a `Spanned` line, a test in `config.rs`, a line in `docs/config.md` and `TEMPLATE`, and a `Field` in `tools/tune/fields.rs` (its tests fail when Tune or the template lacks an option).
- Headings (names of pages, panels and their parts) use `Text::heading()` or `Font::heading`; values, times and the user's own words use the text font, whose digits are all as wide.
- Sizes are DIPs; multiply by `Monitor::scale()` or `dpi / 96` for pixels. Respect `Theme::motion`, which combines `glaze.motion` and Windows' animation setting.
- Off means off: an unused Bit or service creates no window, thread, timer or hook; hidden Bars need no services.
- Shared rules go in one place: keyboard focus, slider, text-field and keep-open behaviour live in `mochi_ui::controls`; the latest-state cache key is `Event::state_key`; durations parse with `mochi_core::time::parse_duration`; dates and times use `LocalTime` arithmetic in `mochi_core::time` and plain words `mochi_core::when`; COM set-up is `mochi_windows::com::Com`.
- **Never delete or overwrite a user's file.** Pocket keeps paths, not copies; the only files it deletes are its own saved copies in `%LOCALAPPDATA%\MochiShell\pocket\`, and new files are created with `create_new` under a free name.
- **State that outlives a run belongs to a service** (reminders, clipboard, pocket): it owns its file through `mochi_services::store` and sends the list as an event; Bits change it with named commands routed in `Controller::command`. Web fetches go through `Need::Output` with a URL, not a new service.
- **Text fields:** `Node::input(value, placeholder, "bit.<id>.<cmd>", width).on_submit(cmd)`. The Bit keeps the text: typing runs the change command with the whole new text; surfaces handle focus, caret and keys.
- **Online:** anything Mochi sends over the network must be off by default or follow from an address the user typed or a click, and be listed in `docs/privacy.md` (the promise is that nothing goes online unless listed there), `docs/config.md` and the decision record, in the same change.
- **App windows (`tools/tune/kit.rs`):** implement `kit::App` (`view`, optional `sidebar`, `act` on button/field commands, `woke` for thread results). A window handler never hears events its own synchronous calls send (`WM_DESTROY` from `destroy`), so call `window::quit()` right after `destroy()`. Keep the logic that decides a mochi.toml change in pure functions with tests (`edits.rs`), and keep every section inside the smallest width and the sidebar inside the smallest height (layout tests); sections scroll.
- **Installing touches the real account.** `mochi install` writes `%LOCALAPPDATA%\Programs\MochiShell`, Start menu shortcuts and HKCU keys; test install logic against a temp folder and a test registry key, and uninstall after any desktop check.

## Important Files

- `ROADMAP.md`: phases, rules for every change, budgets; checkboxes show what is verified.
- `docs/config.md`: every mochi.toml option; `core/mochi-core/src/config.rs` `TEMPLATE` mirrors it.
- `README.md`, `docs/privacy.md`, `.github/ISSUE_TEMPLATE/`: the public face. Keep the README's numbers and shortcuts true, and blank issues enabled (Tune's crash report Send opens `/issues/new` with the report filled in).
- `docs/decisions/0015-name-and-trademarks.md`: the name check; `github.com/barttob/mochi` must be public before a release.
- `docs/decisions/0009-bar-and-bits.md`, `0010-blob.md`, `0011-blob-bits.md`, `0012-pocket.md`, `0013-puff.md`, `0014-tune-and-fresh.md`, `0018-pop.md`: architecture, measurements and known limits of Phase 1, the Blob, its Bits, Pocket, Puff, Tune, Fresh and Pop.
- `tools/fresh/update.rs` `PUBLIC_KEY`: the update signing key Mochi trusts; the private half lives in `%USERPROFILE%\.mochi-release` and as the secret `MOCHI_UPDATE_KEY` of GitHub's `release` environment. Never print it.
- `app/src/roles/shell.rs` (controller), `surfaces/bar/lib.rs` (Host), `surfaces/blob/lib.rs` (Blob), `bits/bit.rs` (the `Bit` trait), `bits/lib.rs` (`KINDS`), `services/lib.rs` (`Services`).

## Runtime/Tooling Preferences

- Windows 11, MSVC Rust toolchain, Rust ≥ 1.88 (edition 2024). Cargo only.
- Dependencies: `windows` 0.62, `windows-core` 0.62 (COM macros, mochi-windows only), `windows-numerics` 0.3, `serde`, `toml`. Anything else needs a decision record. No web view, Electron, Tauri or embedded browser.
- Release profile: `opt-level = "s"`, LTO, `panic = "abort"`, stripped. Settings in `%APPDATA%\MochiShell`, state in `%LOCALAPPDATA%\MochiShell` (`%LOCALAPPDATA%\Mochi` belongs to another app).
- Scripts must run in Windows PowerShell 5.1 and PowerShell 7.

## Testing & QA

- `cargo test --workspace` covers pure logic (config, commands, layout, geometry, Bits, Blob states and ranking), services with temp files and pipes, painting to PNG, and visual tests in `app/src/roles/render.rs` (every closed look fits a 36-DIP Bar; open-look controls stay inside their bounds; Blob looks fit their boxes; everything renders at 100/150/200%).
- Check behaviour on the real desktop: run the shell, drive it with `mochi run …` or the `[keys]` shortcuts, and screenshot. Elevated foreground windows (e.g. Task Manager) block injected input, so close them first.
- Budgets: idle memory 45 MB (default) / 80 MB (everything on), idle processor 0.1%, exe 10 MB, Pop 50 ms, Flip 30 ms. Measure with `scripts/measure.ps1`, record with `-Record`, and write limits into `docs/decisions/`.
- Rules for every change (ROADMAP): 100/150/200% and mixed-DPI screens, keyboard-only use, animations off.
