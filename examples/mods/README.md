# Example Mods

Three small Mods for Mochi Shell. [docs/mods.md](../../docs/mods.md) describes everything they use,
and starts with a walkthrough for your first one.

| Mod | Written in | Shows how to |
| --- | --- | --- |
| [`tally`](tally) | Rust | keep something between runs; use buttons, a slider, clicks and the wheel |
| [`builds`](builds) | JavaScript, for Node in Program Files | use the internet and links; show something in the Blob while it runs, and peek when it ends |
| [`words`](words) | Python | answer as the user types; run a command the user allowed |

To try one, copy its folder into `%APPDATA%\MochiShell\mods\`, then open Tune, **Mods**, switch it on and add it to the Bar.
Two need something first:

- `tally`: run `cargo build --release -p mochi-mod-tally` and copy `target\release\tally.exe` into its folder.
- `words`: unpack the *Windows embeddable package* from [python.org](https://www.python.org/downloads/windows/) into a folder
  `python` in it.
