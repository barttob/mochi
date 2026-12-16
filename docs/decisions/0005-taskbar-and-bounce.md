# 0005: Hiding the taskbar, and Bounce

## Decision

`app/src/taskbar_guard.rs` hides the taskbar in this order:

1. Restore anything a dead Mochi left behind in `%LOCALAPPDATA%\MochiShell\taskbar.state`. If the process that wrote it
   (same id and start time) is still running, refuse to start.
2. Start Bounce (`mochi bounce --watch <pid>`, the same exe) detached, out of the job if allowed, and wait until
   it says it holds a handle on this process.
3. Write the original auto-hide setting and the owner to `taskbar.state` (written to a temporary file, then renamed).
4. Turn auto-hide on (gives the reserved screen space back to other windows), then `SW_HIDE` every
   `Shell_TrayWnd` and `Shell_SecondaryTrayWnd`.
5. Keep it hidden: an out-of-context WinEvent hook on Explorer hides any taskbar Explorer shows again, and the
   `TaskbarCreated` broadcast re-hides it and re-hooks after Explorer restarts.

On a clean exit, Mochi restores the setting, shows the taskbar, deletes the file and stops Bounce. When Mochi dies,
Bounce wakes from `WaitForSingleObject`, finds the file still owned by that process, restores it, and logs to
`%LOCALAPPDATA%\MochiShell\bounce.log`. Mochi never ends, restarts or replaces Explorer.

## Results

`mochi crash-test --runs 20` (release build), alternating `TerminateProcess` from outside and a panic on the
interface thread (abort, `0xc0000409`):

- **20/20** crashes: taskbar shown again with the original auto-hide setting and the state file gone.
- Back 90–272 ms after the crashed process ended.
- Clean exit (`mochi --hide-taskbar --exit-after-ms 1500`): restored by Mochi itself; Bounce logged nothing and
  no Mochi process was left running.

## Limits found

- Starting with `--hide-taskbar` took 663 ms to the first frame instead of about 30 ms: starting Bounce and
  changing the appbar state are slow. Hide the taskbar after the Bar is on screen, not before.
- Auto-hide is a stored Explorer setting. Without the state file and Bounce, a crash would leave it on for good;
  never change it any other way.
- Not tried: Explorer restarting while hidden, sign-out, sleep, docking and remote desktop. Phase 4's safety list
  covers them.
- If both Mochi and Bounce are killed, the taskbar stays hidden until the next Mochi start restores it, or the user
  runs `mochi taskbar restore`.

## Turned down

- `SW_HIDE` alone: the hidden taskbar still reserves its screen space, so maximised windows stop short of the edge.
- Ending or replacing Explorer: breaks the desktop, file windows and much of the system tray.
- Bounce as a thread of the main process: dies with it.
