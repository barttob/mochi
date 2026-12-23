# 0014: Tune and Fresh: settings in their own process, a per-user installer, signed updates, local crash reports

## Decision

- **Tune is a role of `mochi.exe` in its own process** (`mochi tune`, `tools/tune/`). It never talks to the shell:
  every change edits mochi.toml, and the shell's file watch applies it. A second `mochi tune` finds the window
  titled `Mochi Tune` and brings it to the front.
- **Edits go through one door** (`tools/tune/edits.rs`). Each change re-reads the file (missing is empty, unreadable
  is an error, never an empty file), makes a `mochi_core::edit::set`/`remove` edit that keeps comments, parses the
  result with `Config::parse`, and writes it (temporary file, then rename) only when it parses. Otherwise the
  config's own message shows in the window and nothing is written; a file that is already broken must be fixed
  first. Lists (`[blob] bits`, Bar zones) are written whole from the parsed settings, defaults included, and a
  turned-on item goes back to its usual place. Writing one `[keys]` entry writes the defaults too, since a `[keys]`
  table replaces them.
- **App windows reuse the shell's kit** (`tools/tune/kit.rs`): a `WindowKind::App` window (normal caption, dark
  caption to match, resizable, `WS_EX_NOREDIRECTIONBITMAP`), a solid composition panel, `mochi_ui::layout` painted
  by `Painter`, and `mochi_ui::controls` for hover, focus, typing and keys. A sidebar is laid out apart from the
  content and merged, since a `Row` centres its children. Focus follows the control (a button's action, a field's
  `on_change`) across layouts, so a row added above does not move it onto another control. Every section fits the
  window's smallest size; layout tests hold that.
- **The installer is the same `mochi.exe`** (`MochiShellSetup.exe` installs when started without arguments;
  `tools/fresh/install.rs`). Per user, no administrator rights: `%LOCALAPPDATA%\Programs\MochiShell\mochi.exe`, two
  Start menu shortcuts (`IShellLinkW`), the Apps entry under `HKCU\...\Uninstall\MochiShell`, and optionally the
  `HKCU\...\Run` value. Uninstall removes exactly those, and the settings and state only when asked; it refuses
  any folder not ending in `\Programs\MochiShell`. A running `mochi.exe` is renamed aside (`mochi.exe.old`) and
  removed at the next start.
- **Updates are signed and installed only after a click** (`tools/fresh/update.rs`). The latest GitHub release
  carries `mochi-update.txt` (`version`, `url`, `size`, `sha256`, `notes`) and `mochi-update.txt.sig`, an ECDSA
  P-256 signature checked with Windows' CNG against the public key built into Mochi (`mochi_windows::crypto`). Only
  a newer, correctly signed manifest counts. The download must match its size and SHA-256 before it runs as
  `install --update`. `[fresh] check = "daily"` only announces a new version (a Blob peek); the default is manual.
  `mochi release keygen` and `mochi release sign` (`scripts/release.ps1`) make the key and signature; the private
  key is in `%USERPROFILE%\.mochi-release` and, since [0034](0034-releases.md), in GitHub's `release` environment.
- **Crash reports stay on this PC** (`tools/fresh/crash.rs`). A panic hook and `SetUnhandledExceptionFilter` write
  `crash-<seconds>.txt` to `%LOCALAPPDATA%\MochiShell\crashes`, never replacing a file. The shell says once that
  there is a new one. Tune lists them, newest first; Send opens a prefilled GitHub issue in the browser for the user
  to read and submit, and Delete only removes report files in that folder.

## Turned down

- **MSI or MSIX.** MSI per-machine installs need administrator rights; MSIX needs a signing certificate and package
  identity before the alpha. WinGet can point at the same setup program later.
- **Installing updates by themselves.** The roadmap asks for a click, and a shell replacing itself unannounced
  is the wrong surprise.
- **Settings inside the shell process.** A crash or a hang in a rarely used window would take the taskbar with it,
  and the shell's file watch already applies changes.
- **Sending crash reports.** Nothing goes online that is not on the privacy page; a prefilled issue the user
  submits is enough for an alpha.
- **A web view for Tune.** Ruled out for the whole project (0001).

## Limits

- **Not seen end to end: a signed update.** No release is published yet. The check reached GitHub and got 404,
  shown as "Cannot get the latest release from github.com/barttob/mochi (…)". Signing, verifying, the manifest and
  the download checks are covered by tests only.
- **Not seen on this desktop: a crash writing its own report.** The only crash switch, `taskbar hold
  --panic-after-ms`, hides the real taskbar. Writing reports is tested in a temporary folder; on the desktop, Tune
  listed reports put in the folder, Delete removed one, and opening the section wrote `seen`.
- **Not tried: a DPI change.** Both screens here are at 100 %. The windows rescale on `WM_DPICHANGED` (they take
  the suggested rectangle and lay out again), and the layout tests use DIPs.
- Tune has no screen reader support yet; the buttons' labels are there for it (`Hit::label`).
- The focus ring on a filled button is hard to see, as in popovers.
- Tune does not scroll. A `[keys]` table of more than about seven entries runs past the bottom of the Shortcuts
  section at the default size.

## Measured

| Run | Size | Start |
| --- | --- | --- |
| Release `mochi.exe` with Tune and Fresh | 1.64 MB | shell ready in 417 ms |

Tune is its own process and runs only while open, so the shell's idle budget is unchanged.

## Checked on the desktop

Main screen at 100 %, debug build, no mochi.toml at the start:
- **Tune:** Ctrl+Tab through the sections. Timers and the Clock off wrote `[blob] bits` and `[bar.main] right` whole.
  The left Bar edge with the Blob on showed "The Blob can only be on a top or bottom Bar" and left the file alone;
  Solid then saved and cleared the message.
- **Shortcuts, keyboard only:** retyped `blob.open` as `ctrl+alt+b`. Enter saved `Ctrl+Alt+B` and wrote the default
  `bar.focus` too, and Escape put back a half-typed edit. Adding `tune.open` worked; `blob.dance` showed "'blob.dance'
  is not a command".
- **Single instance:** a second `mochi tune` returned in 25 ms and brought the first to the front. Alt+F4 and the
  close button both ended the process with exit code 0.
- **Smallest size:** asking for 400×300 gave 696×600, and the Style section fit.
- **Install by keyboard** with start at sign-in off: the program, both shortcuts and the Apps entry appeared, and no
  Run value. With it installed, Tune's sign-in switch added and removed the Run value.
- **Uninstall** keeping data: the program folder, shortcuts, Apps entry and Run value were gone, and
  `%APPDATA%\MochiShell` and `%LOCALAPPDATA%\MochiShell` stayed.
