# 0046: Flavours have an accent and a glow of their own

Status: accepted, amends 0021

Four of the five flavours looked like one flat colour. A hex `colour` was both the panels and the controls, and the
controls were then moved away from it until they could be read: pale green on green, brown on yellow. Such a surface
had no light on it either, while Mochi's own look had both.

- **`[glaze] accent`** is the colour of switches, sliders and whatever is chosen, `auto` as before. It is still made
  lighter or darker where it could not be read (`Palette::with_accent`).
- **`[glaze] glow`** is the light on panels (`Theme::wash`): `auto` as before, `none`, or a colour.
- **Flavours keep panels nearly black or nearly white** and put their colour in the accent and the glow: Matcha fresh
  green, Sakura deep rose on warm white, Kuro vermilion on black with thin outlines and no glow, Yuzu bright yellow on
  dark brown. A test keeps each accent readable as it is written.
- **Yuzu is dark now.** Yellow cannot be read on a light panel, and darkened it is brown.
- **Previews stand on a wallpaper that goes with the flavour's colours.** The user's own wallpaper stays behind looks
  that follow it. Tune gets its colours from the shell's own theme function, for previews and window alike.

Whoever uses one of the four sees it change with the update; `[glaze]` settings of their own still win.

## Turned down

- **Making an accent out of `colour` by itself.** One colour cannot say what should stand out from it.
- **Changing the user's wallpaper with the flavour.** It is theirs.

## Checked

In rendered pictures: Quick settings, notifications and media in all five, and Tune's pages. Not yet on the desktop,
where glass lets the real wallpaper through.
