# mochi.toml

Mochi reads `%APPDATA%\MochiShell\mochi.toml` (or the file given with `mochi --config PATH`). Saved changes apply
at once. Options you leave out keep their default. If the file has a mistake, Mochi keeps the last settings that
worked, shows a warning pill on the Bar, and names the line in its tooltip; clicking the pill opens the file.
Installing Mochi creates the file, unless you have one, with every option described and commented out; so do
`mochi run config.open` and Tune. Options marked **Online** are the only ones that make Mochi go online;
[privacy.md](privacy.md) lists them all.

## `[bar.<name>]`

One table per Bar. Without any, there is one Bar called `main` with the defaults below.

| Option | Default | Values |
| --- | --- | --- |
| `edge` | `"top"` | `top`, `bottom`, `left`, `right` |
| `screens` | `"all"` | `all` shows the Bar on every monitor; `main` shows it only on the Windows primary monitor. In Tune, **Bar → Screens**. |
| `left`, `centre`, `right` | `["launcher", "tasks"]`, `["blob"]`, `["tray", "system", "status", "clock"]` | Bit ids, and `blob` for the Blob's place |
| `rail` | `"transparent"` | `transparent`, `solid`, `glass`: what is drawn behind the whole Bar |
| `pills` | `"separate"` | `separate` gives each Bit a pill of its own; `joined` puts the Bits of a zone in one pill with fine dividers |
| `reserve` | `true` | `true` keeps maximised windows out of the Bar's space; `false` lets them go under it |
| `thickness` | `36` | Height on top and bottom Bars, width on side Bars, in DIPs (24 to 96) |
| `max_width` | `0` | Top and bottom Bars: how much of the width the Bits take, in the middle. `0` for all of it, or 320 to 32768 DIPs. A `solid` or `glass` rail always goes from end to end. |
| `margin` | `0` | 0 to 48 DIPs between the Bar and the screen edge |
| `radius` | Automatic | 0 to 48 DIPs for the rail and Bit groups. `0` makes corners square. Omit to use `glaze.radius` and keep a rail with no margin square. |

For example, set `max_width = 1440` and `thickness = 44` under `[bar.main]` for a taller Bar with its Bits in the
middle of a wide screen. On narrower screens they use the space between the margins. Oversized icons and labels shrink
to fit the Bar's thickness. If the zones would overlap, Bits and gaps shrink together, keeping the Blob's width.
With `reserve = true`, Windows still reserves a strip across the whole screen.

With `pills = "joined"`, or with `gap = 0` under `[glaze]`, Bits in the same zone share a background with fine
dividers. Each still has its own click target and keyboard stop.
On a left or right Bar, a pill's content is stacked instead of laid out in a row. A value too wide for the Bar, such as
the time, gets a little smaller or breaks between its words; a title, such as a song's, is turned and reads downwards.

## `[blob]`

Put `"blob"` in any zone of one Bar to enable the Blob on the main screen. On a top or bottom Bar it sits in that
zone. With a left or right Bar it stays horizontal, centred at the top or bottom of the screen without leaving a gap
in the Bar. If the taskbar occupies that edge, the Blob sits just inside it. Choose **Style → Blob edge** in
Tune or set `edge` under `[blob]`. Leave `"blob"` out of every zone
to switch it off. It rests (the date and time, another Bit's Bar look, or the line),
shows up to two activities side by side while something runs (a song playing, a Custom Bit with `live`), peeks for a
moment when something happens, and opens into its Bits as tabs.

| Option | Default | Values |
| --- | --- | --- |
| `style` | `"pill"` | `pill` floats in the gap; `notch` hangs from the screen edge; `hidden` stays out of sight until the pointer touches the edge, a peek arrives or it is opened |
| `surface` | `"black"` | `black` is plain black without a border, whatever `[glaze]` says; `glaze` takes its colour, glass and border. `[glaze.blob]` changes either: `border_width = 1` brings a border back, `tint_opacity = 60` makes smoked glass |
| `edge` | `"top"` | `top` or `bottom` when the Bar is on the left or right. A horizontal Bar always sets the Blob's edge. |
| `bits` | `["home", "media", "calendar", "timers", "clipboard", "pocket"]` | Bit ids, shown as tabs in this order; their activities and peeks show too. Leave one out to switch it off |
| `rest` | `"home"` | A Bit id shows that Bit's Bar look; `home` shows the date and time. `line` marks the tab that will reopen with its icon and an elongated dot when space allows. |
| `keep_rest` | `false` | `true` keeps the look of the Bit at rest (`home`: the date and time) at the right of what runs, such as a song. It is left out when the activities leave too little room, when that Bit is one of them, and with `rest = "line"` |
| `width` | `160` | 60 to 400 DIPs: the Blob at rest, and the gap the Bar keeps |
| `priority` | `[]` | Bit ids from `bits` whose activities win, first first; the rest go by how much each matters (an alert, then something running, then a song), then tab order |
| `mute` | `[]` | Bit ids from `bits` whose activities and peeks never show |
| `peek` | `"4s"` | how long a peek stays, `1s` to `60s` |
| `open_on_hover` | `false` | `true` opens the Blob when the pointer rests on it and closes it shortly after the pointer leaves, unless clicked |

Click the Blob, also right above or below it on the Bar, or press the `blob.open` shortcut (Win+Alt+O), to open it on
the tab of the Bit shown at rest (with
`rest = "line"`, on the last tab); click an activity or a peek to open its
Bit's tab. The tabs are the icons at the top left; the open one shows its name. Open, Ctrl+Tab and Ctrl+Shift+Tab switch tabs, Tab and the arrows move between controls, Enter or Space
clicks, and the close button, Escape or a click elsewhere closes it. Middle click on a song plays or pauses it. Peeks that arrive
while the Blob is open are dropped. Use the wheel to scroll a long tab, or Tab to bring the next control into view.

Text fields (the calendar's reminders, the clipboard's search, the timer's length) take typing as soon as the Blob or
a popover has keyboard focus: typing goes to the focused field, or else the first one. Enter
submits, and Escape empties a field before it closes anything. `mochi run blob.open` cannot take keyboard focus from
another program; the shortcut and a click can.

In lists, the buttons that act on one row (remove, pin, dismiss, move) show while the pointer or the keyboard is on it.
On a PC with a touch screen they always show.

Everywhere Mochi takes text, the usual keys edit it: Left and Right (with Ctrl by words), Home and End move the caret,
with Shift they select; Ctrl+A selects all; Ctrl+C, Ctrl+X and Ctrl+V copy, cut and paste; Ctrl+Z and Ctrl+Y undo and
redo; Backspace and Delete erase, with Ctrl a word. In an empty field the arrows move between controls. Where typing
filters a list, some of these keys belong to the list, as said there. With the mouse, a click puts the caret, dragging
or Shift+click selects, a double click selects a word (dragging on adds whole words) and a triple click everything.

```toml
[bar.main]
centre = ["blob"]

[blob]
style = "notch"
bits = ["media", "build", "clock"]
priority = ["build"]
```

`mochi run blob.peek Download finished` shows text in the Blob for a moment, from any script.

## `[puff]`

Puff pops up for a moment when the volume, the microphone's mute, the built-in screen's brightness, Caps Lock, the
battery or a device changes: as a peek in the Blob, or as a bubble beside the Bar or at an edge of the main screen.
It never pops up for how things are when Mochi starts.

| Option | Default | Values |
| --- | --- | --- |
| `show` | all six | any of `volume`, `microphone`, `brightness`, `caps_lock`, `battery`, `devices`; `[]` switches Puff off |
| `position` | `"blob"` | `blob` (a peek in the Blob; the bubble at `bar` while the Blob is open or not on screen), `bar` (at the end of the main Bar), `top-left`, `top`, `top-right`, `bottom-left`, `bottom`, `bottom-right` |
| `stay` | `"2s"` | how long a pop-up stays, `500ms` to `10s` |
| `hide_windows` | `true` | with `volume` shown, the volume keys change the volume through Mochi, so Windows' own volume pop-up stays hidden |

What each shows:

- **volume**: the default output's level and name, muted crossed out; also when another output becomes the default.
- **microphone**: `Microphone off` / `Microphone on` when the default input is muted or unmuted.
- **brightness**: the built-in screen's brightness; external screens report none.
- **caps_lock**: `Caps Lock on` / `Caps Lock off`.
- **battery**: charger plugged in or out, battery saver on or off, and the level falling to 20, 10 and 5 %.
- **devices**: drives (USB sticks, memory cards) and audio outputs connected or removed. Bluetooth headphones that
  report their battery to Windows show it as they connect, or a moment later when it takes them that long.

With `hide_windows`, Mochi watches the keyboard with the same low-level hook as its other shortcuts and keeps only
the three volume keys (and lets every other key, Caps Lock included, through). While an app running as
administrator is in front, Windows keeps those keys from Mochi, so Windows' own pop-up shows there. Brightness keys
and microphone keys that the PC's firmware handles still show Windows' own pop-ups.

```toml
[puff]
show = ["volume", "caps_lock", "battery"]
position = "bottom-right"
```

## `[pop]`

Pop is the launcher: press `pop.open` (Alt+Space), type, and press Enter. It finds Start menu apps (desktop and
Store, updated as apps are installed or removed), files and folders, browser bookmarks, history and profiles,
Windows settings pages, Mochi commands, open windows, snippets and scripts, and works out calculations, unit
conversions, dates, times in other places and colours as you type. What you pick ranks higher next time, and the
things picked most show before you type anything. Pop opens on the monitor under the pointer.

| Option | Default | Values |
| --- | --- | --- |
| `enabled` | `true` | `false` switches Pop off: no window, no index, and `pop.open` does nothing |
| `files` | `"auto"` | `auto` (Everything when it runs, else Windows' search index), `everything`, `windows`, `off` |
| `browsers` | `true` | bookmarks, history and profiles of Chrome, Edge, Brave, Vivaldi, Chromium, Opera and Firefox |
| `learn` | `true` | remember what you pick (in `%LOCALAPPDATA%\MochiShell\pop.txt`) and rank it higher next time |
| `currency` | `false` | `true` converts money, with exchange rates from the European Central Bank |
| `search` | `"g"` | the web shortcut offered as the last result, `Search the web for …`; `""` for none |
| `width` | `640` | 480 to 960 DIPs |
| `rows` | `8` | 4 to 12 results shown at once; more scroll |
| `[pop.web]` | `ddg`, `g`, `gh`, `w`, `yt` | keyword = address with `{query}`: `gh mochi` opens GitHub's search for `mochi`. Writing the table replaces the defaults |
| `[pop.snippets]` | none | name = text: Enter pastes the text into the window that was in front; Ctrl+K copies it |
| `[pop.scripts]` | none | keyword = command line: `deploy staging` runs it with `{args}` = `staging` (appended when there is no `{args}`), without a window |

A prefix as the first character limits a query to one kind of result:

| Prefix | Finds |
| --- | --- |
| `=` | only the calculator: `= 2^10`, `= sqrt(2)`, `= 255 in hex` |
| `>` | Mochi commands, every one, with arguments: `> media.seek 0.5` |
| `/` | files and folders |
| `@` | open windows |
| `!` | running processes; Enter ends the one picked |
| `:` | Windows settings pages |
| `*` | bookmarks, history and browser profiles |
| `;` | snippets and scripts |
| `?` | what the prefixes do |

Type `timer 10 min` (or `10m timer`, `timer 1h 30m`) and press Enter to start a timer, and `focus` or `focus 45` for a
focus session of the usual length or your own. This needs the timers Bit on a Bar or in the Blob.

Without a prefix, Pop also answers `5 km in mi`, `100 f to c`, `20% of 80`, `today + 45 days`, `days until
2027-01-01`, `week`, `time in tokyo`, `3pm london in new york`, `#89b4fa` and `rgb(30, 30, 46)`.

With `currency = true` it converts money too: `100 eur in pln`, `$20 to zł`, `usd in gbp`, or an amount alone, such as
`50 usd`, into the money of your Windows region. Write sums as you like: `1,250.50`, `1 250,50`. The rates are the
European Central Bank's reference rates for the euro and 29 other currencies: one a working day, set at about 16:00 in
Frankfurt, so not what a bank or a card charges.

Up and Down (or Tab) move. Home and End jump to the first and last results (with Shift they select text). Enter runs the first action
(open, switch to a window, copy an answer), Ctrl+Enter the second, and Alt+1 … Alt+9 the first action of that
row. Ctrl+K lists everything a
result can do: run as administrator, open file location, copy the path or link, open a page in the browser profile
it came from, close a window, forget a suggestion. Escape empties the text, then closes Pop and gives the window that
was in front back its focus.

```toml
[keys]
"pop.open" = "Win+Space"

[pop]
files = "everything"

[pop.web]
gh = "https://github.com/search?q={query}"
mdn = "https://developer.mozilla.org/search?q={query}"

[pop.snippets]
sig = "Best regards,\nAna"

[pop.scripts]
deploy = "pwsh -NoProfile -File C:\\tools\\deploy.ps1 {args}"
```

`mochi run pop.open ">"` opens Pop with the commands. Files come from Everything through its own messages (no
program of Mochi's is added to it) or from Windows' search index, which covers the folders indexing is set up for
(Settings, Privacy & security, Searching Windows). Browser history is read from the browsers' own files on this PC;
the newest visits a browser has not yet written there show up later.

**Online:** nothing on its own. With `currency = true`, typing an amount of money fetches the day's rates from
[ecb.europa.eu](https://www.ecb.europa.eu), at most once an hour; it gets all of them, never what you typed. Web
shortcuts and the web search open your browser at the address, with what you typed, only when you pick them.

## `[flip]`

Flip is the window switcher on Alt+Tab. It lists the windows in the order you last used them, on every screen and
(by default) every virtual desktop. Hold Alt and press Tab to move on, Shift+Tab to move back, and let go of Alt to
switch. A quick Alt+Tab, let go before `delay`, switches to the window you used before without drawing anything.
Ctrl+Alt+Tab (or `flip.open`) opens Flip and keeps it open after Alt is released. Flip appears on the monitor under
the pointer; `screens` controls which windows it lists, not where it appears.

| Option | Default | Values |
| --- | --- | --- |
| `enabled` | `true` | `false` leaves Alt+Tab to Windows: no keyboard hook for it, no window, and `flip.open` does nothing |
| `layout` | `"grid"` | `grid` (live previews in rows), `strip` (live previews in one row), `list` (one line per window, with its app), `icons` (icons only, the chosen window's title underneath) |
| `delay` | `"100ms"` | `0ms` to `1s`: how long Alt+Tab is held before Flip shows |
| `desktops` | `"all"` | `all`: windows of every virtual desktop (switching to one moves to its desktop); `current`: only the desktop shown |
| `screens` | `"all"` | `all`: windows on every screen; `current`: only those on the screen of the window in front |

While Flip shows:

| Keys | Do |
| --- | --- |
| Tab, Shift+Tab, Left, Right | the next or previous window, going round at the ends |
| Up, Down, Home, End | a row up or down, the first or the last window |
| Letters and digits | filter by title and app name (also with Alt held); Backspace deletes, Escape clears the filter |
| Ctrl+A, Ctrl+C, Ctrl+X, Ctrl+V, Ctrl+Z, Ctrl+Y | edit the filter; Shift or Ctrl with the arrows selects or moves in it |
| Alt released, Enter, a click | switch to the chosen window |
| Escape | close without switching, giving the keyboard back to the window that had it |
| Delete, middle click | close the chosen window (Delete erases the text selected in the filter first) |
| Ctrl+M | minimise the chosen window |
| Ctrl+P | keep the chosen window above others, or stop |

The chosen window and the one under the pointer also show pin, minimise and close buttons. Minimised windows show
their icon in place of a live preview; windows of another desktop say so. `flip.close` closes Flip.

With Mochi Tiles, the windows on its hidden workspaces are listed too, with the workspace's name, here as well as in
Spread, on the taskbar and in Pop. Switching to one shows its workspace.

Windows keeps Alt+Tab for itself in some places, and then its own switcher shows: while a program running as
administrator is in front (its keys never reach Mochi), while a game runs in Direct3D's exclusive fullscreen,
and whenever Flip cannot show within a quarter of a second (Mochi's window could not be made, or Mochi is busy).
Flip hands the Alt+Tab under way to Windows' switcher then, so the key press is never lost.

```toml
[flip]
layout = "list"
delay = "0ms"
desktops = "current"
```

**Online:** nothing.

## `[box]`

Box is the start menu. Press Win alone to open it on the monitor under the pointer, and Win or Escape to close it.
Shortcuts with Win, such as Win+E, stay Windows'. It opens at what you pinned, or at All apps while nothing is
pinned; beside them are the files you opened last, your account and the power buttons. Start typing and Pop opens
with what you typed (with `[pop] enabled = false`, a letter goes to the apps starting with it).

| Option | Default | Values |
| --- | --- | --- |
| `enabled` | `true` | `false` leaves Win to Windows' Start: no keyboard hook for it, no window, and `box.open` does nothing |
| `win_key` | `true` | `false` leaves Win to Windows' Start; the `box.open` command and the launcher Bit still open Box |
| `recent` | `true` | show the files opened last, from Windows' own list; files on network shares are left out. With `false` the pins and apps take the whole width, with the account and power below them |
| `position` | `"centre"` | `centre`, `top-left`, `top`, `top-right`, `bottom-left`, `bottom`, `bottom-right` |
| `width` | `720` | 480 to 1200 DIPs; less where the screen is smaller |
| `height` | `560` | 360 to 1000 DIPs; less where the screen is smaller |

Right-click an app in All apps, or a recent file, to pin it. Drag pinned tiles to put them in order, onto each other
to make a folder, into a folder, or into another group; the right-click menu and the keys below do the same.

| Keys | Do |
| --- | --- |
| Arrows, Tab, Page Up, Page Down, Home, End | move around |
| Enter, Space | open |
| Ctrl+Tab | switch between Pinned and All apps |
| Menu, Shift+F10 | list what the item can do |
| Ctrl+Left, Ctrl+Right | move the pinned tile |
| F2, Delete | rename the group or folder; unpin the tile |
| Escape | leave the menu, the folder, then Box |

`box.pin` and `box.unpin` take an app's id in `shell:AppsFolder` or a full path. Pins are kept in
`%LOCALAPPDATA%\MochiShell\box.txt`. An app you uninstall disappears from Box and is back in its place when you
install it again.

Windows' own Start stays on Ctrl+Esc. It also opens on Win while a program running as administrator is in front (its
keys never reach Mochi), while a game runs in Direct3D's exclusive fullscreen, and when Box cannot show.

```toml
[box]
position = "bottom-left"
recent = false
```

**Online:** nothing.

## `[spread]`

Spread shows every window at once as live previews, over the monitor under the pointer, with your virtual desktops
along one edge. Press Win+Tab to open and close it. Type to filter by title or app; if nothing matches, Enter looks
for it with Pop.

| Option | Default | Values |
| --- | --- | --- |
| `enabled` | `true` | `false` leaves Win+Tab to Windows' Task View: no keyboard hook for it, no window, and `spread.open` does nothing |
| `win_tab` | `true` | `false` leaves Win+Tab to Task View; the `spread.open` command and the desktops Bit still open Spread |
| `edge` | `"top"` | `top`, `bottom`, `left`, `right`: where the virtual desktops are |
| `desktops` | `"all"` | `all`, or `current` for only the windows of the desktop shown |
| `move_windows` | `false` | **Experimental.** `true` lets you drag a window onto a desktop to move it there. Windows offers no supported way to do this, so a Windows update can stop it working; the window then stays where it is |

| Keys and mouse | Do |
| --- | --- |
| Arrows, Tab, Home, End, wheel | choose a window |
| Enter, click | switch to it |
| Delete, middle click | close it |
| Ctrl+M, Ctrl+P | minimise it; keep it on top |
| Letters, Ctrl+A, Ctrl+V … | filter the windows and edit the filter, as in Flip |
| Ctrl+1 to Ctrl+9, click a desktop | show that desktop |
| click **+** | add a desktop and show it |
| Escape | clear the filter, then close Spread |
| click beside the windows | close Spread |

`desktops.switch 2`, `desktops.next`, `desktops.previous`, `desktops.new` and `desktops.close` do the same without
Spread. They press Windows' own shortcuts (Win+Ctrl with arrows, D or F4) for you.

Win+Tab opens Task View instead while a program running as administrator is in front (its keys never reach Mochi) and
while a game runs in Direct3D's exclusive fullscreen.

```toml
[spread]
edge = "left"
desktops = "current"
```

**Online:** nothing.

## `[snap]`

Snap puts windows into zones, and saves sets of windows. Drag a window with Shift held to see the zones of the screen
under the pointer, and let go over one. Or use the keyboard: the window in front goes to the next zone in that
direction, then on to the next screen. Mochi moves a window only when you ask.

| Option | Default | Values |
| --- | --- | --- |
| `enabled` | `true` | `false`: no service, no zones, and the `snap.*` commands and shortcuts do nothing |
| `drag` | `true` | `false`: no zones while dragging; the commands still work |
| `layout` | `"halves"` | `halves`, `thirds`, `quarters`, `focus` (a wide middle), `main` (one large, two small), or one of your own |
| `gap` | `8` | 0 to 64 DIPs between and around zones |

On an upright screen, one higher than it is wide, `halves`, `thirds`, `focus` and `main` divide the height instead of
the width: `halves` are `top` and `bottom` there, not `left` and `right`. Zone numbers work on both.

`[snap.screens]` gives a screen its own layout, by number; 1 is the main screen. `[snap.layouts.<name>]` is a layout of
your own: a name for each zone and its place, `x y width height` in percent of the screen without the Bar. Your own
layouts are the same on every screen.

```toml
[snap]
layout = "coding"

[snap.screens]
2 = "thirds"

[snap.layouts.coding]
editor = "0 0 65 100"
terminal = "65 0 35 100"
```

| Command | Does | Default shortcut |
| --- | --- | --- |
| `snap.left`, `snap.right`, `snap.up`, `snap.down` | the zone in that direction | Win+Ctrl+Alt+arrows |
| `snap.next` | the next zone of its screen | |
| `snap.zone 2`, `snap.zone editor` | that zone of its screen; numbers go in rows from the top left | |
| `snap.restore` | back where it was before Snap moved it | |
| `snap.save Work` | saves the open windows and their places as Work | |
| `snap.open Work` | puts them back, and starts the apps that are missing | |
| `snap.forget Work` | forgets the set | |

The snap Bit does the last three with the mouse. A set holds the windows on the desktop shown: apps, titles and places,
kept in `%LOCALAPPDATA%\MochiShell\snap.txt`. Files and tabs that were open are up to each app. Windows of programs
running as administrator cannot be moved by Mochi.

**Online:** nothing.

## `[fresh]`

| Option | Default | Values |
| --- | --- | --- |
| `check` | `"manual"` | `manual` looks for a newer Mochi only when you click Check for updates in Tune (or run `fresh.check`); `daily` also looks once a day while the shell runs |

Updates come from the latest release on github.com/barttob/mochi. Mochi downloads `mochi-update.txt` and its
signature, and checks the signature against the key built into Mochi. A newer version is only announced (a peek in
the Blob); it is installed from Tune, General, after you click Install. The setup program is checked against the
size and SHA-256 the signed manifest gives before it runs.

**Online:** only when you click Check for updates or Install, or once a day with `check = "daily"`; see
[privacy.md](privacy.md).

## Tune, setup and uninstall

`mochi tune`, the Start menu's Mochi Tune, the power menu's Mochi settings and the `tune.open` command open Tune, a
settings window in its own process. Every option on this page can be changed there:

- **General:** start at sign-in, updates and release notes, Edit mochi.toml, and crash reports.
- **Look:** `[glaze]`: colours, material, corners, gap, text and animations.
- **Effects:** blur, tint and borders. Choose what to change first: everything, a Bar, a Bit on a Bar, the Blob, Pop or
  Puff. **Reset** makes a part follow everything else again. Choose **Look → Material → Glass**, or a glass background
  for the Bar, to see blur and tint.
- **Flavours:** each look is drawn as a small desktop; choose one of the five or an imported one (and, when your own settings hide some of its
  values, **Use <flavour>'s** takes yours away); **Export** writes the current look to
  `%APPDATA%\MochiShell\flavours\<name>.toml` (never over an existing file); **Open** reads a flavour file and shows
  everything it would change, run and reach before **Import and use**; **Windows Terminal** adds a colour scheme
  called Mochi Shell to Terminal (`%LOCALAPPDATA%\Microsoft\Windows Terminal\Fragments\MochiShell\mochi.json`), and
  **VS Code** writes `%APPDATA%\MochiShell\templates\vscode-colours.json` to copy into VS Code's settings.json.
- **Bar:** add and remove Bars, arrange each one's zones with sample data, and its edge, screens, size and look. Drag a
  Bit onto another to put it in front of it, or onto the arrow at the end of a zone; or click it and use the arrows or
  Remove.
- **Blob:** on or off, its tabs in order (drag them, or click one to move it, remove it, let it go first or keep it
  quiet), its shape, what it shows at rest, and how it opens.
- **Mods:** what each Mod in the Mods folder asks to do, before you switch it on; how it is doing, its memory and its log.
- **Bits:** every Bit with its options, whether it is on the Bar chosen under Bar and in the Blob, and what clicks on it
  do. **A Bit of your own** makes one from a command, a file or a web address, or a second one of Mochi's.
- **Pop**, **Box**, **Windows** (Flip, Spread and Snap, with your own zones) and **Puff**.
- **Shortcuts:** `[keys]`.
- **Profiles:** `[profile.<name>]`: add one, change its conditions, or remove it.

With a profile, the sections it can change have **Settings for** at the top: choose the profile there to see the settings
with it laid over, and to write to its tables. Press Enter or the tick to save what you type in a field; Esc cancels it.

**Search** (Ctrl+F) shows the settings of every section whose name, description or name in mochi.toml match every word
typed. **Reset** (the round arrow) beside a setting gives it its default back (in a profile, the everyday value); it shows
only when the setting is written in mochi.toml. **Undo** and **Redo** (Ctrl+Z, Ctrl+Y) take back and make again Tune's
last 50 changes, as long as mochi.toml has not been changed elsewhere since. In a field you are typing in, they take back
the typing first.

**Back up** (General) saves one file in Documents, for another PC or a fresh Windows: mochi.toml with its snippets,
shortcuts, profiles and flavours, what is pinned to Box and the Bar, the rules for tray icons and notifications, saved
sets of windows, what Pop has learned, reminders and to-dos. It is plain text. **Restore a backup** shows what the file
replaces and every command and address in its settings, and asks first. Mochi then stops for a moment, saves what was
there in `%APPDATA%\MochiShell\backups\` (a backup itself, so you can go back) and starts again. Lists the file does
not hold stay as they are. Notes, Pocket, the clipboard, the notification history and the Mods you allowed are not in a
backup: copy notes yourself, and switch Mods on again.

Tune changes only the lines it needs in mochi.toml and keeps your comments (also those after a value and beside
the items of a list written over several lines), the indentation and the line endings. It writes nothing the shell
would reject; the shell applies each change at once.

`MochiShellSetup.exe` installs for the current user, without administrator rights:

- the program goes to `%LOCALAPPDATA%\Programs\MochiShell`;
- Start menu shortcuts for Mochi Shell and Mochi Tune;
- an entry in Settings, Apps;
- optionally, start at sign-in (`HKCU\...\Run`).

Uninstalling from Settings, Apps (or `mochi uninstall`) removes all of that, and also your settings and state
unless you keep them.

When Mochi crashes, it saves a report in `%LOCALAPPDATA%\MochiShell\crashes` and says so once at the next start.
Tune lists them under General. Review the local file first: Send opens GitHub with the report in the
address, so GitHub receives the text immediately. The issue only becomes public if you submit it.

## `[glaze]`

`colour` sets the surface. If an accent, caption or warning would blend into it, Mochi lightens or darkens
that colour for contrast. This also applies to the colours exported from Tune.

| Option | Default | Values |
| --- | --- | --- |
| `colour` | `"wallpaper"` | `wallpaper`, `accent`, `system` (Windows dark or light mode), `dark`, `light`, `"#rrggbb"`. Wallpaper and accent give nearly black surfaces (nearly white in Windows' light mode), lit in that colour, with controls in a clear version of it. A hex colour sets the shell background directly; Tune uses it as a tint. |
| `accent` | `"auto"` | `auto` (goes with `colour`) or `"#rrggbb"`: switches, sliders and whatever is on or chosen |
| `glow` | `"auto"` | `auto` (goes with `colour`), `none` or `"#rrggbb"`: the light on panels |
| `surface` | `"glass"` | `glass`, `solid`, `transparent`: what pills and popovers are made of |
| `blur` | `18` | 0 to 60 DIPs of extra blur over Windows' glass backdrop |
| `tint_opacity` | `84` | 0 to 100 percent of the surface colour over glass; 100 is opaque |
| `border_width` | `0` | 0 to 4 DIPs, including fractional widths; 0 hides decorative borders |
| `border_opacity` | `18` | 0 to 100 percent; 0 hides decorative borders |
| `border_colour` | `"auto"` | `auto` (white on dark, black on light), `accent`, `white`, `black` or `"#rrggbb"` |
| `radius` | `16` | 0 to 48 DIPs |
| `gap` | `6` | 0 to 32 DIPs between pills; panels keep their own spacing |
| `font` | `"Nunito Sans"` | the font of everything but headings: `Nunito Sans` and `Fredoka`, which come with Mochi, or any installed font family. Letters Mochi's fonts lack come from Segoe UI Variable. |
| `heading_font` | `"Fredoka"` | the font of headings, such as the names of panels and of Tune's sections; the same choices |
| `font_size` | `13` | 9 to 24 DIPs |
| `motion` | `true` | `false` switches animations off, as does Windows' own setting |

Raise **blur** to soften background detail, or lower **tint opacity** to let more of the desktop colour through.
With `blur = 0`, Windows still supplies its own backdrop. Windows may limit transparency; if the extra blur is
unavailable, Mochi uses the system backdrop. Solid panels ignore both glass settings.

Borders apply to the Bar rail and Bit groups, popovers, cards, text fields, the Blob, Puff and Pop.
Keyboard focus rings stay visible with borders off. The Blob uses the accent colour for hover and peeks.

`wallpaper` and `accent` light every panel in that colour, from two corners. The wallpaper gives two colours when it
has two that stand out. `glow` gives another light, also to a surface with a hex colour, which has none by itself.
The Blob is lit too, except a closed notch.

Override `blur`, `tint_opacity`, `border_width`, `border_opacity` and `border_colour` independently.
Each omitted value follows `[glaze]`, not the Bar underneath. Set `border_width = 0` to hide just one border.
A transparent rail or pill has no panel to blur or outline.

```toml
[bar.main]
rail = "glass"

[glaze.bar.main]
blur = 36
border_width = 0

[glaze.bit.clock]
blur = 6
border_width = 2
border_colour = "#89b4fa"
border_opacity = 80

[glaze.blob]
tint_opacity = 45
```

Use the Bar name after `glaze.bar` and the Bit id after `glaze.bit`. A styled Bit gets its own pill, even
beside other Bits in the same zone. Its settings follow it across Bars and into its popovers and item previews.
`[glaze.blob]` styles the whole island, including all tabs and peeks. `[glaze.pop]` styles the launcher and
`[glaze.puff]` the separate pop-up bubble.

## `[keys]`

Command name to shortcut. Shortcuts are modifiers and a key joined with `+`: `Win`, `Ctrl`, `Alt`, `Shift`, then a
letter, digit, `F1`–`F24` or a key name (`Space`, `Enter`, `Tab`, `Escape`, `Left`, `PageUp`, `Comma` …).

```toml
[keys]
"bar.focus" = "Win+Alt+Z"     # default
"blob.open" = "Win+Alt+O"     # default
"pop.open" = "Alt+Space"      # default
"snap.left" = "Win+Ctrl+Alt+Left"   # default, and so for right, up and down
"power.lock" = "Ctrl+Alt+L"
"bit.clock.open" = "Win+Alt+C"
```

A `[keys]` table replaces all the defaults, so write the ones you want to keep as well (Tune does this for you).

A shortcut of `""` means none: `"pop.open" = ""` leaves Alt+Space to other programs, and a profile can drop a
shortcut this way. Disabling Pop or Snap, or removing the Blob from every Bar, releases its shortcuts. Two active commands
cannot share a shortcut, even if the modifiers are written in a different order.

`mochi commands` lists every command. With the Bar focused, arrows (or Tab) move between pills, Enter or Space
clicks, the menu key or Shift+F10 right-clicks, and Escape gives focus back to the window that had it.

## `flavour` and `[flavours.<name>]`

A flavour is a whole look laid under your own settings. Choose one with `flavour` before the first table:

```toml
flavour = "kuro"
```

| Flavour | What it changes |
| --- | --- |
| `mochi` | nothing: nearly black glass lit by your wallpaper (the default) |
| `matcha` | nearly black green `colour`, fresh green `accent` and `glow`, `solid` surface, radius 14; Bars get a `solid` rail; the Blob's style is `notch` |
| `sakura` | warm white `colour`, deep rose `accent`, pink `glow`, `glass` surface with a tint of 92, radius 22, gap 10; Bars get margin 6 |
| `kuro` | black `colour`, vermilion `accent`, no `glow`, `solid` surface, thin borders, radius 2, gap 3; Bars get a `solid` rail and `joined` pills; the Blob's style is `notch` |
| `yuzu` | dark, warm `colour`, bright yellow `accent`, amber `glow`, `glass` surface; Bars get margin 6; Puff at `top-right` |

Settings are laid in this order, each over the one before: the defaults, the flavour, your own mochi.toml, then the
profiles that apply. So anything you write yourself wins over the flavour: with `flavour = "kuro"` and
`radius = 12` in `[glaze]`, pills are dark and solid with a radius of 12.

A flavour changes the same tables as a profile (`glaze`, `bar`, `blob`, `puff`, `pop`, `flip`, `box`, `spread`, `snap`,
`bit`, `keys`), with two differences:

- Its `[bar]` holds Bar options (`edge`, `rail`, `thickness`, `margin`, `left` …), not Bars: they go under every Bar
  you have, or under the default `[bar.main]` when you have none. A table inside a flavour's `[bar]` is a mistake.
- Its `[keys]` only adds shortcuts: your own `[keys]` (or the default shortcuts, when you have none) win, and the
  flavour's fill in commands they leave out.

Imported flavours live in mochi.toml as `[flavours.<name>]`, a description first, then their tables. A name may hold
letters, digits, `_` and `-`, and cannot be a built-in flavour's:

```toml
flavour = "night"

[flavours.night]
description = "Dark blue glass on a bottom Bar."
[flavours.night.glaze]
colour = "#1e2a44"
[flavours.night.bar]
edge = "bottom"
```

Each imported flavour is checked laid under the default settings, and the chosen one laid under yours, as mochi.toml
is: one that would not work is a mistake in the file, named by its line.

To share a flavour, it is written as a file of its own: a root `name` and `description`, then the same tables
without the `flavours.<name>.` part:

```toml
# A Mochi Shell flavour: import it in Tune's Flavours section.
name = "night"
description = "Dark blue glass on a bottom Bar."
[bar]
edge = "bottom"
[glaze]
colour = "#1e2a44"
```

Tune's Flavours section chooses a flavour, exports the current look (the chosen flavour with your `glaze`, `blob`,
`puff`, `pop`, `flip`, `box`, `spread`, `snap`, `bit` and `keys` over it, and your main Bar's options as `[bar]`; profiles stay out) and imports a
file. A flavour can carry commands, such as a Bit's `source`, a click's command, a shortcut or a Pop script, and
addresses it opens or fetches: before importing, Tune lists every one of them in plain words and asks first. It also
writes colour schemes for Windows Terminal and VS Code from the current look.

## `[profile.<name>]`

A profile changes some settings while all its conditions hold: a laptop on its own screen, working hours, an app in
front. Its name may hold letters, digits, `_` and `-`.

| Condition | Holds when |
| --- | --- |
| `screens` | exactly this many screens are connected, 1 to 16 |
| `time` | the time of day is in `"HH:MM-HH:MM"`, start included, end not; `"22:00-07:00"` crosses midnight |
| `apps` | one of these apps is in front, by executable name, in any case, `.exe` optional: `["code", "Teams.exe"]` |

A profile needs at least one condition. `windows = "Work"` puts a set of windows you saved with Snap (`snap.save Work` or
the [snap](#snap-1) Bit) back in place when the profile starts to apply, such as when you dock a laptop. Only windows that
are open move; nothing starts by itself. It works beside `screens` and `time`, not `apps`, and not as Mochi itself
starts.

Its changes are the tables `bar`, `bit`, `blob`, `puff`, `pop`, `flip`, `box`,
`spread`, `snap`, `glaze` and `keys` inside it, written as `[profile.<name>.<table>]`:

```toml
[profile.laptop]
screens = 1
[profile.laptop.bar.main]
edge = "bottom"
[profile.laptop.glaze]
colour = "dark"

[profile.desk]
screens = 2
windows = "Work"

[profile.meetings]
apps = ["Teams.exe", "zoom"]
[profile.meetings.bit.pings]
quiet_in_focus = false
[profile.meetings.keys]
"pop.open" = ""
```

Changes are laid over your everyday settings table by table: options a profile leaves out keep their everyday value,
and a list (such as a Bar zone) or a value is replaced whole. When no `[bar.*]` is written, a profile's `bar` changes
the default `[bar.main]`; when no `[keys]` is written, a profile's `[keys]` adds to the default shortcuts or changes
them. When several profiles apply, they are laid over in the order they appear in the file, so later ones win. Each
profile is checked with the everyday settings as mochi.toml is: one that would not work is a mistake in the file. If
profiles that apply together do not work, Mochi keeps the settings it shows and says why on the warning pill.

Mochi looks again when screens are connected or removed, when a profile's time starts or ends, and when another app
comes to the front (only while some profile has `apps`). Tune's Profiles section adds, edits and removes profiles.

`mochi profile <name>` (the command `profile.use`) holds one profile on, alone and whatever its conditions, until
`mochi profile --auto` (`profile.auto`), or until Mochi quits. It changes nothing in mochi.toml. As you asked for it, the
apps missing from its `windows` start too.

## Commands and scripts

`mochi.exe` also talks to the running shell, from a terminal or a script:

| Command line | What it does |
| --- | --- |
| `mochi run <command> [argument]` | runs any command, such as `mochi run power.lock` |
| `mochi open <what> [text]` | opens `pop`, `blob`, `box`, `flip`, `spread`, `tune`, `config`, or a Bit by its id; what is open already closes, as with its shortcut. The text is what Pop starts with, or the Blob's tab |
| `mochi flavour` | lists the flavours, with `*` before the one in use |
| `mochi flavour <name>` | uses a flavour, writing it into mochi.toml as Tune does (`flavour.use`) |
| `mochi profile` | lists the profiles, with `*` before those that apply |
| `mochi profile <name>`, `mochi profile --auto` | holds a profile on, or lets the conditions choose again |
| `mochi commands` | lists every command and every kind of Bit; works without the shell |

`--json` right after the first word answers in JSON: `mochi run --json power.lock`. Every answer has `ok`, and `error`
when it is `false`:

```json
{"ok":true}
{"ok":false,"error":"mochi.toml has no profile \"travel\""}
{"ok":true,"held":null,"profiles":[{"name":"laptop","when":"1 screen","active":true}]}
{"ok":true,"flavours":[{"name":"kuro","description":"…","built_in":true,"active":false}]}
{"ok":true,"commands":[{"name":"power.lock","about":"Lock the PC"}],"bits":[{"name":"clock","about":"…"}]}
```

The exit code is 0 when it worked, 1 when it did not and 2 when the command line itself is wrong, which is always
explained as text. `ok` means Mochi took the command and passed it on: what a device, a website or another app does with
it afterwards is not in the answer.

`mochi.exe` is a windowed program, so PowerShell does not wait for it unless its output goes somewhere:

```powershell
$answer = mochi profile laptop --json | ConvertFrom-Json
if (-not $answer.ok) { $answer.error }
```

Only programs of the account Mochi runs as can reach it, and only on this PC. When Mochi runs as administrator, only
programs that do too.

## `[bit.<id>]`

Options for one Bit. A Bit's id is its kind's name (`clock`), or any name with `type` set (`[bit.vpn]`,
`type = "custom"`). Every Bit takes these, which win over the Bit's own behaviour:

| Option | What it does |
| --- | --- |
| `on_click`, `on_right_click`, `on_middle_click` | an action |
| `on_wheel_up`, `on_wheel_down` | an action per wheel notch |

An action is a command (`power.lock`, `bit.clock.open`, `media.seek 0.5`), a link or settings page
(`https://…`, `ms-settings:display`), or else a command line, run without a window.

Copies of a Bit share one history or task list. If you place multiple ids of the same kind, use the same
`keep`, `secrets` and `save` for Clipboard, `keep` and `save` for Pings, and `numbers` and `progress` for Tasks.

### clock

| Option | Default |
| --- | --- |
| `format` | the locale's short time, then `  ddd d MMM` |

`format` uses Windows date and time pictures: `d dd ddd dddd M MM MMM MMMM yy yyyy h hh H HH m mm s ss t tt`, with
text in single quotes kept as written. With `s` or `ss` the clock ticks every second. Left click shows the local
time, UTC offset and full date above a calendar. The clock stays on today while you browse months
(`bit.<id>.previous_month`, `bit.<id>.next_month`, `bit.<id>.today`); right click opens Windows' date and time
settings. In the Blob its tab is called Calendar.

### window

No options. Shows the window in front, with a pin when it stays on top. Left click shows its app and window
state and offers Minimise, Maximise or Restore, Keep on top or Unpin, and Close. Middle click closes it.

### media

| Option | Default | Values |
| --- | --- | --- |
| `bars` | `true` | `false` leaves out the bars that move beside what plays. They are for show and do not follow the sound; Windows redraws them all the time while music plays, which `false` saves |
| `lyrics` | `false` | `true` shows synced lyrics: the line being sung in the closed Blob, and the previous, current and next line in the open look |

Shows what is playing with its cover, when the player gives Windows one; left click opens playback controls lit in the
cover's colour, and a seek slider with elapsed time on the left and duration on the right. The play button and the
slider take the cover's colour too, here and on the home tab. Under them is the audio
output in use; click it (`bit.media.outputs`) to list the others, and one of those to make it the default for
every use, as Windows' sound settings do (`media.output <id>`). Middle click plays or pauses. In the Blob, a playing
song is an activity.
Drag the timeline to preview the elapsed time. Release to seek or press Escape to cancel.

**Online:** with `lyrics = true`, the artist, title, album and length of each track are sent to
[lrclib.net](https://lrclib.net) over https, once per track. Nothing is sent with the default.

### calendar

| Option | Default | Values |
| --- | --- | --- |
| `links` | `[]` | calendar feeds (ICS): `https://`, `http://`, `webcal://` or `webcals://` addresses |
| `every` | `"15m"` | how often each link is fetched again; at least `1m` |

A month with ‹ › and Today (`bit.<id>.previous_month`, `next_month`, `today`); days with events or reminders are
marked with a dot. Clicking a day (`bit.<id>.day 2026-12-24`) lists its events and reminders. Events with a link get a Join
(Teams, Zoom, Meet, Webex) or Open button; an invitation's meeting comes before any other link in it. Under the list,
type a reminder in plain words and press Enter (`reminders.add`); a line under the field shows what it understood. If no
time is recognised, Enter leaves the draft in place to correct. The Bar shows the next event or reminder today.

Plain words, in English: `in 20 min`, `in 2 hours`, `in 3 days at 5pm`, `at 5pm`, `5:30 pm`, `17:00`, `noon`,
`tomorrow`, `tonight`, `morning`, `afternoon`, `evening`, `friday`, `on fri`, `next monday`, `24 dec`, `dec 24`,
`2026-12-24`. A day without a time means 9:00; a time already past today means tomorrow. `remind me to …` is fine.

When a reminder comes due it peeks and stays a Blob activity until removed; an event peeks 5 minutes before and is
an activity for the 10 minutes before it starts. An online meeting has its Join button there too, and stays until 5
minutes after it started. Reminders are kept in `%LOCALAPPDATA%\MochiShell\reminders.txt`.

Limits: floating and `TZID` times are read as local time; UTC times use today's offset. Repeating events follow
DAILY, WEEKLY (BYDAY), MONTHLY and YEARLY rules with INTERVAL, COUNT, UNTIL and EXDATE; other rule parts show only
the first time.

**Online:** each link is fetched every `every`. Nothing is fetched without links.

### weather

| Option | Default | Values |
| --- | --- | --- |
| `place` | none | a city (`"Kraków"`), one in a country or region (`"Springfield, Illinois"`), or latitude and longitude (`"50.06, 19.94"`) |
| `units` | `"celsius"` | `celsius` (with km/h) or `fahrenheit` (with mph) |
| `every` | `"30m"` | how often the forecast is fetched again; at least `10m` |

```toml
[bit.weather]
place = "Kraków"
```

The sky and the temperature on the Bar; open, the weather now, the next six hours and five days, with the chance of rain
from 10% on. Not on by default: add `"weather"` to a Bar zone or to `[blob] bits`, or switch it on in Tune. When a
forecast cannot be fetched, the last one stays with the reason under it.

**Online:** with a `place`, its name is sent to [open-meteo.com](https://open-meteo.com) to find it, then its
coordinates, rounded to about a kilometre, every `every` while the Bit shows. Nothing is sent without a place.

### todo

No options. A list of things to do: type one and press Enter, click it to tick it off, click it again to put it back.
What is done moves to the end of the list until you clear it. The Bar shows how many are left. Not on by default: add
`"todo"` to a Bar zone or to `[blob] bits`, or switch it on in Tune.

Commands, which work while the Bit is in use: `todo.add <text>`, `todo.done <id>`, `todo.undo <id>`,
`todo.remove <id>` and `todo.clear` (what is done). The list is kept in `%LOCALAPPDATA%\MochiShell\todo.txt`, one
`[ ] text` or `[x] text` per line; edit it only while Mochi is closed. For something with a time, use a reminder.

### notes

| Option | Default | Values |
| --- | --- | --- |
| `folder` | none | a folder's full path; left out, Mochi keeps the notes in `%LOCALAPPDATA%\MochiShell\notes` |

```toml
[bit.notes]
folder = 'D:\Obsidian\Inbox'
```

Notes, each a text file. Type one and press Enter: it becomes a `.md` file named after its first words. Click a note to
edit it right there, as plain text; it is saved as you type. If its file was changed in another program meanwhile, that
stays as it is and your text goes into a new note beside it. Notes over 32 KB, and files that are not UTF-8, are only
shown, with a button that opens them in another program. The list has the 200 `.md` and `.txt` files
changed last in the folder, not those in folders inside it. Files changed elsewhere show when you open the Bit again.
Not on by default: add `"notes"` to a Bar zone or to `[blob] bits`, or switch it on in Tune.

Commands, which work while the Bit is in use: `notes.new <text>`, `notes.show <id>` (without an id, the list),
`notes.append <text>` (to the note shown), `notes.write <id> <text>` (replaces all of its text), `notes.edit <id>` (opens
it in another program) and `notes.remove <id>`.

### capture

| Option | Default | Values |
| --- | --- | --- |
| `folder` | Windows' Screenshots | a folder's full path |
| `copy` | `true` | also put each picture on the clipboard |

Pictures of the window in front or the screen under the pointer, at once or after 3, 5 or 10 seconds, saved as PNG files.
Region and Record open Windows' own snipping tool, which saves where its settings say. **Text** copies text you cannot
select, such as in a picture, a video or a dialog: drag over it, and its lines go on the clipboard; Escape or a right click
leaves. Under them are the last six pictures in the folder: click one to open it, or drag it out into another program
(from the Blob). Not on by default: add `"capture"` to a Bar zone or to `[blob] bits`, or switch it on in Tune.

Commands: `capture.region`, `capture.window`, `capture.screen`, `capture.record` and `capture.text`, each with the seconds
to wait first (0 to 60) if you like. They work while the Bit is on screen, so not while a fullscreen app covers the Bar;
`capture.text` works always, also without the Bit.

```toml
[keys]
"capture.screen" = "Ctrl+Alt+S"
"capture.text" = "Ctrl+Alt+T"
```

Text is read by the recognition built into Windows, on this PC, in the language you type in when Windows can read it,
else in the first of your Windows languages it can. Windows comes with it for its own language; add others in Settings,
Time & language, Language & region: Language options of a language, or Optional features. Without the right one, letters
such as `ą` come out as `a`.

### wallpapers

| Option | Default | Values |
| --- | --- | --- |
| `folder` | the pictures that come with Windows | a folder's full path; folders inside it count too |
| `every` | none | show a new one this often; at least `1m`. Left out, only when you ask |
| `shuffle` | `false` | `true` takes any other picture, `false` the next by name |

```toml
[bit.wallpapers]
folder = 'D:\Wallpapers'
every = "24h"
shuffle = true
```

The pictures in a folder, nine to a page; click one to make it the wallpaper of every screen. A slideshow set in Windows
ends then. With `colour = "wallpaper"`, Mochi's own colours follow. Changing by itself works while the Bit is in use. Not
on by default: add `"wallpapers"` to a Bar zone or to `[blob] bits`, or switch it on in Tune.

Commands: `wallpapers.next`, `wallpapers.previous`, `wallpapers.set <path>` and `wallpapers.page <number>`.

### mirror

| Option | Default | Values |
| --- | --- | --- |
| `camera` | the first one | part of the camera's name, such as `"Logitech"` |
| `flip` | `true` | `false` shows you as others see you |

What your camera sees, for a look before a call. The camera is on while the mirror is open and off as soon as you close
it or go to another tab; the picture is never saved or sent. Not on by default: add `"mirror"` to a Bar zone or to
`[blob] bits`, or switch it on in Tune. If Windows keeps apps from the camera, the mirror has a button to that setting.

### world

| Option | Default | Values |
| --- | --- | --- |
| `places` | `["London", "New York", "Tokyo"]` | 1 to 8 large cities, countries or zone names (`UTC`), or `{ name = "Ana", zone = "Lisbon" }` |

What time it is elsewhere, with the difference from here and whether it is day there. The Bar shows the first two. Not
on by default: add `"world"` to a Bar zone or to `[blob] bits`, or switch it on in Tune. For a town Mochi does not
know, name it yourself and give a large city in its time zone. Nothing goes online.

### home

No options. The Blob's first tab: a greeting, the date and the time, over a card from each other tab that has one:

- **media**: the song with its cover, transport buttons and how far it is, while there is one;
- **calendar**: this week, the chosen day's first three events and reminders, and the reminder field;
- **timers**: the timer (or the stopwatch, while it has time on it and no timer is set) and the focus session, each in a
  ring that shows how much is left;
- **clipboard**, **pocket** and **pings**: the newest entry, and how many Pocket and Pings hold. Pocket shows its two
  newest picture files instead of a name;
- **weather**: the weather now, and the day's lowest and highest temperature;
- **todo**: how many things there are to do, and the first three to tick off; only the next one from six small cards on;
- **world**: the first two places' times.

Click a card to open its tab. The cards are in the order of the tabs, and a tab you switch off takes its card with it.
With more than six small cards, three share a row and leave out their counts, rings and pictures.
At rest home shows the date and time. It works only in the Blob; on a Bar, use `clock`.

### timers

| Option | Default | Values |
| --- | --- | --- |
| `focus` | `"25m"` | a focus session, `1m` to `4h` |
| `short_break` | `"5m"` | `1m` to `4h` |
| `long_break` | `"15m"` | `1m` to `4h` |
| `rounds` | `4` | 1 to 12: a long break after this many focus sessions |

A timer (presets 1, 5, 10, 25 min, or type `90s`, `5m`, `1h 30m`, `25` = minutes), a stopwatch with laps, and focus
sessions. Open, a ring shows the time left of the timer, or of the focus session or break when no timer is set; the
others are a row each. While a focus session has the ring, a timer starts with a preset (or `start`) only.
Commands: `bit.<id>.start <length>`, `pause`, `resume`, `add <length>`, `reset`; `stopwatch_start`,
`stopwatch_pause`, `stopwatch_lap`, `stopwatch_reset`; `focus_start [length]` (`1m` to `4h`, for this series of
sessions), `focus_skip`, `focus_stop`. What runs is a
Blob activity; a finished timer and every focus phase change peek. The Bar shows the running time. Timers count
only while Mochi runs.

### clipboard

| Option | Default | Values |
| --- | --- | --- |
| `keep` | `50` | 1 to 500 entries, not counting pinned ones |
| `secrets` | `"skip"` | `skip` ignores what password managers copy; `encrypt` keeps it encrypted, shown as `••••••••` |
| `save` | `false` | `true` keeps the history between runs |

The text copied, newest first: type to search, click an entry to copy it again (the Blob closes and the window you
came from gets focus back, ready to paste), pin entries to keep them above Recent, remove them, or choose
Clear unpinned. The list shows 12 at a time; use the arrows below the list to browse older entries.
Search skips secrets and hides Clear unpinned so
you don't delete entries outside the results.
Copying a secret back marks it so Windows' own and cloud clipboard history
skip it.

Pinned entries (and with `save`, the whole history) are kept in `%LOCALAPPDATA%\MochiShell\clipboard.bin`,
encrypted for the Windows user (DPAPI). Text only: images and files are not recorded. Nothing is sent online.

### pings

| Option | Default | Values |
| --- | --- | --- |
| `keep` | `100` | 1 to 500 past notifications kept as history |
| `save` | `false` | `true` keeps the history between runs |
| `quiet_hours` | none | a daily span without peeks, `"22:00-07:00"` (may cross midnight) |
| `quiet_in_focus` | `true` | no peeks during a focus session's focus phase (the timers Bit, on a Bar or in the Blob) |
| `quiet_in_fullscreen` | `true` | no peeks while a fullscreen app, a game or a presentation is in front |

Windows' notifications, grouped by app with the newest app first (three each; `N more` shows the rest). Click one to
open its app, `×` to dismiss it from Windows' notification centre, `Clear all` to dismiss them all; dismissed ones move
to `History`, where search finds them and `×` forgets them. Use `Show older` to see more results. Bulk clearing
is hidden while searching. A notification with a login code (4 to 8 digits, or a
short code of capitals and digits, in a text that mentions a code) gets a Copy button, in the list and in its peek.
The bell beside an app's name stops its peeks (it stays in the list); the eye hides it from Mochi altogether
(Windows still shows it). `Apps` lists the apps given a rule, with `Show again`. Rules are commands too:
`pings.rule show|quiet|hide <app id>`, and so are `pings.dismiss <id>`, `pings.clear`, `pings.forget <id>` and
`pings.forget_history`.

New notifications peek in the Blob when Pings is one of its tabs, unless it is quiet: the crossed-out bell
(`bit.<id>.quiet`) turns on do not disturb until it is turned off or mochi.toml is applied again, and
`quiet_hours`, focus sessions and fullscreen apps keep it quiet as set above. The Bar shows a bell with the number
of notifications in Windows' notification centre, crossed out while quiet. Windows still shows its own banners; to
rely on Pings alone, switch off an app's "Show notification banners" in Settings › System › Notifications (it stays
in the notification centre, so Pings still sees it).

Where Windows lets only apps with package identity read notifications, Pings needs Mochi's identity package, which a
signed release registers when it installs (see `docs/decisions/0019-pings.md`); without it the list says so. Build
26300 lets any desktop app read them once allowed. Windows asks once whether Mochi may read them, and
the answer is kept in Settings › Privacy & security › Notifications. Rules are kept in
`%LOCALAPPDATA%\MochiShell\pings.txt`; with `save`, the history in `pings.bin`, encrypted for the Windows user
(DPAPI). Nothing is sent online.

### pocket

No options. A stash for files, folders, text, links and pictures, in named pockets. Drag things onto the Blob: it
opens on the Pocket tab, and a drop puts them in the pocket shown. Drag an item (or `All files`) out of the tab into
a folder or an app. Drag from the name or its detail; the × that shows at the right while the pointer is on an item removes it from Pocket.
Use the arrows below the list to browse ten items at a time.
The Copy / Move switch decides what dragging files out does; text and links are always copied,
and with Move they leave the pocket once dropped. Click an item to open it (text is copied instead).

Without a mouse: `Paste` puts what is on the clipboard in the pocket; Enter on a text copies it, and Enter on
`All files` (or `pocket.copy`) puts the pocket's files on the clipboard as files, ready to paste in Explorer (as a
cut with Move). Pockets are made by typing a name in `New pocket`, switched with their buttons, renamed with
`pocket.rename`, and forgotten with Forget (`pocket.delete`). Every command is in `mochi commands`.

Pocket never deletes or overwrites your files. It keeps where a file is, not a copy: taking an item out, clearing or
forgetting a pocket only forgets it, a file that has moved shows as missing, and dragging out with Move leaves the
moving to the app you drop on (Explorer asks before replacing anything). Things dropped as data rather than files
(a picture from a browser, a mail attachment) are saved in `%LOCALAPPDATA%\MochiShell\pocket\` under a name that is
not taken yet and shown as `saved`; those copies are Pocket's own and are deleted when their item is taken out. The
list of pockets is kept in `%LOCALAPPDATA%\MochiShell\pocket.txt`. Nothing is sent online. Dragging works in the
Blob; on the Bar, the Pocket Bit's popover offers the same items with clicks, Paste and copy.

### ai

Add `"ai"` to a Bar zone, for example `right = ["ai", "system", "clock", "power"]` under `[bar.main]`.
The Bar shows the percentage **used** beside each provider's icon: OpenAI's for Codex, Claude's for Claude Code.
Under `[bit.ai]`, `period = "5h"` (default)
shows the five-hour window; `"week"` shows the weekly one. Open the Bit for both windows and reset countdowns.
A dash means no current reading, not 0%. These are subscription limits, not API charges or token counts.

**Sign in from the Bit.** Install the official `codex.exe` and `claude.exe` on PATH. Open AI usage and click
**Sign in** beside the provider. Its CLI runs without a terminal and opens your browser for authorization.
This changes the account in that CLI too. Finish within five minutes and reopen the Bit to see the result.

- **Codex:** Sign in, or click **Use CLI** to reuse an existing ChatGPT login without opening the browser.
  On a successful usage check, Mochi remembers to check through Codex every minute while the Bit is
  active, including after restart. **Disconnect** returns to local snapshots without signing out of Codex.
  Commands: `ai.codex.login`, `ai.codex.connect`, `ai.codex.disconnect`.
- **Claude Code:** Already signed in? Click **Auto refresh** (`ai.claude.connect`) to check usage now and
  every minute while the Bit is active. No message, open session or status line is required. Mochi
  runs Claude Code's built-in `/usage` command and remembers the choice after the first successful check.
  **Pause** (`ai.claude.disconnect`) stops these checks without signing out or changing your status line.
  **Sign in** (`ai.claude.login`) and **Set up** (`ai.claude.setup`) enable both automatic checks and the
  [status line](https://code.claude.com/docs/en/statusline). If `/usage` doesn't return a structured
  subscription report, update Claude Code and check your subscription sign-in. Local readings still work.

**Local snapshots.** Mochi checks local files every 30 seconds. Activity on other devices won't appear in
these files until the corresponding CLI reports it.

- **Codex:** use Codex signed in with ChatGPT. Mochi looks for `token_count` rate limits in the last 512 KiB
  of the 16 most recently modified rollouts in today's and the previous seven date folders under
  `%CODEX_HOME%\sessions` (default `%USERPROFILE%\.codex\sessions`). Older sessions or disabled logs may give no reading.
- **Claude Code:** Mochi adds `statusLine` to `%USERPROFILE%\.claude\settings.json` (or `settings.json`
  under an absolute `CLAUDE_CONFIG_DIR`). It keeps a backup of an existing file as `settings.json.mochi-N.bak`.
  If you already have a custom `type: "command"` status line, **Set up** or **Sign in** puts
  `mochi.exe claude-status --passthrough` before your command in a Git Bash pipeline. Your command still
  receives the original input and controls the entire display. Padding and refresh settings stay as they were.
  Invalid or ambiguous entries, explicit shell overrides and existing `claude-status` integrations are left alone.
  **Remove** (`ai.claude.remove`) strips Mochi's wrapper, keeping your command and later settings edits.
  Removing the Bit alone doesn't stop the status line; use **Remove** first. Uninstall also checks
  for and removes the installed copy's status line.

### system

| Option | Default | Values |
| --- | --- | --- |
| `every` | `"2s"` | at least `500ms` |
| `show` | `["cpu", "memory"]` | what the Bar shows, any of `cpu`, `memory`, `network`, `gpu`, `temperature`, `disk` |

On the Bar, `network` is the download speed, `gpu` the busiest graphics card, `temperature` the graphics card's, and
`disk` how full the drive with Windows on it is. A reading this PC does not have shows a dash. Meters use the warning
colour at 90% or higher, the temperature at 85 °C or higher.

Open System to see all of them: memory used and total; each graphics card with its memory and temperature; download and
upload rates; how full up to eight built-in drives are, with what is read and written on them; and a shortcut to Task
Manager. Graphics readings are the ones Task Manager shows.

Mochi cannot show the processor's temperature: Windows gives it only to drivers, which need administrator rights to
install.

The system service samples only while a Bar showing this Bit is visible.

### power

No options. The Bar shows a power icon or the battery level, with a warning at 20% or less on battery.
Left click shows the current power mode when available, charging and saver status, and controls for lock, sleep,
hibernate, restart, shut down, sign out and Mochi settings. Right click opens Windows' power settings.

### status

| Option | Default | Values |
| --- | --- | --- |
| `tiles` | all ten | any of `wifi`, `bluetooth`, `vpn`, `hotspot`, `airplane`, `night_light`, `dark`, `projection`, `power_mode`, `keep_awake`, in the order shown; `[]` shows none |
| `sliders` | `["volume", "microphone", "brightness"]` | any of those three, in the order shown |
| `custom` | `[]` | tiles of your own, shown after the others (below) |

The Bar shows the network (Wi-Fi strength, cable, airplane mode, Wi-Fi off, or a crossed-out globe when there is no
connection; dimmed without internet), a shield while a VPN is connected, the volume (crossed out when muted) and the
battery with its percentage when there is one; the tooltip says the same in words. The wheel changes the volume.
Left click opens the Panel:

- **Header**: battery level and charging or saver status when available, and a shortcut to Windows settings.
- **Tiles**: Wi-Fi and Bluetooth are large, first, and show their state (the network, `Off`, `2 connected`); the
  others are small, up to four to a row, in the order of `tiles`. A tile is filled with the accent colour when on. A
  click switches it with an explicit command (`network.wifi off` when Wi-Fi is on). Wi-Fi and Bluetooth have a chevron
  that opens their page; Project and Power mode open their page with the click itself, and so does VPN when more
  than one is set up. Tiles for what this PC
  lacks (no Wi-Fi adapter, no Bluetooth, no VPN set up, nothing to share a hotspot from, one screen for Project, no
  power mode) are left out.
- **Sliders**: the volume with a mute button and a chevron into the Sound page; the microphone with its mute button;
  the first screen's brightness, with a chevron into a page with every screen when there are several. A slider shows
  only when Windows reports it (an external screen needs DDC/CI).
- **Footer**: labelled buttons for Lock, Sleep, Restart, Shut down and Sign out.

Pages (`bit.<id>.page <name>`, back with `bit.<id>.back`) have a back button, their title, their switch, a list and
a More settings link to Windows' own page:

- `wifi`: networks in range, strongest first, with signal and whether they are secured; the one in use is marked and
  a click on it disconnects, a click on another connects (Windows asks for a password when it has none saved). The
  ↻ button looks again (`bit.<id>.refresh`). When Windows refuses the list because location access is off, the page
  says so and links to Settings › Privacy › Location.
- `bluetooth`: paired devices with their kind, battery and whether they are connected; a click connects or
  disconnects.
- `vpn`: the VPN connections set up in Windows; a click connects or disconnects.
- `projection`: PC screen only, Duplicate, Extend, Second screen only (as Win+P).
- `power_mode`: Best power efficiency, Balanced, Best performance.
- `sound`: output devices and microphones (a click makes one the default), and each app playing sound with its own
  mute button and volume slider; links to Windows' sound settings and volume mixer.
- `brightness`: every screen's brightness.

Opening the Panel scans for Wi-Fi networks and reads external screens' brightness again, and always starts on the
tiles: a page lasts until you go back or close the Panel. Tab and the arrows move between controls, Enter or Space
clicks, Left and Right move a focused slider, and Escape closes. Drag a slider to preview its percentage;
release to apply or press Escape to cancel. When Windows refuses a switch (or has no public way
to make it), Mochi opens that switch's settings page instead.

A custom tile is an inline table with these keys:

| Key | Required | What it does |
| --- | --- | --- |
| `name` | yes | the tile's name |
| `glyph` | no | `bolt` (default), `shield`, `globe`, `lock`, `home`, `terminal`, `code`, `cloud`, `sync`, `link`, `eye`, `bulb`, `music`, `bell`, `flag`, `star`, `coffee`, `power` |
| `on` | yes | the action a click does; with `off`, the action that turns it on |
| `off` | no | the action that turns it off; without it the tile is a button. Needs `check` |
| `check` | no | a command line whose output's first line says `on`, `true`, `yes` or `1` (filled), or `off`, `false`, `no` or `0` |
| `every` | no | how often `check` runs again, at least `1s`; without it, at start and whenever the Panel opens |

```toml
[bit.status]
tiles = ["wifi", "bluetooth", "night_light", "dark", "keep_awake"]
sliders = ["volume", "brightness"]
custom = [
  { name = "Work VPN", glyph = "shield", on = "rasdial Work", off = "rasdial Work /disconnect", check = "vpn-up.cmd", every = "30s" },
  { name = "Notes", glyph = "bulb", on = "notepad" },
]
```

The Panel's commands, which also work from `[keys]` and `mochi run`:

| Command | What it does |
| --- | --- |
| `audio.volume <0-1>` | the default output's volume |
| `audio.mute [on\|off]` | mutes the default output; nothing toggles |
| `audio.mic_volume <0-1>` | the default microphone's volume |
| `audio.mic_mute [on\|off]` | mutes the default microphone; nothing toggles |
| `audio.input <id>` | makes a microphone the default |
| `audio.app_volume <id> <0-1>` | an app's volume |
| `audio.app_mute <id> [on\|off]` | mutes an app; nothing toggles |
| `media.output <id>` | makes an output the default |
| `network.wifi on\|off` | Wi-Fi |
| `network.connect <name>` | connects to a Wi-Fi network |
| `network.disconnect` | leaves the Wi-Fi network |
| `network.vpn_connect <name>`, `network.vpn_disconnect <name>` | a VPN |
| `network.hotspot on\|off` | the mobile hotspot |
| `network.airplane on\|off` | airplane mode |
| `bluetooth.power on\|off` | Bluetooth |
| `bluetooth.connect <id>`, `bluetooth.disconnect <id>` | a paired device |
| `display.brightness <id> <0-1>` | a screen's brightness |
| `display.night_light on\|off` | night light |
| `display.dark on\|off` | dark mode |
| `display.projection pc\|duplicate\|extend\|second` | how the screens are used, as Win+P |
| `power.mode efficiency\|balanced\|performance` | Windows' power mode |
| `power.keep_awake on\|off` | keeps the PC and screen awake while Mochi runs |
| `power.lock`, `power.sleep`, `power.hibernate`, `power.restart`, `power.shutdown`, `power.signout` | the session |

Ids are those Windows gives (device and screen ids); the Panel's controls fill them in, and `mochi commands` lists
every command. Nothing is sent online; the commands in `check` run as you wrote them.

### tasks

| Option | Default | Values |
| --- | --- | --- |
| `numbers` | `true` | `true` makes Win+1 … Win+9 and Win+0 bring up the first ten apps (starting them when they do not run); Shift adds another window |
| `progress` | `true` | `true` shows the badges and progress apps give their taskbar button |
| `labels` | `false` | `true` shows each running app's front window title, cut short, beside its icon |

The taskbar's apps: pinned ones first in your order, then the others as they started. Each is its icon, with a
badge (such as an unread count) in its corner and a line under it: none when it is only pinned, muted when it runs,
in the accent colour when one of its windows is in front, and a progress bar while it reports progress (muted when
paused or busy, warning-coloured on an error). An extra dot marks multiple windows when no progress is showing.
A window asking for attention tints its app.

Left click starts the app, brings up its window (or minimises it when it is already in front), or lists its windows
with live previews and a close button each. Middle click starts another window. Right click lists the app's jump
list (its tasks and recent or pinned files), then starts it, pins or unpins it, and closes its windows. Resting the
pointer on an app shows its window count and previews up to four windows; drag an app along the Bar to move it.
Commands: `tasks.activate <window>`,
`tasks.launch`, `tasks.pin`, `tasks.unpin`, `tasks.move <position>`, `tasks.close`, `tasks.jumplist` and
`tasks.jump <id>` (each with the app's key last), and `tasks.number [new] <1-10>`.

With `progress`, Mochi receives what apps tell the taskbar (`ITaskbarList3`) by posing as it, and passes everything
on to Windows' own taskbar. Limits: badges of Store apps (their live tile and notification counts) are not shown;
jump lists come from what Windows keeps for each app. Pins are kept in `%LOCALAPPDATA%\MochiShell`. Nothing is sent
online.

### tray

No options. The notification area: icons you keep on the Bar, then a chevron that opens Crumbs with every icon.
Clicks go to the icon's app as they are (left, right, middle); resting the pointer on an icon shows its tip, unless
the app shows its own pop-up. Drag icons along the Bar to reorder them.

Crumbs shows how many icons are on the Bar and searches by tip and app. Click or drag an icon or its name just
as on the Bar. Beside it, choose On Bar (pin), When active (stopwatch, for a minute after its icon or tip changes),
or Crumbs only (crossed-out eye, the default). The arrows move the icon up or down.
Use Windows' tray (`tray.windows`) hands the icons back to Windows' own taskbar, showing it if Mochi hid it;
the Bar then shows one Windows tray button that takes them back (`tray.mochi`). Commands, each with the icon's key
last: `tray.click <left|right|middle|double|key>`, `tray.hover <on|off>`, `tray.rule <always|active|never>`,
`tray.move <position>`.

Mochi receives the icons by posing as the taskbar to the apps and passes everything on to Windows' tray, so icons
come back after Explorer restarts and nothing is lost when Mochi stops. Limits: icons of programs running as
administrator may not answer clicks. A few programs show their icon only once: with Windows 11's own taskbar, one of
those started before Mochi is missing until it changes its icon or starts again; with the classic taskbar
(ExplorerPatcher), Mochi finds it. Rules and order are kept in `%LOCALAPPDATA%\MochiShell`. Nothing is sent online.

### launcher

| Option | Default | Values |
| --- | --- | --- |
| `opens` | `"pop"` | `pop`, or `box` for the start menu |
| `text` | none | words beside the icon |
| `query` | none | what Pop starts with, such as `">"` for commands or `"/"` for files; not with `opens = "box"` |

An icon; a click opens Pop or Box.

```toml
[bar.main]
left = ["launcher", "window"]

[bit.commands]
type = "launcher"
text = "Commands"
query = ">"

[bit.start]
type = "launcher"
opens = "box"
```

### desktops

A dot per virtual desktop, a longer one for the desktop shown. Click a dot to show its desktop, or the longer one to
open Spread; a middle click adds a desktop, and the wheel goes to the next one. No options.

### workspaces

The workspaces of [Mochi Tiles](https://github.com/barttob/mochi-tiles), the tiling window manager beside Mochi, each in its
place: a dot while it is empty, else the icon of the window used last there. Neighbours with windows share a lighter pill. The
one in use has a circle in the accent colour, those that other screens show a lighter circle, and one with a window that asks for
attention a mark at its corner. If Mochi Tiles gives every screen its own numbers, each has a row of its own.

Click a workspace to go there, or the one in use for a picture of all of them; the wheel goes to the next one on the screen in
use, and resting on one says which it is and what is on it. Without Mochi Tiles the Bit is a grey icon. Not on by default: add
`"workspaces"` to a Bar zone, or switch it on in Tune. If you had `[bit.workspaces]` with `type = "custom"` for this, delete
that table.

| Option | Default | What it does |
| --- | --- | --- |
| `slots` | `5` | 1 to 9: the numbers that are always there; higher ones show while there are such workspaces |

An icon changes at once with a Mochi Tiles from after 28 December 2026; an older one tells only when a workspace changes.

`tiles.run <command>` has Mochi Tiles do any of its commands from a shortcut or a click: `tiles.run workspace.show 2`,
`tiles.run window.float`. `mochi-tiles commands` lists them.

### keyboard

The language you type in, such as `ENG`; with the country (`ENG US`) when two of your layouts share a language. Click for
the next layout, or turn the wheel. Right-click (`bit.keyboard.open`) for all of them and a way to Windows' language
settings. No options. Not on by default: add `"keyboard"` to a Bar zone, or switch it on in Tune.

`keyboard.next`, `keyboard.previous` and `keyboard.use 04090409` do the same from a shortcut or `mochi run`, whether or not
the Bit is on the Bar. They switch the window in front, and with it the others, unless Windows is set to keep a
layout per window. Windows does not let Mochi switch the layout of a program running as administrator. Several input
methods of one language, such as two for Japanese, count as one here; Win+Space goes through each.

### snap

An icon that opens your saved sets of windows (see [`[snap]`](#snap)): type a name and press Enter to save the open
ones, **Open** to put a set back, **×** to forget it. No options.

```toml
[bar.main]
left = ["desktops", "window"]
right = ["snap", "system", "clock", "power"]
```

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

**Online:** with `url`, that address is fetched every `every`. With `source`, Mochi only runs your command.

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

### mod

A Mod: a Bit from a program of its own, in a folder in `%APPDATA%\MochiShell\mods\`. It is off until you switch it on in
Tune, under **Mods**, which shows what it asks to do. It runs only while its Bit is on screen, and cannot get at your
files, the clipboard's text, the screen or other programs. [mods.md](mods.md) says how to write one.

| Option | Default | What it does |
| --- | --- | --- |
| `mod` | (required) | the name of its folder |
| `options` | none | a table handed to the Mod as it is; its description says which options it knows |

A Mod that hangs, needs more memory than it asked for or ends by itself is started again after 1, 10 and 60 seconds. After
the fourth time within ten minutes it stays off; its Bit then says why and has **Start again**
(`bit.<id>.mod_start`).

**Online:** only a Mod you allowed to use the internet, with the servers it chooses.

```toml
[bit.builds]
type = "mod"
mod = "builds"
options = { repository = "barttob/mochi" }
```
