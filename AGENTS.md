# Repository Guidelines

## Project Overview

Mochi Shell is a lightweight native Rust desktop shell for Windows 11. It will replace the taskbar, Start, Alt+Tab, tray and quick settings, and add a launcher and a central island (the Blob). The repo holds the Phase 0 proof of concept: a Blob, a keyboard hook, taskbar hiding with crash recovery, live previews, and probes against elevated windows. Phase 0 code may be thrown away; the measurements and decisions in `docs/` must not be.

## Architecture & Data Flow

- **One interface thread that never waits.** It runs the Win32 message loop (`mochi_windows::window::run_message_loop`). Other threads hand work back through an `mpsc` channel plus `Waker::wake()`, which posts a message so the window handler gets `WindowEvent::Wake` and drains the channel (`app/src/roles/shell.rs`).
- **Keyboard hook thread** (`core/mochi-windows/src/keyboard.rs`): it only feeds `mochi_core::keys::KeyMachine`, sends shortcuts on, and returns. It reinstalls itself after late callbacks, late timer ticks, and every 30 s. Never do slow work on it: while it is blocked, all system keyboard input waits.
- **Drawing:** Windows.UI.Composition on `WS_EX_NOREDIRECTIONBITMAP` windows (`composition::Glass`). Springs and expression animations run in DWM, with no per-frame Rust code. Geometry is pure code in `mochi-ui`.
- **Taskbar:** `app/src/taskbar_guard.rs` starts Bounce, saves `%LOCALAPPDATA%\MochiShell\taskbar.state`, then turns on auto-hide and hides the taskbar. If Mochi dies, `mochi bounce --watch <pid>` restores the taskbar. Never end or replace Explorer.
- **Roles:** one exe, `app/src/args.rs` picks the role: `shell` (default), `blob`, `keys`, `taskbar`, `crash-test`, `previews`, `elevated`, `bounce`, `dummy`. Planned Tune and Poke follow the same pattern.

## Key Directories

| Path | Responsibility |
| --- | --- |
| `app/` | `mochi.exe`: argument parsing, roles (`src/roles/*.rs`), taskbar guard, manifest embedding (`build.rs`) |
| `core/mochi-core/` | Platform-free logic: `geometry::Rect`, `keys` state machine, `taskbar::SavedTaskbar` file format |
| `core/mochi-windows/` | Every system call and all `unsafe`, as safe functions: windows, composition, hook, taskbar, processes, elevation, thumbnails |
| `core/mochi-glaze/` | Theme tokens (`Glaze::MOCHI`): tint, Blob sizes in DIPs, springs |
| `core/mochi-ui/` | Pure layout: Blob frames and host rectangle per scale, preview grid |
| `scripts/` | `measure.ps1` (budgets), `uiaccess.ps1` (signed UIAccess install; needs admin) |
| `docs/` | `footprint.md` (measurements), `decisions/` (choices, results, limits, rejected options) |

Later phases add `services/`, `bits/`, `surfaces/`, `tools/` per the project description PDF.

## Development Commands

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release                     # target/release/mochi.exe
cargo run -- blob --cycle-ms 1500         # Blob only, toggling; right-click quits
cargo run -- keys --self-test             # hook stall/recovery check
cargo run --release -- crash-test --runs 20   # hides the real taskbar 20 times
scripts/measure.ps1 [-Arguments blob] [-Record]
mochi taskbar restore                     # if a taskbar is ever left hidden
```

CI (`.github/workflows/ci.yml`, windows-latest) runs fmt, clippy `-D warnings`, tests, release build, and a 10 MB size check.

## Code Conventions & Common Patterns

- Every file opens with a one-sentence `//!` (Rust) or comment/help block (scripts, manifest) stating its purpose.
- `unsafe_code = "forbid"` everywhere except `mochi-windows`, which denies `unsafe_op_in_unsafe_fn`. Put each unsafe call in its own block, with a `// SAFETY:` note when it dereferences pointers.
- Keep pure logic in `mochi-core`/`mochi-ui`/`app/src/args.rs`, with `#[cfg(test)]` tests beside it. Platform code returns `mochi_windows::Result` (`windows::core::Result`); `app` uses `crate::Result` (`Box<dyn Error>`, default `ExitCode`).
- Window handlers are `FnMut(Window, WindowEvent)` closures. A handler is not re-entered: events it triggers synchronously for its own window are dropped. Code that destroys its window from inside the handler must also call `window::quit()`.
- Per-thread state (hook, WinEvent callbacks) lives in `thread_local!`, not globals. Drop guards undo system changes (`KeyboardHook`, `Keeper`, `Thumbnail`, `TaskbarGuard`).
- Sizes in Glaze are DIPs; multiply by `window.dpi() / 96` for physical pixels. Respect `system::animations_enabled()`.
- Off means off: an unused feature creates no window, thread, timer or hook (e.g. the shell starts the hook only with keys on).
- rustfmt: `max_width = 120`, `use_small_heuristics = "Max"`.

## Important Files

- `ROADMAP.md`: phases, rules for every change, budgets; Phase 0 checkboxes reflect what is verified.
- `Mochi Shell project description.pdf`: product brief; pp. 12–15 cover architecture, Windows limits and the target layout.
- `app/src/main.rs` (entry), `app/src/args.rs` (`USAGE`), `app/mochi.manifest` (DPI, `uiAccess` flipped by `MOCHI_UIACCESS=1`).
- `docs/decisions/0007-phase-0-outcome.md`: what carries into phase 1.

## Runtime/Tooling Preferences

- Windows 11, MSVC Rust toolchain, Rust ≥ 1.88 (edition 2024, let-chains). Cargo only.
- Dependencies: `windows` 0.62 and `windows-numerics` 0.3, nothing else. A new dependency needs a decision record. No web view, Electron, Tauri or embedded browser.
- Release profile: `opt-level = "s"`, LTO, `panic = "abort"`, stripped. Crash recovery is Bounce's job, not unwinding.
- Scripts must run in Windows PowerShell 5.1 and PowerShell 7.

## Testing & QA

- Unit tests are plain `cargo test`; no coverage threshold. Test pure logic; Windows behaviour is checked with the experiment roles.
- After changing behaviour, run the matching role: `keys --self-test`, `crash-test` (taskbar; must be 20/20), `previews --spawn 10 --seconds 5`, `elevated --activate` (needs an elevated window open; Task Manager auto-elevates for admins), and `scripts/measure.ps1` (exit 1 when a budget breaks).
- Budgets: Phase 0 idle memory under 25 MB; later 45 MB (default) / 80 MB (everything on), idle processor 0.1%, exe 10 MB, Pop 50 ms, Flip 30 ms. Record results with `-Record` and add limits to `docs/decisions/`.
- Rules for every change (ROADMAP): 100/150/200% and mixed-DPI screens, keyboard-only use, animations off.
- Elevated foreground windows block injected input and hide keys from the hook, so automated key tests fail while one has focus.
