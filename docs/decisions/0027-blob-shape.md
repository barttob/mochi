# 0027: The Blob's shape and motion: plain black, a notch with ears, measured springs

## Decision

The Blob should look and move like the island of [WinFloat](https://www.winfloat.com/), in both the pill and the notch
style. WinFloat's shape and motion were measured frame by frame in the films on that page; only sizes and timings were
taken over, no code or artwork.

- **Plain black without a border by default** (`[blob] surface = "black"`), whatever `[glaze]` says: `Theme::on_black`
  derives the text and accent colours again for black. `surface = "glaze"` gives back the shell's colour, glass and
  border, and `[glaze.blob]` still goes over either. This changes the look of every existing set-up.
- **A notch has ears**, the concave corners that join it to the screen edge. Each is a visual of its own beside the
  shape, clipped by a Direct2D path (`composition/ear.rs`) so it can hold glass too. Expressions keep both at the
  shape's sides while it springs, and shrink them with a shape lower than twice their size (a hidden Blob).
- **Corners:** a pill as low as the Bar has round ends, a notch as low as the Bar 10-DIP corners, and either one open
  24 DIPs.
- **An open Blob casts a shadow**, painted once and stretched as a nine-grid by an expression. Only when open: a
  window's region both clips drawing and takes clicks, so a shadow at rest would block a strip of the window under the
  Bar. A click on the shadow closes the Blob, as a click elsewhere does. Glass has none, since it would show through.
- **Springs of its own** (`Motion::BLOB`). Windows' spring `Period` turned out to be the inverse of the angular
  frequency, not the length of an oscillation: 56 ms peaks after about 270 ms.
- **What shows cross-fades.** Two surfaces take turns; the old one fades out in 100 ms and the new one in over 160 ms,
  40 ms later. The hidden one shrinks to a pixel once the shape has settled. Between tabs that went almost black for a
  moment, the row of tabs included, so there both fade at once, the old one slightly later (`Swap::Over`).
- **Only growing bounces**: an open Blob that gets smaller, as for a shorter tab, takes the closing spring.
- **The pointer widens a closed Blob** by 16 DIPs. Only the visible box counts as the pointer being on it, not the
  larger input region a shrinking shape keeps for a moment.
- **A Blob opened by hover waits 400 ms** for the pointer to come back before it closes. Opening by click stays the
  default, as in WinFloat.
- **The open Blob's header** has the tabs at the left as icons, the chosen one with its name on a grey chip, and the
  close button at the right.

## Turned down

- **`LayerVisual` with a `DropShadow`.** It would follow any outline, but casts its whole rectangle by default, and
  with its content as the source it drew the animated shape in the wrong place.
- **A second, click-through window for the shadow.** It would allow one at rest, at the price of keeping two windows
  together through every move, screen change and restacking.
- **The time at rest.** It is content, not shape: `rest = "clock"` shows it. Covers, their light and moving bars came
  with the media Bit, see [0028](0028-covers.md).

## Measured

On a 3440×1440 screen at 100%, by reading the screen back while the Blob moved:

| | WinFloat | Mochi |
| --- | --- | --- |
| Opening goes too far by | 2.7 % | 3.0 % |
| and is largest after | about 270 ms | about 265 ms |
| Closing has left after 50 ms | 59 % | 58 % |
| Closing goes too far by | nothing | nothing |

## Checked on the desktop

With injected input, beside another Mochi: the pill and the notch at rest, pointed at, opening, open and closing;
opening by click and by `blob.open`; a click beside the open Blob; `open_on_hover` with the pointer leaving; ears on
black and on glass; a notch on a bottom Bar; the hidden style with animations off, which leaves nothing behind when it
closes. Scales other than 100% are covered by geometry tests only.
