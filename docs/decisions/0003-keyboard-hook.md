# 0003: Low-level keyboard hook on its own thread

## Decision

- `WH_KEYBOARD_LL` installed by a dedicated thread with its own message loop
  (`mochi-windows/src/keyboard.rs`). The callback only feeds `mochi_core::keys::KeyMachine`, sends any shortcut
  through a channel, wakes the interface thread with a posted message, and returns.
- Keys are passed on as they arrive. Only the final release of a caught shortcut is swallowed and replayed after an
  unassigned masking key (VK `0xE8`), so Windows does not see Win or Alt tapped alone. Win+E, Win+Shift+S, Alt+F4
  and every other combination reach Windows untouched; this is unit-tested in `mochi-core/src/keys.rs`.
- Input Mochi injects carries a marker in `dwExtraInfo`, and the hook ignores it.
- Recovery: the hook thread installs a fresh hook and then removes the old one (no gap) after any callback that
  arrived or finished more than 300 ms late, when its 5 s timer fires late, and every 30 s regardless.
- The shell catches Alt+Tab for Flip (0023), which can hand an Alt+Tab under way back to Windows' switcher
  (`KeyboardHook::hand_over`). Win alone is caught only by `mochi keys` and `mochi elevated --watch-seconds`.

## Results

`mochi keys --self-test` injects F24 presses, stalls the callback once, and checks recovery:

| Stall | Before stall | Sent during stall | Reinstalled | Old hook | After reinstall |
| --- | --- | --- | --- | --- | --- |
| 2.5 s | 10/10 | 8/10, all late (~1 s) | after 2.8 s, "late" | still registered | 10/10 |
| 8 s | 10/10 | 0/10 | after 8.0 s, "late" | still registered | 10/10 |

- Injected Win tap with the shell running: caught as `WinTap`, the Blob opened, and Start did not open.
- Injected Alt+Tab, Tab, release with `mochi keys`: caught as two `AltTab` and one `AltTabCommit`; the foreground
  window did not change, so Windows' switcher did nothing.

## Limits found

- While the hook thread is blocked, the whole system's keyboard input waits: `SendInput` calls blocked about
  300 ms per key event (10 events took 3.4 s during the 8 s stall), and those keys never reached the hook. Nothing
  slow may ever run on the hook thread.
- On this Windows build the hook was not unregistered after either stall (removing the old hook still succeeded);
  Windows skipped it per event instead. Reinstalling anyway costs nothing, so the recovery stays.
- Keys typed while a more trusted window is in front do not reach the hook (0004).
- Not tried with a person typing: holding Win for a long time, Win with mouse clicks (Win+drag), and games.
  The roadmap's phase 5 test (a week without a missed Alt+Tab) covers these.

## Turned down

- `RegisterHotKey`: cannot register Win alone or Alt+Tab.
- Swallowing Win on press and replaying it if another key follows: breaks every Win+key shortcut when replay
  timing is off, and needs more injected input than masking only the release.
- Detecting removal through `GetLastInputInfo`: mouse movement changes it too, so it cannot tell a dead keyboard
  hook from a moving mouse.
