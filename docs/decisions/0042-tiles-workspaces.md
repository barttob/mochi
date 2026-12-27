# 0042: Windows on hidden workspaces of Mochi Tiles

Status: Accepted

Mochi Tiles, the tiling window manager beside Mochi, hides the windows of every workspace that is not shown. To Mochi they
looked like windows that are gone: Flip, Spread and the taskbar leave out what is cloaked or not visible.

## Decision

- **Tiles marks each window it hides** with the window property `MochiTiles.Workspace`, whose value is a global atom with
  the workspace's name. Mochi reads it where it already looks at each window, so it asks nobody and waits for nothing, and
  without Tiles there is nothing to read.
- **A mark counts only while the window is cloaked or not visible.** One left on a window in sight means nothing.
- **Flip, Spread and the taskbar list marked windows**; Flip and Spread name the workspace. Snap leaves them alone, both when
  it saves a set of windows and when it puts one back: their places are Tiles' business.
- **Pop finds them too**, with the workspace in the second line.
- **The Workspaces Bit asks Tiles for `state`** on the same pipe, from its service's thread. When to ask, it hears from Tiles'
  `status.json`, which is written whenever a workspace changes and emptied when Tiles ends, also after a crash. The text in
  that file is for the custom Bit people had before; the answer has names, screens and programs of their own.
- **`tiles.run <command>` has Tiles do one of its commands**, checked by Tiles and not here, so new ones need no new Mochi.
  Nobody waits for the answer: a refusal is in the log only.
- **Switching to one asks Tiles**, which knows how it hid the window: `run window.focus <id>` on the pipe
  `\\.\pipe\MochiTiles-<session>`, answered with `ok` or `error: <reason>` as on Mochi's own (0036). A short-lived thread
  waits for the answer, at most half a second. Before asking, Mochi allows other programs to choose the window in front.
- **Without an answer Mochi shows the window and brings it to the front itself**, and logs why, so a Tiles that crashed
  keeps no window from its user. A cloaked window stays cloaked: only Tiles can undo that.
- **Both sides are one module**, `mochi_windows::tiles`, which Tiles has through the shared crates.

## What Mochi Tiles has to do

1. `tiles::mark(id, name)` before hiding a window, `tiles::unmark(id)` after showing it. The other way round the taskbar
   button goes and comes back.
2. Mark only windows of the virtual desktop shown, and take the marks off when another is. Those of other desktops are
   found through Windows.
3. `unmark` every window when it quits, and have its watching process do so when it dies.
4. Serve `tiles::pipe_name()` with `PipeServer::start_at` and answer `run window.focus <id>`: show the workspace, unmark the
   window, bring it to the front with `toplevel::force_to_front`. Not with `tiles::switch_to`, which asks Tiles.

## Turned down

- **Asking Tiles for its hidden windows at each Alt+Tab.** A hung Tiles would hold up Flip, and the taskbar would need a
  second channel to hear of changes. Hiding and showing are heard already.
- **Bringing the hidden window to the front and letting Tiles notice.** Windows does that for cloaked windows only, and
  keys typed meanwhile go to a window nobody sees.

## Limits

- A program that hides its own window (to the tray) while its workspace is hidden stays listed until Tiles takes the
  mark off.
- The Workspaces Bit says what is on a workspace as it was when the pointer came to rest on it.
- A preview of a window that is hidden rather than cloaked may be empty. Cloaked ones have one.
