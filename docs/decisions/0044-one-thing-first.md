# 0044: One thing first: a large size, rings, less accent, and row buttons that wait for the pointer

## Decision

Panels read as equal grey cards: the largest text was 1.55 times the body's, and one accent colour marked selections,
main buttons, icons and progress alike. Home and the media tab are the first to change.

- **`TextSize::Display`**, 2.6 times the body, for the one thing a panel is about. Home's time takes it, unless it has
  more than eight characters.
- **`Node::Ring`** shows how much is left of something around its icon. Home's timer and focus cards use it.
- **The accent is for what is on, chosen or moving**, and for one main action at most. Icons that only name a card are
  muted.
- **Buttons at the end of a row wait** (`Node::Quiet`): removing, pinning, dismissing, moving and the like show only
  while the pointer or the keyboard is in their row. Their room is kept, so nothing moves, and screen readers always
  have them. One that is on stays, since it says something: a muted app's bell, a tray icon's rule. With a touch screen
  connected they all stay, because nothing hovers there and an unseen button could be tapped by mistake.
- **`Tone::Success` and `Tone::Danger`**: a to-do that is done; closing a window and shutting down, which were warnings.
- **The output devices are one row** until clicked, since most openings of the tab are not about them.
- **Cards show what they hold.** To-do's first three can be ticked off on Home (`Glance::Tall`, a tile when there are six
  small cards or more). Pocket shows its two newest picture files, read by its service through `thumbs.rs`; files a
  cloud drive has not downloaded are left alone, as reading them would go online.
- **The Blob may be 680 DIPs tall** (0029 had 620), so that Home still fits with the default tabs and with every one.
  In between, To-do's three rows on top of a song and a full day can make it scroll a little.

## Turned down

- **A cover as wide as the media tab**, fading into its colour. Built and taken out again: it was too much picture for a
  panel about controls. The small cover and its light (0028) stay.
- **Play and pause in the text's colour.** Tried, and the accent put back.

## Checked

In rendered pictures only, dark and light. Not yet on the desktop.
