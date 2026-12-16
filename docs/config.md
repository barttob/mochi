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
| `left`, `centre`, `right` | `["window"]`, `["blob"]`, `["system", "clock", "power"]` | Bit ids, and `blob` for the Blob's place |
| `rail` | `"transparent"` | `transparent`, `solid`, `glass`: what is drawn behind the whole Bar |
| `reserve` | `true` | `true` keeps maximised windows out of the Bar's space; `false` lets them go under it |
| `thickness` | `36` | 24 to 96 DIPs |
| `margin` | `0` | 0 to 48 DIPs between the Bar and the screen edge |

On a left or right Bar, a pill's content is stacked instead of laid out in a row.

## `[blob]`

The Blob is the shape in the gap a Bar keeps where one of its zones says `"blob"`. It can be on one top or bottom
Bar, on the main screen; leave `blob` out of every zone to switch it off. It rests (the line, or a Bit's Bar look),
shows up to two activities side by side while something runs (a song playing, a Custom Bit with `live`), peeks for a
moment when something happens, and opens into its Bits as tabs.

| Option | Default | Values |
| --- | --- | --- |
| `style` | `"pill"` | `pill` floats in the gap; `notch` hangs from the screen edge; `hidden` stays out of sight until the pointer touches the edge, a peek arrives or it is opened |
| `bits` | `["media", "clock"]` | Bit ids, shown as tabs in this order; their activities and peeks show too. Leave one out to switch it off |
| `rest` | `"line"` | `line`, or a Bit id whose Bar look shows at rest |
| `width` | `160` | 60 to 400 DIPs: the Blob at rest, and the gap the Bar keeps |
| `priority` | `[]` | Bit ids from `bits` whose activities win, first first; the rest go by how much each matters (an alert, then something running, then a song), then tab order |
| `mute` | `[]` | Bit ids from `bits` whose activities and peeks never show |
| `peek` | `"4s"` | how long a peek stays, `1s` to `60s` |
| `open_on_hover` | `false` | `true` opens the Blob when the pointer rests on it and closes it when the pointer leaves, unless clicked |

Click the Blob, or press the `blob.open` shortcut (Win+Alt+O), to open it; click an activity or a peek to open its
Bit's tab. Open, Ctrl+Tab and Ctrl+Shift+Tab switch tabs, Tab and the arrows move between controls, Enter or Space
clicks, and Escape or a click elsewhere closes it. Middle click on a song plays or pauses it. Peeks that arrive
while the Blob is open are dropped.

```toml
[bar.main]
centre = ["blob"]

[blob]
style = "notch"
bits = ["media", "build", "clock"]
priority = ["build"]
```

`mochi run blob.peek Download finished` shows text in the Blob for a moment, from any script.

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
"blob.open" = "Win+Alt+O"     # default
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
settings. In the Blob its tab is called Calendar.

### window

No options. Shows the window in front; left click offers minimise, maximise, keep on top and close; middle click
closes it.

### media

No options. Shows what is playing; left click opens controls and a position slider; middle click plays or
pauses. In the Blob, a playing song is an activity.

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
| `title` | the id, capitalised | its tab's name in the Blob |
| `live` | `false` | `true` shows the text as a Blob activity while it is not empty |
| `peek` | `false` | `true` peeks in the Blob when the text changes |

Templates take `{output}`, `{line1}`, `{line2}` …, and fields: from a JSON object (nested as `{a.b}`, arrays as
`{list.0}`) or from `key=value` / `key: value` lines. Left click fetches again (`bit.<id>.refresh`).

```toml
[bit.vpn]
type = "custom"
source = "pwsh -NoProfile -File vpn-status.ps1"
every = "30s"
text = "{name}"
icon = "E705"

[bit.build]                   # in [blob] bits: shows while building, peeks when it ends
type = "custom"
file = "C:\\builds\\status.txt"
every = "2s"
live = true
peek = true
```
