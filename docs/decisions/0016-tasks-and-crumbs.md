# 0016: Tasks and Crumbs: posing as the taskbar, passing everything on to Explorer

## Decision

- **Mochi receives what apps send the taskbar by posing as it** (`mochi_windows::taskband`). A hidden, topmost
  window of class `Shell_TrayWnd` sits above Explorer's in Z order, so `FindWindow("Shell_TrayWnd")` returns it.
  - It receives notification icons (`Shell_NotifyIcon`, `WM_COPYDATA`) and `ITaskbarList3` button updates, through
    the `TaskbandHWND` property pointing at a child window of its own.
  - It forwards every message to Explorer's taskbar, so Windows' tray and taskbar stay complete and nothing is lost
    when Mochi stops.
  - It raises itself again after `TaskbarCreated`, after a change of the window in front or of the order of top
    windows (`EVENT_OBJECT_REORDER` of the desktop), and once a second while Explorer's taskbar exists.
  - It asks apps for their icons with `TaskbarCreated` when it is made and when a holder joins later. Icons that still
    are only Explorer's are read from the toolbars of the classic tray (`classic_tray`), where a taskbar has them
    (ExplorerPatcher's does): at once, after 20 s and 60 s, and half a second after Mochi's window had to be raised.
    Without those toolbars, apps are asked again after 20 s and 60 s, as those still starting at sign-in miss the
    first time.
  - The Bars' own `SHAppBarMessage` calls reach it too. Windows puts their rectangle in memory shared with the taskbar's
    process, which is then Mochi itself, so Explorer would get a pointer it cannot read, answer that all is well and keep
    no space. Those calls get a block of Explorer's own, and its answer is copied back (`own_app_bar`).
  - One window serves the whole process: the Tasks service (progress, badges) and the Tray service (icons) share it.
    The last one to drop it destroys it and broadcasts `TaskbarCreated`, so apps give their icons back to Explorer.
- **Tasks** (`services/tasks/`, `bits/tasks/`):
  - **Windows:** a shell hook window (`RegisterShellHookWindow`) and WinEvents for cloaking and minimising feed a
    board of windows grouped by app. An app is identified by its AppUserModelID (from the window's property store,
    its package, or its process), else by its exe path.
  - **Pins:** read from Windows' own pinned shortcuts on first run, then kept in
    `%LOCALAPPDATA%\MochiShell\tasks.txt`.
  - **Win+1 … Win+0:** taken by the existing keyboard hook (`KeyPolicy`); they start or bring forward the nth app.
  - **Jump lists** (`mochi_windows::jumplist`) are read from Windows' own files: the documented
    `IApplicationDocumentLists` for recent and frequent items; the `.customDestinations-ms` framing and the
    `DestList` stream of `.automaticDestinations-ms` for custom categories and pins.
- **Crumbs** (`services/tray/`, `bits/tray/`): icons keep the rule the user gave them (on the Bar, on the Bar for a
  minute after they change, or in Crumbs), and their order, in `%LOCALAPPDATA%\MochiShell`. Clicks are posted to
  the icon's window with the message and version it registered. `tray.windows` hands the tray back to Explorer (and
  shows Windows' taskbar if Mochi hid it); the Bar then has a single "Windows tray" item that takes it back.
- **The Bar learned items:** a Bit's look can hold `Item`s with a key, which get hover, left, right and middle
  clicks, drag to reorder (along the Bar, past 6 DIPs, with the mouse captured), the keyboard ring, and peeks.
  Peeks are never-focused windows beside the item that hold DWM live previews (0006). Bits return what an item
  click does (`item_click`), its popover look (`item_look`) and where it moved (`item_moved`); they stay pure.
- **App icons come from the item's own `IExtractIconW`** (through `SHBindToParent` and `GetUIObjectOf`), not from
  `SHGetFileInfo`, which draws the shortcut arrow onto pinned shortcuts.

## Turned down

- **Hooking into Explorer** (DLL injection, as ExplorerPatcher and others do): breaks with Windows updates, and
  Mochi would crash with Explorer.
- **Reading Explorer's tray** instead of posing as the taskbar, through UI Automation or `TB_GETBUTTON` on its
  toolbar: Windows 11's tray is XAML, gives no icon handles, and cannot post the app's own callback message. The
  classic tray's toolbars are read only for icons missed.
- **Replacing Explorer as the shell** (the `Shell` registry value): too much to rebuild (desktop, file dialogs'
  hosts), and no way back without a sign-out.
- **Store apps' badges** through `BadgeNotification`: needs package identity (see Pings), so for now only
  `ITaskbarList3` overlays and progress are shown.

## Limits

- Messages apps send while Explorer's taskbar is briefly first in Z order (right after it is raised, until Mochi's
  window is) reach only Explorer; without a classic tray to read, a later change of the icon recovers it.
- Without a classic tray to read, apps that do not add their icons again on `TaskbarCreated` (NVIDIA's, Focusrite's,
  Proton VPN's, Windows' Bluetooth icon) are missing until they change their icon. Mochi refuses
  that change, as Windows refuses one for an icon it does not have, so the app adds the icon again with its callback
  message and version; without those, clicks reached nothing. Explorer's own volume icon changes without ever adding
  itself again, so it does not answer clicks.
- Apps running as administrator may ignore posted clicks (UIPI); none was tested.
- Icon position queries return Explorer's rectangles. When Explorer does not show the icon (its taskbar is hidden),
  Mochi answers with the pointer's place at the icon's last click or hover; RustDesk and other apps built on the
  `tray-icon` crate open no menu without an answer. Apps that read the taskbar's rectangle get Mochi's
  zero-size window.
- Some apps' jump lists are empty: Visual Studio Code's showed nothing. An AppUserModelID set on one window only
  cannot be matched to its jump list file.
- Jump list group names ("Tasks", "Pinned", "Recent", "Frequent") are English; Windows' own strings have
  undocumented resource ids.
- App names come from the exe's file description, which is sometimes odd ("Microsoft.CmdPal.UI", "TetrisR Effect").
- Not seen live: overlay badges (no running app set one) and tray clicks on Mochi's Bar (TrayPlatform's check
  posted a right click to Steam, which opened its menu). Both are covered by tests of their message parsing only.

## Measured

| Run | Memory | Processor | Size | Start |
| --- | --- | --- | --- | --- |
| `shell`, Tasks on the left, Crumbs on the right, with the defaults | 18.1 MB | 0.042 % | 1.81 MB | 461 ms |

## Checked on the desktop

Main screen at 100 %, with `left = ["tasks"]` and `right = ["tray", "system", "clock", "power"]`:
- **Tasks:**
  - The list matched Windows' taskbar: four pins imported, then the running apps.
  - Resting on Visual Studio Code showed a live preview.
  - Right click on File Explorer listed its pinned and frequent folders, with icons. The icons of pinned shortcuts
    had a shortcut arrow; fixed, see above.
  - A window flashing turned its app's tint on.
  - Win+1 brought File Explorer forward.
  - A test window reporting progress showed the bar on Mochi's button (normal, then warning-coloured on error) and,
    passed on, on Windows' taskbar.
  - Dragging Visual Studio Code before Steam showed the marker and moved it; dragging it back restored the order.
- **Crumbs:**
  - It listed the 12 icons Windows' tray had.
  - Pinning Steam put its icon on the Bar; "In Crumbs" took it away again.
  - The chevron opened and closed Crumbs.
- **Explorer restarted** (`Stop-Process explorer`) while Mochi ran: Explorer came back with its taskbar and desktop,
  and Crumbs had all 12 icons again.
- **The way back:** `tray.windows` left the "Windows tray" item on the Bar and every icon in Windows' tray or its
  overflow; clicking the item took the icons back at once.
