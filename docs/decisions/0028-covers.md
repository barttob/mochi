# 0028: Covers: pictures from the media session, their light behind the player, bars Windows moves

## Decision

- **The cover comes from Windows' media session**, where the player puts it. The Media service reads it on its own
  thread, once per track: sessions report their position every few seconds, and only their "properties changed" news
  can bring another cover. Opening and reading it each give up after 2 s, and files over 16 MB are left out.
- **A `Picture`** (`mochi_core::events`) is a 128-pixel square cut from the middle, enough for 64 DIPs at 200%, behind
  an `Arc`. Two are equal when their pixels are, so a player that reports the same cover again changes nothing.
- **Its colour** is that of its vivid pixels where they make up at least 4%, else of all of them. Most covers are
  largely skin, paper or shadow, whose average is a grey.
- **The light** (`Node::Glow`) is a radial gradient in that colour behind the open look. Layout puts it under
  everything else, dims it on dark surfaces and pales it on light ones, so the words on it stay readable. The Blob's
  shape clips it; a popover, whose panel clips nothing, has it kept inside its rounded corners.
- **The play button and the timeline** take that colour as their accent (`Node::Accented`), in the media tab and on
  Home's card, made lighter or darker where it could not be read. Without a cover they keep the theme's accent.
- **The bars** (`Node::Bars`) are five small visuals on the painted surface, each with a looping animation Windows runs.
  A redraw that leaves them as they were does not touch them, so they do not start over every second. A picture out
  of sight is shrunk to a pixel, which takes its bars away.
- **They do not follow the sound.** That would mean reading a level meter and drawing 30 times a second, which the
  budget for an idle shell rules out. `[bit.media] bars = false` leaves them out; so do paused music and animations
  switched off, which show them still.

## Turned down

- **The blurred cover itself as the background.** It would need an effect over the whole panel for little more than the
  gradient gives.
- **Looking covers up online** when a player gives none. Nothing goes online that was not asked for.

## Measured

Release build, a video playing in a browser, 14 s:

| Run | Mochi | Windows' compositor (dwm.exe) |
| --- | --- | --- |
| `bars = false` | 0.000 % | 7.8 % of one core |
| `bars = true` | 0.000 % | 11.2 % of one core |

The compositor's share covers everything on both screens, the video included, so the difference is a rough figure.

## Checked on the desktop

With a video in a browser: its cover on the closed Blob with moving bars, the open Blob
with cover, light and bars, the same in a popover on a glass Bar, and another cover after another video was started.
Not checked: other players, and screens at other scales.
