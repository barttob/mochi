# 0009: How the Bar, Bits and services fit together

## Decision

```
services (threads) ──Event──▶ channel ─┐
config watch, command pipe ─▶ channel ─┤  wake
                                        ▼
                    controller window (app/src/roles/shell.rs) ──▶ Host (surfaces/bar) ──▶ Bits (pure)
                            ▲                                          │
                            └──────────── Outgoing (actions) ◀─────────┘
```

- **One interface thread.** It owns the controller window, the Bar host, every Bar window and every Bit. Anything
  that can block runs elsewhere: services, the config watch, the command pipe, the wallpaper's colour. Those report
  through one channel and wake the controller with a posted message.
- **Bits are pure** (`bits/`): they take `Event`s and return `Node` trees and `Action`s. They declare `Need`s; after
  every round of events the controller compares the needs of all visible Bars with the running services, and
  `Services::reconcile` starts and stops them. A service runs while at least one visible Bit needs it. A hidden Bar
  (fullscreen app) needs nothing, so polling services such as System stop.
- **The Host never calls the app.** Clicks and keys turn into `Outgoing` items, which the controller collects after
  being woken. Window events that arrive while the Host is busy (a window call inside it sent one synchronously)
  are queued and handled afterwards, so no handler is re-entered.
- **Drawing kit:** `mochi-ui` lays a `Node` out into `DrawOp`s and hit regions in DIPs, with no platform code.
  `mochi-windows::paint` draws them with Direct2D and DirectWrite onto composition surfaces, or into PNG files for
  `mochi render` and the visual tests. Pills and popovers are composition panels (blurred host backdrop plus tint,
  or solid) under one painted surface per window.
- **Fullscreen apps:** a Bar hides while one covers its screen. Explorer's `ABN_FULLSCREENAPP` was used at first, but
  it can stay away altogether (seen on the desktop: no app bar heard anything), so `mochi_windows::fullscreen` follows
  the window in front and the covering ones through WinEvents, without polling. A screen stays covered while an app on
  another screen is used, or a dialog of the fullscreen app or one of Mochi's own windows is in front. Chromium takes a
  pixel off its fullscreen window behind such a dialog, so there one may be missing. Twice in some 60 tries with Edge
  the Bar stayed on top for a whole session of a new window, for a reason not found; the shell therefore looks again
  each time it wakes for something else.
- **App bars:** every Bar registers with `SHAppBarMessage`. A reserving Bar takes its strip after the Windows
  taskbar's, so the two stack. A floating Bar with a transparent rail sets its window region to its pills, so clicks between pills reach
  the windows below. This is phase 0's open point (0002) solved for the Bar.
  A restarted Explorer knows no Bars, so for 30 s after a start, a change of settings and `TaskbarCreated`, the shell
  looks every 2 s whether the work area leaves the strips free, and makes the Bars again when it does not.
- **Commands:** every action has a name (`mochi commands`). A click, a `[keys]` shortcut (RegisterHotKey) and
  `mochi run` over the local pipe all lead to the same code.
- **Single instance:** the command pipe is created with `FILE_FLAG_FIRST_PIPE_INSTANCE`, so a second shell refuses
  to start.

## Measured

Release build, default settings (five Bits, a Bar on each of two screens), 30 s idle:

| Measure | Value | Budget |
| --- | --- | --- |
| Memory (private working set) | 14.6–15.6 MB | 45 MB |
| Processor | 0.010–0.047% | 0.1% |
| Program size | 0.94 MB | 10 MB |
| Start to first frame | 353–365 ms | none |

## Checked on this machine

- Top, bottom and right Bars; glass rail with margin; reserving below the Windows taskbar on the same edge.
- A broken mochi.toml shows the warning pill with defaults; fixing it applies live (edge, rail, a custom Bit).
- Popovers from `mochi run bit.clock.open`, calendar navigation, the media popover.
- Win+Alt+Z, arrows, Enter, Down and Escape: focus ring, power popover, focus returns to the Bar.
- A tooltip on hover; the wallpaper colour scheme; the Bar hiding behind a fullscreen window and returning.
- Every Bit rendered to PNG at 100%, 150% and 200% (`mochi render`, `app/src/roles/render.rs` tests).

## Limits found

- Start takes about 360 ms, mostly registering and positioning app bars, which Explorer handles synchronously.
  With the Bar on one screen it takes about 225 ms.
- Firefox-family browsers name their media session with a hash; Mochi shows no app name for them.
- Both screens here are 100%. Mixed-scale screens and screens being added or removed run the same code as a
  rebuild after `WM_DISPLAYCHANGE`, but were not tried on hardware.
- The power actions (lock, sleep, hibernate, restart, shut down, sign out) were not triggered on this machine.
- AM/PM in clock formats is English (`AM`/`PM`); the locale's own designators are not read yet.

## Turned down

- Bits drawing themselves: every Bit would need Windows code and could not be tested or rendered to images.
- One thread per Bar: Bars share Bits' data and the compositor, and one thread keeps every redraw ordered.
- Polling for the window in front, media and power: all three have events; only processor, memory and network
  use are polled, and only while shown.
