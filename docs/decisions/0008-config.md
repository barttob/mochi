# 0008: mochi.toml, read with `toml` and `serde`

Amends 0001: the shell now has two dependencies besides Microsoft's.

## Decision

- `serde` (derive) and `toml` 1.x, with default features off except parsing. `toml::Spanned` gives every checked
  value its byte range, so errors name the line: `mochi.toml line 4: thickness must be from 24 to 96, not 400`.
- The schema lives in `mochi-core/src/config.rs`, with `deny_unknown_fields` everywhere, so misspelt options are
  errors, not silent defaults. Values with limits are checked after parsing. Bit options stay tables until
  `mochi-bits/resolve.rs` hands them to each Bit's own `config.rs`, which reports the option at fault; those errors
  point at the `[bit.<id>]` line.
- Live reload: a file watch (ReadDirectoryChangesW on the folder, 150 ms settle) reads the file on its own thread
  and sends the text. The interface thread parses and checks it (microseconds) and applies it only when everything
  passed. Otherwise the last working settings stay, and a warning pill on every Bar shows the error.
- Settings are in `%APPDATA%\MochiShell` (roaming); state stays in `%LOCALAPPDATA%\MochiShell`.

## Turned down

- A hand-written TOML subset: less code to ship, but users would hit valid TOML it rejects, and Phase 6 needs
  comment-preserving writes, which `toml_edit` (already under `toml`) provides.
- JSON or RON: harder to write by hand and to comment.

## Cost

mochi.exe grew from 0.37 MB to 0.94 MB in Phase 1, most of it the Bar, Bits, Direct2D and DirectWrite code rather
than the parser.
