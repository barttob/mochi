# Make something for Mochi

A **Bit** is a small widget: a pill on the Bar, with a popover or a tab in the Blob when it is opened. There are three ways to
make one. Take the first that can do what you want.

| | [Custom Bit](config.md#custom) | [Mod](mods.md) | [Built-in Bit](bits.md) |
| --- | --- | --- | --- |
| What it is | a few lines in `mochi.toml` | a program of yours that Mochi runs | Rust code inside Mochi |
| Written in | nothing, or any script | any language | Rust |
| Shows | text, an icon, a list of lines | text, buttons, lists, sliders, text fields | everything Mochi can draw |
| Hears clicks and typing | runs a command | yes | yes |
| Can read files, run programs | yes, through your command | no | through one of Mochi's services |
| Can use the internet | yes | when the user allows it | only by Mochi's [privacy rules](privacy.md) |
| Who gets it | you | anyone you give the folder to | everyone, once it is merged |

- Something a command, a file or a web address already says, such as a VPN's state: a **Custom Bit**.
- Something with buttons, typing or a connection that stays open, such as your builds: a **Mod**.
- Something most people would want, or that needs Windows itself: a **built-in Bit**. Open an issue first, so nobody
  builds what will not be merged.

A Mod cannot reach programs on the same PC (OBS, Docker), start other programs or read the user's files. If you need that,
use a Custom Bit that runs a script.

## A Custom Bit in a minute

Add this to `%APPDATA%\MochiShell\mochi.toml` and put `"disk"` in one of the Bar's zones. Mochi applies the file when it is
saved.

```toml
[bit.disk]
type = "custom"
source = "powershell -NoProfile -Command \"'{0:N0} GB free' -f ((Get-PSDrive C).Free / 1GB)\""
every = "5m"
icon = "EDA2"
```

## For AI agents

Read this page, then only the guide for the way you chose. Where a guide and the code disagree, the code is right: say so, and
fix the guide in the same change.

| To learn | Read |
| --- | --- |
| Every option of `mochi.toml` | [config.md](config.md) |
| What a Mod may send, exactly | [mods.md](mods.md), then `parse` in `core/mochi-core/src/mods.rs` |
| What a Bit can do | the `Bit` trait in `bits/bit.rs` |
| What a Bit can show | `Node` in `core/mochi-ui/src/node.rs`, icons in `core/mochi-ui/src/glyph.rs` |
| What a Bit can know | `Need` and `Event` in `core/mochi-core/src/events.rs` |
| Conventions of the code | [AGENTS.md](../AGENTS.md) |

Rules:

1. **Never switch a Mod on for the user.** Do not write `%LOCALAPPDATA%\MochiShell\mods.toml`. The user reads what the Mod
   asks for in Tune and allows it there.
2. **Ask for the fewest permissions,** and tell the user why the Mod needs each one.
3. **Change `mochi.toml` as little as you can.** Keep its comments and everything you did not come to change.
4. **The user's Mochi may be running.** Only one shell runs at a time, so `cargo run` beside it fails. Do not quit it without
   asking; `cargo run -- render` and the tests work beside it.
5. **Do not run `mochi install` or `mochi uninstall`** to try something: they change the user's account.
6. **Say what you checked.** Run the checks at the end of the guide, and name what you could not run, such as a click on
   the real Bar.
