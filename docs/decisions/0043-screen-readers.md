# 0043: Screen readers are answered from a scene each surface gives

Status: Accepted

Mochi draws everything itself, so to a screen reader its windows were empty. Labels were on every control for this from the
start (`Hit::label`), but nobody could ask for them.

The design is Mochi Files' (its decision 0006), which had it first and has it tested; this puts it into the shared crates.

## Decision

- **A scene is the window in words** (`mochi_ui::aloud`): a list of nodes with a role, a name, a place and what can be done
  with them. Pure, made whole each time, tested without Windows.
- **A laid-out look becomes one by itself** (`Scene::add`): its hits with their labels, and the texts between them in the
  order they are read. So Bits need nothing but the labels they had, plus `Node::Button { on }` for a button that is on or
  chosen, which a fill alone does not say. Flip, Spread, Pop, Box and Tune's drop-down lists draw their own and have an
  `aloud.rs` or a `scene` of their own beside their view.
- **`Window::tell` hands the scene to UI Automation** after each paint, and only once a reader has asked. Windows asks on threads
  of its own and is answered from the last scene (`mochi_windows::reader`): a reader never waits for the interface thread,
  nor the other way round.
- **What a reader wants comes back as an event** (`WindowEvent::Reader`, `Window::take_act`) and does what a click or Enter
  does.
- **Ids stand for things, not places**: for the command a control runs, the window a tile shows. A switch keeps its id when
  pressing it turns its command round, and now keeps the keyboard too.
- **What changed is found by comparing two scenes.** The name of a thing is told only while the keyboard is on it, so clocks and
  meters stay quiet.
- **Pop says what Enter would run** ("Calculator, app, 1 of 33") as a notification, since the keyboard stays in the text. So do
  Puff's pop-ups, `blob.peek` and Tune's footer, which take no focus. The Blob's other peeks are not read: most are
  notifications, which Windows reads already.

## Checked

With clients of UI Automation, which is what readers are, on Windows build 26300: Tune on the desktop, all else in the
shell run on an invisible desktop of its own beside the one in use. The Bar, the Panel, System and Tray popovers, the
Blob closed and on four tabs, Flip, Spread, Pop with 33 results and Box with all apps were walked in 48 ms at most. Pressing,
typing and moving the keyboard from the client worked in Tune, the Bar, the Blob, Flip and Box, and an event listener
heard the focus of each and Pop's and the Blob's notifications.

**Not tried: a screen reader.** Nobody has listened with Narrator or NVDA. On the invisible desktop Windows gives no
window the focus, so there the check that a window is active was left out. Puff was not heard, nor other scales tried.

## Limits

- A text field is read as a whole, not letter by letter with the caret (`TextPattern`).
- Previews beside Tasks' buttons, tooltips, and choosing a part of the screen for `capture.text` are not read.
- A Mod says which of its buttons are filled only by their labels: protocol 1 does not tell what a fill means.
- Once somebody has asked, a scene is made after every paint until the window closes.

## Turned down

- **AccessKit**: a dependency for what is one file, and the scenes would still have to be made.
- **Answering from the surfaces on the interface thread**: thousands of questions would hold up every surface.
