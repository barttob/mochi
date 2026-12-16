# 0012: Pocket: OLE drag and drop through the shell, references instead of copies

## Decision

- **Pocket is a Bit with a service.** The Pocket Bit draws the pockets and items as a Blob tab; the Pocket service
  owns them and keeps them in `%LOCALAPPDATA%\MochiShell\pocket.txt` (escaped `key<TAB>value` lines, written
  atomically). Every change is a named command (`pocket.add`, `pocket.mode`, `pocket.new`, …) that the controller
  routes to the service, like reminders and the clipboard (0011).
- **References, not copies.** A file or folder is kept by its path. Taking an item out, clearing or forgetting a
  pocket only forgets the path; a file that moved shows as missing. The one exception is something dropped or
  pasted as data rather than a file (a picture from a browser, a mail attachment): it is saved in
  `%LOCALAPPDATA%\MochiShell\pocket\` under a name not taken yet (`Picture.png`, `Picture (2).png`, created with
  `create_new`), marked `saved`, and that copy is deleted when its item is taken out. Nothing else is ever
  deleted, and nothing is ever written over.
- **Drops in: `RegisterDragDrop` on the Blob's window** while a tab's Bit says `takes_drops()`. The target only ever
  answers copy (or link), never move, so no source deletes what it dragged in. Dragging over the Blob opens the
  Pocket tab without taking focus; leaving without a drop closes it again. The data object is read during `Drop`,
  first match wins: `CF_HDROP` paths; a `UniformResourceLocatorW` link; virtual files (`FileGroupDescriptorW` +
  `FileContents`, up to 256 MB a drop); `PNG`, then `CF_DIBV5`/`CF_DIB` as a .bmp; then text, which becomes a link
  when it is one web address. Windows' drag image shows through `IDropTargetHelper`.
- **Drags out: Explorer's own data object.** Files become shell items (`SHParseDisplayName`,
  `SHCreateShellItemArrayFromIDLists`, `BHID_DataObject`) and `SHDoDragDrop` runs the drag, so Explorer gets every
  shell format and the drag image with thumbnails. The Copy / Move switch offers exactly `DROPEFFECT_COPY` or
  `DROPEFFECT_MOVE`; the target does the moving (Explorer asks before replacing). Explorer reports finished moves
  as "none", so after every drag the service checks which dragged files are gone, and only those leave the pocket.
  Text and links are offered as a copy and leave the pocket after a drop when the switch is on Move.
- **The drag runs with nothing borrowed.** `SHDoDragDrop` runs a message loop until the drop, during which the
  controller keeps handing the Blob events. A press on a `Node::draggable` button that moves 4 DIPs records the
  drag; the Blob starts it only after its window event is handled and its state is released, and refuses its own
  drops while it runs.
- **Keyboard and clipboard parity.** `Paste` reads the clipboard the way a drop is read; `pocket.copy` puts files on
  it as files with `Preferred DropEffect` (a cut when the switch is on Move), so Explorer pastes them, then
  `OleFlushClipboard` so the data outlives the call. Both run on the service thread with OLE set up for the call.
- **Bits may ask to be refreshed on open** (`refresh_on_open`): opening the Pocket tab or popover sends
  `bit.<id>.refresh`, and the service checks again which files exist. No file watching and no polling.

## Turned down

- **Copying every dropped file into Pocket's folder** (a real stash): doubles disk use, and a later move would leave
  the copy behind or need deleting the user's original. References keep the promise that Pocket deletes nothing.
- **Hand-written `IDataObject` and `IDropSource`**: Explorer's data object gives the right formats, drag images and
  optimised moves for free; a hand-written one would need all of them reproduced.
- **Watching folders of pocketed files** (`ReadDirectoryChangesW` per folder): one handle and thread per folder for
  a missing badge; a check when the tab opens and after every drag is enough.
- **Drags in the Bar's popovers**: the popover shows the same items with clicks, Paste and copy; dragging in and out
  is where the Blob is, as the project description puts it.

## Limits

- Outlook messages dragged as items (`.msg` as storage, not a stream) are not read; their attachments are.
- Moving with an app that copies and asks the source to delete (rather than moving itself) leaves the original where
  it was: Pocket will not delete it.
- Item ids last a run; the list of pockets and items lasts.

## Measured

| Run | Memory | Processor | Size | Start |
| --- | --- | --- | --- | --- |
| `shell`, defaults (Bar, Blob with Media, Calendar, Timers, Clipboard, Pocket) | 15.9 MB | 0.010 % | 1.28 MB | 710 ms |

The start time was taken with a game running beside it (see `docs/footprint.md`).

## Checked on the desktop

Main screen at 100%, defaults plus `style = "hidden"` for one run: files and a folder dragged from Explorer (one and
two at a time), text, a link and a PNG from a WinForms test window; copy out to an Explorer folder (original
stayed), move out (file moved, item left), text out into a text box (left the pocket with Move), Paste of a file
and of a link, `pocket.copy` pasted in Explorer (Explorer's own Replace or Skip dialog for the file already there),
a new pocket typed in the field, removing a saved copy (deleted) and a user's file (kept), forgetting a pocket, and
dropping onto the hidden Blob's edge strip.
