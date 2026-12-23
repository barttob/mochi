# 0029: The default look, the home tab, and a Bar that stands in for the taskbar

## Decision

- **Nearly black surfaces, lit by the wallpaper.** `colour` is `wallpaper` by default. `Palette::toned` gives almost
  black (or, in Windows' light mode, almost white) surfaces and a clear, pale accent of the wallpaper's hue.
  `Theme::wash` carries two colours of the wallpaper (`dominants`), and `DrawOp::wash` draws them as light from two
  corners under what a panel shows. A dark wallpaper gives as much light as a bright one. `accent` works the same way with
  Windows' accent colour; the other colours stay plain.
- **The Blob stays black** (0027) and takes the light too, except a closed notch, which has to match the screen's edge.
- **Shape instead of outlines.** Borders are off, corners are 16 DIPs (round ends on the Bar), glass is tinted 84%,
  and a card without an outline gets a stronger fill.
- **A pill for each Bit** (`[bar.<name>] pills`). `joined` brings back one pill per zone, which is also what a `gap`
  of 0 gives, since pills that touch would look broken. `kuro` stays joined.
- **Home is a Bit and a tab.** The home Bit knows only the date and time. Other Bits offer cards through
  `Bit::glance`, and the Blob, which has them all, puts the cards under the greeting. So each card shows the very state
  its tab shows, and a tab switched off takes its card with it. A Bar cannot hold it: it would have no cards there.
- **A Blob opened without naming a tab opens the tab of the Bit it shows at rest**, home by default, and the last
  tab with `rest = "line"`.
- **The default Bar has what the hidden taskbar had:** launcher and tasks at the left; tray, system, status and clock at
  the right. Before, a new user had no running apps and no tray.
- **The Blob may be 620 DIPs tall** (0010 had 560), so that home fits with every card.

## Turned down

- **The date and time only in the Blob.** They show twice on the main screen, but while a song plays, and on
  every other screen, the Bar's clock is the only one.
- **Pings among the default tabs.** It makes Windows ask for access to notifications on the first start.
- **A picture of the wallpaper behind panels.** Glass already shows it, and two gradients cost nothing while idle.

## Measured

Release build, every option at its default, main screen 3440×1440 and a second one 1440×2560, both at 100%: 27.5 MB,
0.036 % of the processor, 3.41 MB program.

## Checked on the desktop

The Bar on both screens, home (also after another tab had been open), the calendar tab, quick settings, Pop, Box and
Flip, in Windows' dark mode on a dark wallpaper. Not checked there: light mode and other scales, which only the
rendered pictures and layout tests cover.
