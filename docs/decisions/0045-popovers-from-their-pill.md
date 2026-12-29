# 0045: Popovers grow out of their pill

Status: accepted, amends 0009

A popover slid a few pixels and faded in, so nothing said which pill it belonged to, and it jumped when its content
changed size. The Blob already grew; the Bar's popovers now do the same, with the Blob's own `Morph` and spring.

- **The panel springs from the pill (or item) to its place** on every edge of the screen, and between sizes later, as
  when Quick settings shows a page. Its content fades in on the way.
- **The window is larger than the panel** (`geometry::popover_frame`): it holds the pill, every size the popover can
  take and room for the spring, so only the panel in it moves and Windows animates it alone. Its region covers the way
  while the panel moves and only the panel 420 ms after, so clicks beside it reach what is there. A click beside the
  panel while it still moves closes it.
- **Live previews show once the panel is in its place.** Windows draws them over everything and would not move them
  along. `Previews::sync_within` cuts them at the panel's edge, which the window's edge did before.
- **Closing shrinks the panel back into its pill** (180 ms). A window that shrinks first would keep the keyboard from
  the app before it, so the popover's window goes at once, as before, and its picture moves to a click-through one
  that never takes the keyboard (`Popover::leave`, `Morph::move_to`). When its Bar goes too, the panel is gone at once.
- **Peeks stay as they were**: they follow the pointer, and movement there would be in the way.
- With `glaze.motion` or Windows' animations off, the panel is in its place at once.

## Checked

On the desktop at 100%, with a small test Bar and sample data, frame by frame: opening on the top and bottom edges, the
left edge without motion, changing to a smaller page, clicks inside and beside the panel. In 0.2.2 itself: seven live
previews, which show once the panel is in its place and are cut at its edges while it scrolls. Not checked: other
scales, and dragging over it.
