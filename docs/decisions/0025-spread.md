# 0025: Spread: every window at once on Win+Tab, virtual desktops through the registry and Windows' own shortcuts

## Decision

- **Spread is a surface** (`surfaces/spread/`), like Flip: a `WindowKind::Popup` made on the first open and kept hidden
  between opens. It covers the work area of the screen under the pointer. Hidden, its picture shrinks to one pixel, so
  the memory of a screen-sized picture is only used while it shows.
- **The filter, the choice and the tiles are Flip's** (`mochi_flip::logic::State`, `mochi_flip::view::Draw`): typing,
  arrows, Enter, Delete, Ctrl+M and Ctrl+P mean the same in both. Spread adds the desktops and dragging. What it does
  (`logic.rs`) and how it looks (`view.rs`, `mochi render spread`) are pure.
- **Typing filters in place; Pop takes over only when nothing matches.** Enter then runs `pop.open` with the text.
- **Win+Tab is taken by the shared keyboard hook** (0024) and becomes the command `spread.open`. In Direct3D's
  exclusive fullscreen Mochi presses Win+Tab itself, marked, so Windows' Task View opens.
- **The list of desktops comes from the registry**
  (`HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops`), which Explorer keeps up to date and
  `RegNotifyChangeKeyValue` watches without polling. Windows documents no way to list desktops. The values are missing
  until there has been a second desktop; that reads as one desktop.
- **Showing, adding and closing a desktop presses Windows' own shortcuts** (Win+Ctrl+arrows, D and F4). They are
  documented and have not changed since Windows 10. Going from desktop 1 to 4 passes the ones between.
- **Moving a window to another desktop is experimental and off by default** (`[spread] move_windows`). The documented
  `MoveWindowToDesktop` refuses other programs' windows, so it needs Explorer's internal interface, whose layout
  changes with Windows builds. It runs as `mochi move-window` in a process of its own, so a changed interface crashes
  the helper and not the shell. The helper then asks the documented `GetWindowDesktopId` whether the window moved,
  and reports failure when it did not.
- **The background is nearly solid** even with glass elsewhere: over a screen of bright windows, text on glass was hard
  to read.
- **The Desktops Bit** needs its own small service (`Need::Desktops`); Spread reads the desktops when it opens.
- Flip's look-up of names and icons moved to `services/windows.rs`, which Flip and Spread share.

## Turned down

- **Explorer's internal interface for everything** (list, switch, rename, reorder). It would switch without passing
  the desktops between, but one Windows update would then break all of it.
- **Opening from a hot corner.** Not in the roadmap; `spread.open` can be bound to any shortcut or Bit.
- **Staying open while another desktop is shown.** A window belongs to one desktop, so Spread closes with it.

## Measured

Release build, `--show-taskbar`, Bar with the desktops and snap Bits only, Flip, Pop, Box and Puff off, 18 s idle:

| Run | Private memory | Processor |
| --- | --- | --- |
| `[spread]` and `[snap]` off | 58.1 MB | 0.000 % |
| both on | 58.9 MB | 0.004 % |

Win+Tab to Spread in front, with 7 windows: 93 ms, about 60 ms of which the test spent pressing the keys. Executable:
3.33 MB with Spread and Snap.

## Checked on the desktop

On a 3440×1440 screen at 100%, Windows build 26300, with a build that ran beside another Mochi and injected input:

- Win+Tab opened Spread with the keyboard; typing a title and Enter switched to that window; Escape, and Win+Tab again,
  closed it.
- `desktops.new` added and showed desktop 2, `desktops.switch 1` went back, `desktops.close` removed it again.
- With `move_windows`, dragging a window onto desktop 2 moved it there, Spread stayed open with the new list, and
  Ctrl+2 then showed that desktop with the window in front.

## Still to run

- The hand-over to Task View in an exclusive fullscreen game.
- Two screens with different scales. The looks are tested at 100, 150 and 200%.
- Moving windows on other Windows builds.
