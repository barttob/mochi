# Repository Guidelines

## Project Overview

Mochi Shell is a planned lightweight, native Rust desktop shell for Windows 11. It aims to replace parts of the Windows shell (taskbar, Start, Alt+Tab, tray, and quick settings) and add a launcher and a configurable central island. The repo is at Phase 0 (proof of concept): start with workspace setup and isolated Windows experiments, not later features.

## Architecture & Data Flow

- **Planned UI flow:** Clicks, shortcuts, and eventually CLI requests invoke named Core commands. Slow work runs off the single UI thread and returns via events. The dedicated keyboard-hook thread only forwards key input. Surfaces communicate through Core commands and events; they never import each other.
- **Shared state and services:** Use Core's service registry rather than creating duplicate services per view. A service starts with its first consumer and stops with its last. Prefer events; poll only while visible. For example, Pop and Box share an app index, and the Status Bit and Panel share a network service.
- **Process boundaries:** Tune (settings), Poke (CLI), and out-of-process Mods talk to the main shell via a local named pipe. Tune, Poke, and Bounce (recovery) are roles of the same executable. Save the original taskbar state before hiding it; Bounce restores it after a crash. Never terminate or replace Explorer.

## Key Directories

All paths below are proposed, not present in the Phase 0 checkout.

| Path | Responsibility |
| --- | --- |
| `app/` | `mochi.exe` entry point, startup, role selection |
| `core/mochi-core/` | Events, configuration, commands, service registry |
| `core/mochi-windows/` | All system calls and `unsafe` code |
| `core/mochi-glaze/`, `core/mochi-ui/` | Shared theme tokens and drawing primitives/controls, respectively |
| `services/`, `bits/`, `surfaces/` | Shared data providers, widgets, and shell views, respectively |
| `tools/`, `scripts/`, `docs/` | Companion roles/tools, automation, and measurements/decisions, respectively |

## Development Commands

No runnable commands yet: there is no Cargo manifest, CI workflow, or script. Once the workspace exists, use standard Cargo commands such as `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, and `cargo build --workspace --release`. Once the app crate exists, run it on Windows with `cargo run --manifest-path app/Cargo.toml`. Phase 0 calls for formatting, linting, tests, and a release build on every GitHub push.

## Code Conventions & Common Patterns

- Give each surface and Bit `mod.rs`, `config.rs`, `logic.rs` (pure and tested), and `view.rs`. Open each source file with one sentence explaining its purpose. Use descriptive feature names such as `surfaces/flip-switcher/`.
- Only Bar and Blob host Bits. A Bit exposes closed and open views plus input actions; adding one should take one `bits/` folder and one registry entry.
- A disabled feature creates no window, thread, timer, or hook. Keep OS calls and `unsafe` out of feature logic. Use Glaze tokens for colour, shape, surface, text, and motion.
- Give settings defaults, validation, and documentation. On invalid `mochi.toml` reload, retain the last working config and report the offending line.

## Important Files

- [ROADMAP.md](ROADMAP.md): current phase, implementation order, acceptance gates, and fallbacks.
- [Mochi Shell project description.pdf](Mochi%20Shell%20project%20description.pdf): product brief; pp. 12–15 cover architecture, Windows limits, and proposed layout and conventions.
- Planned: `mochi.toml` (live-reloaded settings), `scripts/measure.ps1` (idle memory/CPU, binary size, startup), `docs/footprint.md` (results), and `docs/decisions/` (choices, limitations, and rejected alternatives).

## Runtime/Tooling Preferences

Target Windows 11 with native Rust, Cargo, and Microsoft's `windows` crate. Keep dependencies few and document why each is needed. Use Windows.UI.Composition for shapes, blur, and animations, and Direct2D/DirectWrite for content. No web view, Electron, Tauri, or embedded browser. PowerShell is planned for measurement; no Rust version or edition is pinned yet.

## Testing & QA

- Test logic changes. No tests, test framework configuration, or coverage threshold exist yet. Phase 1 calls for rendering UI elements to images for visual tests.
- On Windows, verify 100%, 150%, and 200% scaling, mixed-DPI dual monitors, keyboard-only use, animations disabled, and zero runtime resources for disabled features.
- Phase 0 requires taskbar restoration after **20/20 forced crashes** and idle memory **under 25 MB**. Record measurements and Windows limitations before proceeding. The separate product budgets are 45 MB idle with the default preset on one screen, 80 MB with everything enabled, 0.1% average idle CPU, and a 10 MB binary; Pop and Flip target 50 ms and 30 ms to become visible, respectively.
