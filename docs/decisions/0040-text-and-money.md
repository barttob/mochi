# 0040: Text from the screen, and exchange rates

## Decision

- **Text is read by `Windows.Media.Ocr`,** which is part of Windows, works without package identity and sends nothing. It
  reads the language typed in when Windows has it, else the first of the user's languages it has. Areas up to four
  million pixels are read at twice their size.
- **Mochi chooses the area itself** (`surfaces/pick`), unlike `capture.region` (0037). Windows' snipping tool can only be
  opened, not asked for an area, and leaves a picture in the Screenshots folder and on the clipboard. The picker is one
  window a screen, made when choosing starts and gone when it ends. The screen is copied after they have gone.
- **`capture.text` runs in the controller,** so a shortcut works without the Capture Bit and over a fullscreen app.
- **Rates are the European Central Bank's** (`eurofxref-daily.xml`), fetched from the bank itself. Off by default. They are
  asked for when an amount of money is typed, all at once, at most once an hour, and kept in memory only: the bank learns
  that rates were wanted, not which.

## Turned down

- **Services with more currencies** (Frankfurter, open.er-api.com). They are third parties between the user and the
  banks, and one mixes codes of crypto coins, such as `ADA`, with those of money.
- **Rates by the second.** They need an account and a key.
- **Tesseract** for text: tens of megabytes to carry, and a dependency.

## Limits

- Thirty currencies; none for, say, Ukraine or the Emirates. One rate a working day.
- Recognition mixes up `0` and `O`, and without a language's own recognition its letters lose their marks. Windows
  installs only its own language's; others are added in its settings, with administrator rights.
- An area lies on one screen.
- Checked by hand at 100% only.
