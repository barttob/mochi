# 0021: Flavours: looks laid under the user's settings, kept in mochi.toml, reviewed before import

## Decision

- **A flavour is a set of changes laid under the user's own settings**: defaults, then the flavour, then mochi.toml,
  then active profiles (`Config::with_profiles`, `core/mochi-core/src/flavour.rs`). mochi.toml picks one with the
  root key `flavour`; what the user writes still wins, so choosing a flavour never destroys a setting. A flavour's
  `[bar]` holds Bar options laid under every Bar, and its `[keys]` add to the shortcuts.
- **Five built-in looks** are compiled in: `mochi` (no changes), `matcha`, `sakura`, `kuro`, `yuzu`. They use only
  existing options and fonts that ship with Windows 11.
- **Imported flavours live in mochi.toml** as `[flavours.<name>]` tables, so parsing stays pure (no second file to
  read), the shell's file watch applies them, and Tune's Undo takes an import back with everything else.
- **Sharing is one TOML file** (`name`, `description`, the tables). Export writes the current look (the chosen
  flavour with the user's own look tables over it, the main Bar's options as `[bar]`, no profiles) to
  `%APPDATA%\MochiShell\flavours\`, never over an existing file.
- **Nothing from a file is used before the user sees it.** Opening a file only reads it; Tune lists every command it
  would run and every address it would open, fetch or send to (`flavour::runs`: shortcuts, Bit clicks, custom
  sources and URLs, calendar links, lyrics, the Panel's custom tiles, Pop scripts and web shortcuts), page by page,
  and writes only after Import and use.
- **Colour templates** come from the palette in use (`mochi_glaze::templates`): a Windows Terminal JSON fragment in
  Terminal's documented fragments folder for other apps, so the scheme appears in its list without touching its
  settings file, and VS Code `workbench.colorCustomizations` in a file to copy, since VS Code has no folder it reads
  colour settings from without an extension. The 16 terminal colours keep their hues, lean a little toward the
  accent and keep a 4.5:1 contrast with the background.
- **Uninstalling** without keeping data also removes the Terminal fragment folder.

## Turned down

- **Flavours as files Mochi reads beside mochi.toml.** `Config::parse` would need file access, and an imported
  flavour could change under the user with no undo.
- **Writing a flavour's values into the user's own tables.** Switching flavours would then leave the last one's
  values behind and mix them with the user's own.
- **Writing VS Code's settings.json or an extension.** That file is the user's (never overwrite a user's file), and
  an extension needs packaging; a file to copy is honest and enough.

## Limits

- A Bar made thinner than 36 DIPs (`thickness`, from 24) still lets the Tasks Bit's icons stick out: Bits do not
  shrink to the Bar yet.
- A flavour's `[pop.web]` replaces Pop's web shortcuts whole, as it does in mochi.toml.
- The Terminal scheme shows the colours in use when written; changing the look later needs Windows Terminal clicked
  again, and Terminal reads fragments when it starts.
- Tune has no file picker: a flavour file is opened by typing or pasting its path.

## Checked on the desktop

Main screen at 100 %, debug build, the shell running on the real mochi.toml (backed up and put back byte for byte):
- Sakura and Kuro: the root `flavour` line was written after the file's opening comments, Tune said the user's own
  `colour` and `surface` (then `style (blob)`) hid the flavour's, and **Use Sakura's** removed them: the real Bar
  turned to pale pink glass pills off the edge, then Kuro's dark solid pills.
- Kuro first made the Bar 30 DIPs thick; the Tasks Bit's icons (28 DIPs with their running marks) stuck out of its
  22-DIP pills. Kuro now keeps the full thickness and takes a solid rail instead, and a render test lays every
  Bit's closed look out with each built-in flavour's fonts and checks it fits that flavour's Bar.
- Export wrote `%APPDATA%\MochiShell\flavours\desk-test.toml` with the look in use. A copy renamed `shared`, with a
  custom VPN Bit, a click and a shortcut added, opened from a path with a space: Tune listed "Win+Alt+V runs
  bit.vpn.refresh", the click, and "The vpn Bit runs "pwsh -File vpn-status.ps1" every 30s", and wrote nothing until
  Import and use; then the file had `[flavours.shared.*]`, the Bar took its look, and its VPN Bit showed (with an
  error, as the script does not exist).
- Windows Terminal: the fragment parsed as JSON, and `wt new-tab --colorScheme "Mochi Shell"` opened with its
  background and blue cursor. VS Code's file parsed as JSON.
- Remove took the imported flavour out and went back to Mochi's own look; six Ctrl+Z gave back the original file.
