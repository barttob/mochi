# 0037: Notes, capture, wallpapers and mirror Bits

## Decision

- **Four Bits, none on by default.** `notes`, `capture`, `wallpapers` and `mirror` work on a Bar and as tabs of the Blob.
  None has a card on the home tab, which is as tall as the Blob allows once every other tab is on.
- **Notes are the user's own files.** One `.md` or `.txt` file each, in a folder of Mochi's or one the user names, such as
  an Obsidian vault. The Bit writes new notes, reads them and adds lines; real editing happens in the user's editor.
  Nothing is overwritten: a new note takes a free name, a line is appended, and only to UTF-8 files, and a removed note
  goes to the Recycle Bin. The folder is read when the Bit opens instead of being watched.
- **Mochi takes pictures of a window and a screen itself** (GDI `BitBlt`), at once and without any window of its own.
  Choosing a region and recording are left to Windows' snipping tool, by pressing Win+Shift+S and Win+Shift+R. It does
  both well, and writes to the same Screenshots folder, where the Bit finds its pictures.
- **Wallpapers go through `IDesktopWallpaper`**, one picture for every screen. When the wallpaper last changed is kept on
  disk, so `every = "24h"` holds on a PC that is off at night. Small pictures are read a page at a time, and only once
  the Bit has been opened.
- **The camera is on exactly while the mirror is open.** Needs used to last as long as a Bit was on screen; `Bit::open_needs`
  adds those of the open look only, and both surfaces ask for needs again when one opens or closes. Frames are news, not
  state: no surface keeps one, and the Bit drops its last when it opens again.
- **The Mirror service is not joined when it stops.** A camera takes a second to start or stop and the interface thread
  never waits, so its thread is told to stop and lets go of the camera by itself. The next one waits its turn.
- **The camera through `Windows.Media.Capture`**, shared with other programs, not Media Foundation: WinRT loads it when
  it is first used, while Media Foundation's libraries would load with every start of Mochi.
- **AI was done earlier**, as usage readings ([0022](0022-ai.md)).

## Limits

- Commands work only while their Bit is on screen. A Bar hidden behind a fullscreen app takes `capture.*` with it; use
  Windows' own shortcuts there.
- `BitBlt` copies what the desktop shows: windows over the captured one are in the picture, protected video is black, and
  HDR screens lose their brightest parts.
- Notes in folders inside the notes folder are not listed. Only the 200 changed last are.
- A slideshow set in Windows ends when Mochi sets a wallpaper.
- Checked by tests: the screen copied and saved as PNG, notes and wallpapers on real folders, camera frames converted from
  Windows' bitmaps. **Not checked: a real camera** (the test machine has none), and other people's snipping tool settings.

## Turned down

- **A text editor in the Blob.** Mochi's fields hold one line; an editor worth using is a project of its own, and
  everybody has one.
- **`Windows.Graphics.Capture`** for screenshots: it draws a border around what it captures and needs a session for each.
- **Wallpapers from the internet.** It would need a source, a licence and a line in [privacy.md](../privacy.md).
