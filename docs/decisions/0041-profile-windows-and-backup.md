# 0041: Windows of a profile, and backups

Status: Accepted

## Windows of a profile

A profile may name a set of windows saved with Snap (`windows = "Work"`). When the profile starts to apply, the set goes
back in place, 1.5 s after the change: Windows moves windows itself when a screen comes or goes, and Mochi has to come
last.

- **Nothing starts by itself.** Only open windows move. A monitor that sleeps can drop off and come back, and that must
  not reopen apps the user closed. `mochi profile <name>` is a request, so there missing apps start, as with Open.
- **Not with `apps`.** Windows would move with every change of the app in front.
- **Not at Mochi's own start or after an edit of mochi.toml**, only when a profile goes from not applying to applying.
- When several start at once, the last one with windows wins, as with settings.

## Backup

One TOML file: a version of the format, the day, Mochi's version, and the text of mochi.toml and of eight lists Mochi
keeps. A zip or a folder would need a library or be easy to break apart; the text stays readable.

- **Left out:** the clipboard and notification history, which only the same Windows user can decrypt; Pocket and notes,
  which are files; and the Mods allowed, because each PC should be asked.
- **Restoring stops the shell.** Services hold their lists in memory and would write them over the restored files.
- **What was there is saved first**, as a backup under a free name. When a write fails, the old files go back.
- **A backup is reviewed like a flavour:** every command its settings run and address they reach, profiles and flavours
  included. Pins and window sets start programs only when clicked, so they are only mentioned.
- Files of other names are refused, so a backup cannot write anywhere else.

## Limits

- Docking a real laptop was not tried; the change of screens was not simulated either.
- Paths in pins and scripts are kept as written, and may not exist on another PC.
- A shell started with `--config` comes back with the usual mochi.toml.
