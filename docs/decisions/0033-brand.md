# 0033: The logo, the icon and Mochi's own fonts

## Decision

- **One character.** `assets/make.py` holds its curves and makes the logo for light and dark pages, the icon, and the
  outlines of `Mark::Mochi`, which Tune and setup show in the theme's colours.
- **Colours of the shell, not of the sketch:** near-black lines, a white face and the pale blue controls have
  (`#12131c`, `#ffffff`, `#82a5ff`), where the sketch had purple. The face is filled, so the icon reads on a dark taskbar
  where its lines do not.
- **24 pixels and less get a face of their own:** thicker lines and eyes only.
- **Fonts:** Fredoka Bold in the logo (as outlines, not embedded), Fredoka Medium for headings (`[glaze] heading_font`),
  Nunito Sans for everything else (`[glaze] font`).
- **They are inside mochi.exe** and given to DirectWrite from memory, so nothing is installed on the PC. Letters they
  lack come from Segoe UI Variable, and from Windows' usual choice where that lacks them too. If DirectWrite does not
  take them, Segoe UI Variable is used throughout.
- **Headings are marked** (`Text::heading`), not guessed from size: Fredoka's digits differ in width, so a running clock
  in it would shake.
- **`app/build.rs` writes the icon's resource file itself.** The format is a few headers, and it saves a dependency and
  the need for Windows' resource compiler.
- **The flavour `sakura` no longer sets a font** (0021), so that it keeps Mochi's.
- **The identity package's version goes up when its contents change** (1.0.1.0 with the picture), since an install keeps
  a package of the same version.

## Limits

- Fredoka lacks Cyrillic, Greek and many accented letters (`ą`, `ź`). A heading with a letter it lacks is in Nunito Sans
  as a whole, rather than in two fonts within a word.
- The identity package (0019) carries the picture, but nothing in Windows was seen to show it. Tried on build 26300 with
  the package signed, trusted and registered: Settings › Privacy & security › Notifications does not list Mochi, also
  without `AppListEntry="none"`, and Windows looks for the package's logo beside mochi.exe
  (`Assets\Mochi.png` in the install folder), where the installer puts none.
