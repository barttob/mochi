# 0006: Live previews through DWM thumbnails

## Decision

Previews (`mochi-windows/src/thumbnails.rs`) are DWM thumbnails: `DwmRegisterThumbnail` links a source window to a
rectangle in a Mochi window, and DWM draws it. Mochi holds no pixels. Windows to preview are listed as Alt+Tab
lists them (`toplevel::app_windows`: visible, unowned, not tool windows, not cloaked). Layout is pure code in
`mochi-ui/src/grid.rs`: an even grid with the column count that gives the largest preview, each preview fitted to
its cell without stretching.

## Results

`mochi previews --spawn 10 --seconds 6` (ten plain windows of its own) and `mochi previews --seconds 3` (the six
application windows that were open):

| Measure | 10 dummy windows | 6 real windows |
| --- | --- | --- |
| Register and place all | 1.2 ms | 0.5 ms |
| On screen (next composed frame) | 10.7 ms | 2.1 ms |
| Mochi private bytes | +0.00 MB | +0.00 MB |
| Mochi working set | +0.05 MB | +0.06 MB |
| Mochi GDI / USER objects | unchanged | unchanged |
| Mochi processor while shown | 0.000% over 6 s | 0.025% over 3 s |

Previews of an elevated window work too (0004).

## Limits found

- The cost lands in `dwm.exe`, whose memory a medium-integrity process cannot read. Compare `dwm.exe` in Task
  Manager with and without previews before relying on "almost free".
- Minimised windows have no current content to show.
- Thumbnails draw in a window's client area, above any composition content of that window, so a Flip with blurred
  glass behind previews has to place the thumbnails in that window and the glass underneath them.

## Turned down

- `PrintWindow` or `BitBlt` copies: memory per preview and redrawing on a timer.
- `Windows.Graphics.Capture`: meant for recording; shows a capture border and costs a capture session per window.
