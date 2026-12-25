# Privacy

Mochi Shell has no account, no telemetry, no analytics and no ads. It sends nothing about you or your PC on its own.
This page lists **everything** that can make Mochi go online; if something is not listed here, Mochi does not do it.
With the default settings, Mochi goes online only when you click **Check for updates** in Tune.

## What can go online

| What | When | What is sent, and to whom | Default |
| --- | --- | --- | --- |
| Update check | You click **Check for updates** in Tune, or run `mochi run fresh.check`. With `[fresh] check = "daily"`, also once a day while the shell runs | Two requests to `github.com/barttob/mochi` (the latest release's `mochi-update.txt` and its signature), which GitHub answers from its download servers | Only when you ask |
| Update download | You click **Install** after a check found a newer version | One request for the setup program the signed manifest names, only from `github.com/barttob/mochi/releases` | Only when you click |
| Lyrics | The media Bit has `lyrics = true`, once per track | The artist, title, album and length of the track, to [lrclib.net](https://lrclib.net) | Off |
| Calendar feeds | The calendar Bit has `links`, each fetched every `every` (15 minutes by default) | A request for each address you listed, to the server in that address | No links |
| Weather | The weather Bit has a `place`, fetched every `every` (30 minutes by default) while it shows; the place itself once per start | The name of the place you wrote, then its coordinates rounded to about a kilometre, to [open-meteo.com](https://open-meteo.com) | No place |
| Exchange rates | `[pop] currency = true` and you type an amount of money in Pop, at most once an hour (after a failure, every 20 seconds) | A request for the day's list of all rates, to the [European Central Bank](https://www.ecb.europa.eu). Not what you typed | Off |
| Custom Bits | A custom Bit has `url`, fetched every `every` | A request for that address, to its server | None configured |
| Mods | A Mod you switched on in Tune, with **Connect to any server on the internet** in its list, while its Bit shows | Whatever the Mod sends, to servers it chooses. It cannot read your files, the clipboard or the screen, so that is what you type into it, the options you gave it, and what it finds out about your PC, such as which apps are in Program Files | No Mods; each is off until you allow it |
| AI usage: sign-in | You choose Sign in (`ai.codex.login` or `ai.claude.login`) | The installed CLI opens its provider's browser sign-in and handles authorization with OpenAI or Anthropic | Off |
| AI usage: Codex checks | After Codex sign-in or Use CLI (`ai.codex.connect`), then every minute while connected and active | Codex checks the signed-in account's subscription limits with OpenAI. Disconnect stops these checks | Off |
| AI usage: Claude checks | After Claude Code sign-in, Set up or Auto refresh (`ai.claude.connect`), then every minute while connected and active | Claude Code requests the account's usage report from Anthropic via `/usage`, without a chat message. Pause stops these checks | Off |

A calendar, weather or custom request that fails is made again after 1, 2, 4 … minutes, until it works or the usual time comes.

Except for the provider CLIs and Mods, every request is a plain HTTPS (or HTTP, if you wrote `http://`) GET made through Windows' own web stack, so it uses
your system proxy settings. Mochi adds only the header `User-Agent: MochiShell`: no version, no identifier, no
cookies of its own. Like any web request, it shows the server your IP address.

### Browsers, commands and Windows services

- **AI usage.** The optional `ai` Bit reads the ends of recent local Codex session logs, which can include
  conversations, to find subscription limits. It doesn't copy conversations or read account credentials.
  The optional `mochi claude-status` command receives Claude Code's status-line JSON on standard input.
  With a custom status line, Mochi forwards the same JSON to your existing command, which still controls
  what is displayed and may have its own network behavior.
  Local snapshot reading sends nothing online. The optional CLI operations above use the providers' own
  network and credential handling. Mochi does not receive passwords or store access tokens.
- **Your own commands.** A custom Bit with `source` runs the command line you wrote. What that command does online
  is up to it.
- **Mods.** Without the internet permission a Mod reaches no server. With the permission for links, a button of its can
  open a web page when you click it, and the address can carry something to that page.
- **Links you click.** Calendar Join and Open buttons, links in Pocket, What's new in Tune (this version's page on
  GitHub) and an address passed to `mochi run shell.launch` open in your browser or the app Windows picks for them.
- **Commands from other programs.** `mochi run`, `open`, `flavour` and `profile` reach the running Mochi through a pipe
  on this PC that only programs of your own Windows account can use, never over the network.
- **Pop's web shortcuts.** Picking a web shortcut (`gh mochi`) or `Search the web for …` opens your browser at that
  address, with what you typed in it. Typing alone sends nothing: Pop's apps, files, bookmarks, history and answers
  come from this PC (the Start menu, Everything or Windows' search index, and the browsers' own files, read without
  changing them). The one exception, exchange rates, is off by default and listed above.
- **Covers.** The media Bit shows the picture a player hands to Windows for what it plays. Mochi asks Windows for it
  and keeps it in memory only; it does not look covers up itself. A player may fetch its own picture when asked.
- **Notifications.** The pings Bit reads the notifications apps show through Windows (only after Windows asked you
  and you allowed it), to list them on this PC. Its identity package, which lets Windows ask, is registered from the
  installer's own copy; registering it goes nowhere.
- **Camera and screen.** The mirror Bit has the camera on only while it is open; its picture stays in memory and goes
  nowhere. The capture Bit copies the screen only when you ask, into a file on this PC and, unless `copy = false`, onto
  the clipboard, which Windows may sync to your other devices if you switched that on. Its Text tile reads the part of
  the screen you drag over with Windows' own text recognition, on this PC; only the text is kept, on the clipboard.
- **Box's recent files and your name.** Box reads the files you opened last from Windows' own Recent folder, and your
  account's name from Windows, to show them on this PC. `[box] recent = false` switches the files off. On a PC in a
  work domain, Windows may ask your domain's server for the name.
- **Crash reports.** When Mochi crashes it writes a local report. Review the file before clicking **Send** in
  Tune. That opens a new issue in your browser and sends the report text to GitHub in the URL, which may also
  appear in browser history. The issue is public only if you submit it.

## What Mochi keeps on your PC

| Where | What |
| --- | --- |
| `%APPDATA%\MochiShell\mochi.toml` | Your settings |
| `%USERPROFILE%\.claude\settings.json` (or under `CLAUDE_CONFIG_DIR`) | After Claude Code sign-in or Set up, the command that sends usage to Mochi. When adding it to an existing file, Mochi keeps the original beside it as `settings.json.mochi-N.bak`, including any private settings. Backups remain after removal |
| `%LOCALAPPDATA%\MochiShell\claude-usage.json` | Latest Claude Code usage percentages and reset times from the status line |
| `%LOCALAPPDATA%\MochiShell\codex-connected.txt` and `claude-connected.txt` | Whether to check each provider's usage online, not an account identifier or credential |
| `%LOCALAPPDATA%\MochiShell\clipboard.bin` | Pinned clipboard entries, and with `save = true` the whole history; encrypted for your Windows user. Text only. Password managers' copies are skipped by default |
| `%LOCALAPPDATA%\MochiShell\pocket.txt` and `pocket\` | What you put in Pocket: paths to your files, text, links, and copies of pictures dropped from apps |
| `%LOCALAPPDATA%\MochiShell\reminders.txt` | Your reminders |
| `%LOCALAPPDATA%\MochiShell\todo.txt` | Your to-do list |
| `%LOCALAPPDATA%\MochiShell\notes\` | Your notes, one text file each, unless the notes Bit has a `folder` of its own |
| `%LOCALAPPDATA%\MochiShell\wallpaper.txt` | With the wallpapers Bit and `every`: when the wallpaper last changed |
| Your Screenshots folder, or the capture Bit's `folder` | The pictures you take with the capture Bit |
| `%LOCALAPPDATA%\MochiShell\pings.txt` | With the pings Bit: the apps you gave a rule (no peeks, or hidden), by their app id and name |
| `%LOCALAPPDATA%\MochiShell\pings.bin` | With the pings Bit and `save = true`: the notifications in its history (app, title, text, time), encrypted for your Windows user |
| `%LOCALAPPDATA%\MochiShell\pop.txt` | What you picked in Pop, how often and after typing what, so it ranks higher next time (with `[pop] learn = true`, the default) |
| `%LOCALAPPDATA%\MochiShell\box.txt` | What you pinned to Box: app ids and paths, and the names of your groups and folders |
| `%LOCALAPPDATA%\MochiShell\snap.txt` | The sets of windows you saved with Snap: each window's app, title (which can name a file or a web page) and place |
| `%LOCALAPPDATA%\MochiShell\mods.toml` | The Mods you switched on, with what you allowed each |
| `%LOCALAPPDATA%\MochiShell\mods\` | For each Bit with a Mod: the Mod's log, and how it is doing |
| `%LOCALAPPDATA%\Packages\mochishell.mod.<name>\` | What the Mod itself keeps |
| `%APPDATA%\MochiShell\mods\` | The Mods you put there |
| `%LOCALAPPDATA%\MochiShell\crashes\` | Crash reports: Mochi's version, which part was running, the time, the error and where in Mochi's code it happened. An error message can include a file name or text Mochi was handling, so read a report before you send it |
| `%LOCALAPPDATA%\MochiShell\update\` | A downloaded update, until it is installed |
| `%LOCALAPPDATA%\MochiShell\taskbar.state`, `bounce.log`, `fresh-check.txt` | How to put the taskbar back, a log of doing so, and when updates were last checked |
| `%APPDATA%\MochiShell\flavours\` | Looks you exported from Tune's Flavours section, to share as you like |
| `Mochi backup <date>.toml` in Documents, or where you move it | After Back up in Tune: your settings, pins, rules, saved windows, what Pop learned, reminders and to-dos as plain text, so also anything private in them. If Windows keeps Documents in OneDrive, OneDrive uploads it |
| `%APPDATA%\MochiShell\backups\` | What a restored backup replaced, in the same form |
| `%APPDATA%\MochiShell\templates\vscode-colours.json` | After VS Code in Tune's Flavours section: your colours as VS Code settings |
| `%LOCALAPPDATA%\Microsoft\Windows Terminal\Fragments\MochiShell\mochi.json` | After Windows Terminal in Tune's Flavours section: the Mochi Shell colour scheme, which Terminal reads from there |

Mochi doesn't upload these files automatically. Uninstalling removes the program, its Start menu shortcuts, its identity
package and its entry in Settings → Apps; you choose whether the settings and data above go too.

## Changes

Any change that makes Mochi go online in a new way is listed on this page in the same change, and in the release
notes. Questions: open an issue at [github.com/barttob/mochi](https://github.com/barttob/mochi/issues).
