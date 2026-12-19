# 0020: Full Tune: a Bar layout with live looks, search, undo and reset, profiles laid over the everyday settings

## Decision

- **Profiles are tables in mochi.toml** (`[profile.<name>]`, `core/mochi-core/src/profile.rs`). A profile names
  conditions (`screens`, `time`, `apps`; all must hold) and holds changes in the same tables as the everyday
  settings (`[profile.<name>.glaze]`, `[profile.<name>.bar.main]` …; only `bar`, `bit`, `blob`, `puff`, `pop`,
  `glaze`, `keys`). `Config::with_profiles` reads the file as a plain TOML table, lays the profiles over it table by
  table (values and arrays replace whole), writes the result back as TOML with a small writer of its own and parses
  that like any mochi.toml, so every check applies to a profile too. `Config::parse` checks each profile alone; the
  shell also makes its Bits. A missing `[bar.*]` or `[keys]` is filled with the defaults first, so a profile adds
  to them rather than replacing them; `""` as a shortcut takes one away.
- **The shell watches the conditions only while a profile asks** (`app/src/roles/shell.rs`): screens after a
  display change, the time with a timer set to the next start or end of a profile's span, the app in front through
  the existing foreground service (`Need::Foreground` only while a profile lists apps; Mochi's own windows do not
  count). It rebuilds and shows the settings only when the set of profiles that apply changes. A combination that
  does not parse keeps the current settings and shows the problem.
- **Tune edits one scope at a time**: the everyday settings or one profile (`edits::Scope`). In a profile, every edit
  goes to `profile.<name>.<table>`, and turning something back on writes the value rather than removing the key,
  since removing it would bring back the everyday value, not the default.
- **Every edit is checked as the shell would check it**: `Config::parse`, then `mochi_bits::resolve` for the
  everyday settings and for each profile, so Tune no longer writes a file the shell refuses (for example taking the
  Clock off the Bar while `bit.clock.open` has a shortcut). Tune depends on `mochi-bits` for that and for the looks.
- **The Bar layout shows each Bit's own closed look** with its sample events (`Kind::sample`, as `mochi render`
  does), made inert (`Node::inert`: no buttons, items or fields inside) and wrapped in an item. The kit gained items:
  click or Enter selects, and dragging one onto another (or a zone's end) calls `App::dropped`; the window holds the
  mouse capture while dragging, and Escape cancels. Arrows and Remove beside the selected Bit do the same from the
  keyboard.
- **Comments survive** (`mochi_core::edit`): a replaced value keeps the comment after it, the line's indentation and
  the file's line endings; `set_strings` keeps a list written one item per line in that layout, item comments
  included; `remove_table` removes a profile with its tables.
- **Search** matches every typed word against each setting's name, values and section, and shows the controls
  themselves, at most four so they fit; tall sections (the layout, updates, crash reports) appear as a button that
  opens them. **Reset** appears beside a setting only when mochi.toml writes it. **Undo** keeps the text before and
  after each of the last 50 saved changes and writes the old text back only while the file is still exactly what
  Tune left; anything else ends the history.

## Turned down

- **Switching whole files per profile.** Copies drift apart; changes laid over one file keep a profile small and
  show what it changes.
- **`toml`'s `display` feature or `toml_edit`** for writing merged settings: a new crate for about sixty lines.
- **Drawing a true Bar (glass pills, the chosen colour) in Tune.** The window paints with Tune's own theme; the real
  Bar applies each change at once anyway, so the preview shows content and order, and the Bar shows the look.
- **Undo through Git or backup files.** Tune's own history covers what Tune did; a file changed elsewhere is the
  user's and is not overwritten.

## Limits

- **Not tried:** a change in the number of screens while a profile depends on it (both screens stayed connected),
  and Tune at 150 % or 200 % on the desktop (its sections were checked as PNGs rendered at 150 %).
- A profile written with dotted keys inside `[profile.<name>]` (`glaze.colour = "dark"`) cannot be edited by Tune:
  Tune adds `[profile.<name>.glaze]`, which TOML refuses next to them, so Tune shows the error and writes nothing.
- Lists written on one line are rewritten on one line; a comment inside a list that is not one item per line goes.
- A profile with apps rebuilds the Bars each time the app in front starts or stops matching; with many switches a
  minute that is visible as the Bars being laid out again.
- The preview always lays the zones out side by side, also for a vertical Bar.

## Checked on the desktop

Main screen at 100 %, debug build, the shell running on the real mochi.toml (backed up first and put back after),
Tune driven with injected mouse and keys:
- **Bar layout:** dragging the Clock onto the Blob wrote `centre = ["clock", "blob"]` and the real Bar showed the
  Clock left of the Blob at once; dragging the Power Bit onto the left zone's **+** put it at the end of `left`.
  Escape during a drag left the file alone, and the release did not select what was under the pointer. Keyboard
  only: Tab to the Tray, Enter, Tab to the right arrow, Enter twice moved it two places, focus staying on the
  arrow. A right zone of five Bits wraps onto a second line (`Node::Wrap`) instead of cutting the last one off.
- **Comments:** moving the Clock in a `right = [` list written one item per line kept `"tray",   # icons`; Dark
  kept `colour = "dark"   # follow Windows`. Two Ctrl+Z gave back the file byte for byte.
- **Undo:** Ctrl+Z, Ctrl+Y and Ctrl+Z again matched the file before, after and before. With a line added to the file
  by hand, Ctrl+Z wrote nothing and said "Tune cannot undo or redo: mochi.toml was changed outside Tune."
- **Search and reset:** Ctrl+F and `motion` showed Style's Motion; Off wrote `motion = false` and brought a Reset
  button, which removed the line again.
- **Profiles:** a profile `docked` with `screens = 2` added from the Profiles section applied at once (`mochi:
  profiles now: docked`); editing it, Bar edge Bottom wrote `[profile.docked.bar.main]` and the real Bar moved to the
  bottom while the everyday `edge = "top"` stayed. A profile `writing` with `apps = ["notepad"]` and the Blob off
  applied when Notepad came to the front and took the Blob away; bringing Tune to the front kept it (Mochi's own
  windows do not count), and Visual Studio Code in front dropped it. A profile with `time = "20:20-20:21"` turned on
  at 20:20 and off at 20:21 from the timer alone.
