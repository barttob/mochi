# 0011: Bits for the Blob: text fields, services that own their data, one undocumented interface

## Decision

- **State that must outlive a run lives in services, not Bits.** Bits stay pure. Reminders and clipboard history are
  kept by the Reminders and Clipboard services, which own their files in `%LOCALAPPDATA%\MochiShell`
  (`mochi_services::store`, written whole and atomically) and send the list as an event. Bits change them with named
  commands (`reminders.add …`, `clipboard.pin …`) that the controller routes to the running service.
- **Web fetches reuse the Output service.** Calendar links and lyrics are `Need::Output` with a URL, so fetching,
  intervals and stopping when off screen work as for Custom Bits. The JSON reader moved to `bits/json.rs` for both.
- **Text fields in the drawing kit.** `Node::Input` lays out a field; `WindowEvent::Char` (WM_CHAR, surrogate pairs
  joined) carries typing; `mochi_ui::controls` decides what a key or character does, for popovers and the Blob alike.
  A field never holds its own text: typing runs the Bit's change command with the whole new text, and the Bit passes
  it back, so a Bit stays the only owner of its state.
- **Time for Bits.** `LocalTime` gained its UTC offset and arithmetic (`epoch_seconds`, `plus_seconds`,
  `local_of_utc`, ISO text). Timers and the moving seek bar count from `Event::Time` and need per-second ticks only
  while something runs. Reminders are read from plain English by `mochi_core::when`.
- **Choosing the output device with `IPolicyConfig`.** Windows has no documented way to set the default audio
  device. The interface its own sound settings use (CLSID 870af99c-…, IID f8679f50-…) is declared slot by slot in
  `mochi_windows::audio`, called only with ids of active output devices, and its failures leave the shown default
  as it is.
- **`windows-core` as a direct dependency.** `#[implement]` (the device notification object) and `#[interface]`
  (`IPolicyConfig`) expand to `windows_core` paths. It is Microsoft's base crate of `windows`, already in the lock
  file, so this adds no code; the alternative was about 80 lines of hand-written COM vtables in unsafe code.

## What goes online

| Bit | When | What |
| --- | --- | --- |
| media | `lyrics = true` | artist, title, album and length, once per track, to lrclib.net |
| calendar | `links` set | a GET of each link, every `every` |

Nothing else; the clipboard and reminders never leave the PC.

## Measured

| Run | Memory | Processor | Size | Start |
| --- | --- | --- | --- | --- |
| `shell`, defaults (Bar, Blob with Media, Calendar, Timers, Clipboard) | 15.5 MB | 0.010 % | 1.21 MB | 398 ms |

## Checked on this machine

- Clipboard: two copies appeared newest first; with the Blob opened by Win+Alt+O, typing `cat` filtered the list
  with a caret in the field and Escape emptied it; clicking an entry put it back on the clipboard
  (`Get-Clipboard` read it), closed the Blob and returned focus.
- Calendar: typing `call Ana in 1 min` previewed "Today 18:22 · call Ana", Enter saved it to `reminders.txt`; a
  minute later it showed as an alert activity beside a running timer.
- Timers: `bit.timers.start 2m` showed `1:57` as an activity next to the playing song.
- Media: the output devices listed with the default filled; a click made another device the default and the Blob
  followed, and a second click restored it (also checked directly through `set_default` and a fresh read). The
  slider and time moved 3 s in 3 s; with `lyrics = true` the synced lines of the playing track showed.
- `mochi render` draws every new Bit at 100/150/200%; the open looks fit the Blob.

## Limits found

- **`mochi run blob.open` cannot take keyboard focus** from another program (Windows' foreground rules), so typing
  needs the shortcut or a click.
- **Devices:** switching the default can make apps pause (a browser did here). `IPolicyConfig` may change in a
  future Windows; then choosing fails and the list still shows the truth.
- **Clipboard:** text only; entries over about 0.5 MB are not recorded; the list shows 12 rows (the Blob does not
  scroll), search finds the rest.
- **Calendar:** English plain words; floating and `TZID` times read as local; UTC times use today's offset (an hour
  off across a daylight-saving change); repeat rules are a subset; reminder ids change between runs.
- **Timers** live only while Mochi runs; the Bar's and the Blob's copies count separately from the same clock.
- **Seek bar** may trail the player by up to a second after each media update.
- **Lyrics** come only for tracks lrclib knows by their title and artist; players that put the artist in the title
  often get none.

## Turned down

- **A store service shared by all Bits, written from Bits.** Bits would need a way to send effects other than
  commands; services owning their own data keep Bits pure with the command mechanism already there.
- **Fields that keep their own text in the surface.** Two copies of one Bit (Bar and Blob) would disagree, and a
  config reload would lose it.
- **Separate HTTP services for lyrics and calendars.** The Output service already fetches on a schedule and stops
  with its last user.
