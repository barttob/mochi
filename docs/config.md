# mochi.toml

Mochi reads `%APPDATA%\MochiShell\mochi.toml` (or the file given with `mochi --config PATH`). Saved changes apply
at once. Options you leave out keep their default. If the file has a mistake, Mochi keeps the last settings that
worked, shows a warning pill on the Bar, and names the line in its tooltip; clicking the pill opens the file.
`mochi run config.open` creates the file with every option commented out.

## `[bar.<name>]`

One table per Bar. Without any, there is one Bar called `main` with the defaults below.

| Option | Default | Values |
| --- | --- | --- |
| `edge` | `"top"` | `top`, `bottom`, `left`, `right` |
| `screens` | `"all"` | `all`, `main` |
| `left`, `centre`, `right` | `["window"]`, `["media"]`, `["system", "clock", "power"]` | Bit ids |
| `rail` | `"transparent"` | `transparent`, `solid`, `glass`: what is drawn behind the whole Bar |
| `reserve` | `true` | `true` keeps maximised windows out of the Bar's space; `false` lets them go under it |
| `thickness` | `36` | 24 to 96 DIPs |
| `margin` | `0` | 0 to 48 DIPs between the Bar and the screen edge |

On a left or right Bar, a pill's content is stacked instead of laid out in a row.

## `[glaze]`

| Option | Default | Values |
| --- | --- | --- |
| `colour` | `"system"` | `system` (Windows dark or light mode), `dark`, `light`, `accent`, `wallpaper`, `"#rrggbb"` |
| `surface` | `"glass"` | `glass`, `solid`, `transparent`: what pills and popovers are made of |
| `radius` | `10` | 0 to 48 DIPs |
| `gap` | `6` | 0 to 32 DIPs between pills |
| `font` | `"Segoe UI Variable Text"` | any installed font family |
| `font_size` | `13` | 9 to 24 DIPs |
| `motion` | `true` | `false` switches animations off, as does Windows' own setting |

## `[keys]`

Command name to shortcut. Shortcuts are modifiers and a key joined with `+`: `Win`, `Ctrl`, `Alt`, `Shift`, then a
letter, digit, `F1`–`F24` or a key name (`Space`, `Enter`, `Tab`, `Escape`, `Left`, `PageUp`, `Comma` …).

```toml
[keys]
"bar.focus" = "Win+Alt+Z"     # default
"power.lock" = "Ctrl+Alt+L"
"bit.clock.open" = "Win+Alt+C"
```

`mochi commands` lists every command. With the Bar focused, arrows (or Tab) move between pills, Enter or Space
clicks, the menu key or Shift+F10 right-clicks, and Escape gives focus back to the window that had it.

## `[bit.<id>]`

Options for one Bit. A Bit's id is its kind's name (`clock`), or any name with `type` set (`[bit.vpn]`,
`type = "custom"`). Every Bit takes these, which win over the Bit's own behaviour:

| Option | What it does |
| --- | --- |
| `on_click`, `on_right_click`, `on_middle_click` | an action |
| `on_wheel_up`, `on_wheel_down` | an action per wheel notch |

An action is a command (`power.lock`, `bit.clock.open`, `media.seek 0.5`), a link or settings page
(`https://…`, `ms-settings:display`), or else a command line, run without a window.

### clock

| Option | Default |
| --- | --- |
| `format` | the locale's short time, then `  ddd d MMM` |

`format` uses Windows date and time pictures: `d dd ddd dddd M MM MMM MMMM yy yyyy h hh H HH m mm s ss t tt`, with
text in single quotes kept as written. With `s` or `ss` the clock ticks every second. Left click opens a calendar
(`bit.<id>.previous_month`, `bit.<id>.next_month`, `bit.<id>.today`); right click opens Windows' date and time
settings.

### window

No options. Shows the window in front; left click offers minimise, maximise, keep on top and close; middle click
closes it.

### media

No options. Shows what is playing; left click opens controls and a position slider; middle click plays or
pauses.

### system

| Option | Default | Values |
| --- | --- | --- |
| `every` | `"2s"` | at least `500ms` |
| `show` | `["cpu", "memory"]` | any of `cpu`, `memory`, `network` |

The system service samples only while a Bar showing this Bit is visible.

### power

No options. Shows the battery when there is one; left click offers lock, sleep, hibernate, restart, shut down and
sign out; right click opens Windows' power settings.

### custom

| Option | Default | What it does |
| --- | --- | --- |
| `source` / `file` / `url` | (one is required) | a command line, a UTF-8 file, or an http(s) address |
| `every` | fetch once | how often to fetch again; at least `1s` |
| `text` | `"{output}"` | what the pill shows |
| `icon` | none | an icon: a Segoe Fluent Icons code point (`"E705"`) or a character |
| `tooltip` | the first 10 lines | a template, like `text` |
| `details` | `false` | `true` makes left click list the output's lines |

Templates take `{output}`, `{line1}`, `{line2}` …, and fields: from a JSON object (nested as `{a.b}`, arrays as
`{list.0}`) or from `key=value` / `key: value` lines. Left click fetches again (`bit.<id>.refresh`).

```toml
[bit.vpn]
type = "custom"
source = "pwsh -NoProfile -File vpn-status.ps1"
every = "30s"
text = "{name}"
icon = "E705"
```
