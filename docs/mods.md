# Mods

This is protocol 1. Why it is built this way is in [decision 0038](decisions/0038-mods.md). Three Mods to learn from are in
[`examples/mods`](../examples/mods): [Tally](../examples/mods/tally) (Rust: a counter that keeps its count),
[Builds](../examples/mods/builds) (Node: the internet, links, the Blob) and [Words](../examples/mods/words) (Python: typing and
the clipboard).

A Mod is a program that gives Mochi a Bit. Mochi starts it, sends it what the user does, and draws the looks it sends
back. It can be written in any language that reads and writes lines of text.

[Your first Mod](#your-first-mod) is a walkthrough; from [Files](#files) on, this page is the reference. For other ways to
make a Bit, see [create.md](create.md).

## Your first Mod

A die: the pill shows the last throw, a click opens a popover with a button. It needs [Node](https://nodejs.org) installed in
Program Files. Make the folder `%APPDATA%\MochiShell\mods\dice\` with two files.

`mod.toml`

```toml
protocol = 1
title = "Dice"
description = "Throws a die. Option: sides = 20"
version = "1.0.0"
program = '%ProgramFiles%\nodejs\node.exe'
args = ["--preserve-symlinks", "--preserve-symlinks-main", "main.js"]
memory = 128
```

`main.js`

```js
"use strict";
const fs = require("node:fs");
const path = require("node:path");
const readline = require("node:readline");

// One message is one line of JSON.
const say = (message) => process.stdout.write(JSON.stringify(message) + "\n");

let sides = 6;
let last = null;
let file;

function look() {
  const shown = last === null ? "Dice" : String(last);
  say({
    type: "look",
    closed: { type: "row", children: [{ type: "icon", icon: "E7FC", tone: "accent" }, shown] },
    tooltip: `A die with ${sides} sides`,
    open: {
      type: "column",
      children: [
        { type: "text", text: "Dice", heading: true, size: "subtitle" },
        { type: "text", text: last === null ? "Not thrown yet" : `You threw ${last}` },
        { type: "button", id: "throw", content: "Throw", filled: true },
      ],
    },
  });
}

readline.createInterface({ input: process.stdin }).on("line", (line) => {
  const message = JSON.parse(line);
  switch (message.type) {
    case "hello":
      say({ type: "ready", protocol: 1 });
      if (Number.isInteger(message.options.sides) && message.options.sides > 1) sides = message.options.sides;
      // The data folder is the only place a Mod can write to.
      file = path.join(message.data, "last.txt");
      if (fs.existsSync(file)) last = Number(fs.readFileSync(file, "utf8"));
      look();
      break;
    case "press":
      if (message.id === "throw") {
        last = 1 + Math.floor(Math.random() * sides);
        fs.writeFileSync(file, String(last));
        look();
      }
      break;
    case "ping":
      say({ type: "pong", n: message.n });
      break;
    case "error":
      // Goes to the Mod's log.
      console.error("Mochi said:", message.message);
      break;
    case "stop":
      process.exit(0);
  }
  // Leave out what you do not know: later versions of Mochi send more.
});
```

Every Mod does these four things: answers `hello` with `ready`, sends a `look`, answers `ping` with `pong`, and ends at
`stop`.

**Try it without Mochi.** Save what Mochi would send as `try.jsonl`:

```json
{"type":"hello","protocol":1,"mochi":"0.2.0","bit":"dice","locale":"en-GB","data":".","options":{"sides":20}}
{"type":"press","id":"throw"}
{"type":"ping","n":1}
{"type":"stop"}
```

```powershell
cmd /c "node main.js < try.jsonl"
```

It prints `ready`, a `look`, another `look` with the throw, and `pong`. This finds mistakes in your program, but not looks that Mochi
refuses or things the fence forbids.

**Then in Mochi.** Open Tune, **Mods**. Dice is there with what it asks to do: press **Allow this and switch it on**, then
**Add it to the Bar**. For a die with 20 sides, set `options = { sides = 20 }` in its table in `mochi.toml`.

**Change it.** After changing `main.js`, run `mochi run bit.dice.mod_start`. When something is wrong, press **Log** in Tune,
under Mods: it has what your program wrote to standard error and every message Mochi did not use, with the reason.

| What you see | Usual reason |
| --- | --- |
| A lock on the pill | it is not switched on, or `mod.toml` has changed since |
| `…` that stays | no `closed` look was sent, or the output is not flushed after each line |
| "did not get ready" | the program did not start, or wrote something else first. Print notes to standard error |
| "did not answer" | `ping` was not answered while the program was busy |
| Nothing changes after a message | Mochi refused it: the log says why |

**Before you share it:**

- [ ] `mod.toml` asks for nothing it does not use, and `description` names its options
- [ ] It works with no `options`, and says in its look what is missing if it cannot
- [ ] `ping` is answered while it waits for something slow
- [ ] It still knows what matters after `mod_start`
- [ ] Every button without text has a `label`
- [ ] Its log has no `not used:` lines after you have tried everything

To share a Mod, share its folder. Leave out `try.jsonl` and whatever you made while testing.

## Files

A Mod is a folder in `%APPDATA%\MochiShell\mods\`. The folder's name is the Mod's name: 1 to 32 of `a-z`, `0-9` and
`-`. In it is `mod.toml`:

```toml
protocol = 1
title = "Builds"
description = "Shows how your builds are doing"
version = "1.0.0"
program = "builds.exe"
args = []
memory = 64

[permissions]
internet = true
links = true
commands = ["text.copy"]
```

| Key | Default | Values |
| --- | --- | --- |
| `protocol` | required | `1` |
| `title` | required | its name in Tune and on its Blob tab |
| `description`, `version` | `""` | shown in Tune |
| `program` | required | a path inside the folder, or one starting with `%ProgramFiles%\` |
| `args` | `[]` | its arguments |
| `memory` | `64` | the most it may use, in MB: 16 to 256. Taking more fails, which ends most programs |

An unknown key is an error. In `mochi.toml` the Mod is a Bit like any other, with `options` handed to it unread:

```toml
[bit.builds]
type = "mod"
mod = "builds"
options = { repository = "barttob/mochi" }
```

## Permissions

A new Mod does not run until the user has seen this list in Tune, under **Mods**, and switched it on. Mochi stops it and
asks again when `program`, `args`, `memory` or `[permissions]` change. Switching it off there stops it at once.

| Permission | Default | Allows |
| --- | --- | --- |
| `internet` | `false` | connecting to any server on the internet |
| `links` | `false` | buttons that open an `https://` or `http://` address in the browser |
| `commands` | `[]` | `run` with these commands: `media.play_pause`, `media.next`, `media.previous`, `media.seek`, `text.copy`, `reminders.add`, `todo.add`, `notes.new` |

A Mod can always read its own folder and write to its data folder. It cannot read the user's files, the clipboard or the
screen, see or open windows, start other programs, or connect to this PC.

## Running

- Mochi starts the program in the Mod's folder, with only a few of the usual environment variables. It runs while its Bit
  is on screen, and can be stopped and started often: keep what matters in the data folder.
- Messages are JSON objects in UTF-8, one per line, each with a `type`. Mochi writes to the program's standard input
  and reads its standard output. **Flush after every line.** Standard error goes to the Mod's log, with what Mochi did
  not understand and why it stopped the Mod: **Log** in Tune, under Mods. It starts over with the Bit and holds 256 KB.
- `mochi run bit.<id>.mod_start` stops the Mod and starts it again, for trying out a change.
- **Ignore messages and fields you do not know.** Later versions of Mochi add some without changing `protocol`.
- Mochi is strict the other way: a message with an unknown type, field or value is left out whole, answered with `error`,
  and the last good look stays.

```text
Mochi  {"type":"hello","protocol":1,"mochi":"0.2.0","bit":"builds","locale":"en-GB","data":"C:\\Users\\ana\\AppData\\Local\\Packages\\mochishell.mod.builds\\AC","options":{"repository":"barttob/mochi"}}
Mod    {"type":"ready","protocol":1}
Mod    {"type":"look","closed":{"type":"row","children":[{"type":"icon","icon":"E930"},"3 builds"]},"open":{"type":"button","id":"retry","content":"Retry"}}
Mochi  {"type":"press","id":"retry"}
Mod    {"type":"look","closed":"Retrying"}
```

## From Mochi

| `type` | Fields | When |
| --- | --- | --- |
| `hello` | `protocol`, `mochi` (version), `bit` (the Bit's id), `locale`, `data` (the data folder), `options` | first, once |
| `press` | `id` | a button or list item was pressed |
| `set` | `id`, `value` | a switch (`true`, `false`), slider (0 to 1) or text field (the whole text) changed |
| `submit` | `id`, `value` | Enter in a text field, which Mochi then empties without a `set` |
| `click` | `button`: `left`, `right` or `middle` | a click on the pill. A left click opens the open look instead, when there is one |
| `wheel` | `steps`, positive away from the user | the wheel turned over the pill |
| `opened`, `closed` | | the open look was shown, or hidden |
| `command` | `name`, `argument` (text or `null`) | `bit.<id>.<name>` was run, such as `refresh`. `open` stays Mochi's |
| `result` | `request`, `error` (text or `null`) | the answer to a `run` that had a `request` |
| `error` | `message` | your last message was not used, and why |
| `ping` | `n` | answer with `pong` and the same `n` |
| `stop` | | save and end; standard input closes after it |

What the user wrote in `mochi.toml` (`on_click`, `on_wheel_up` …) wins over `click` and `wheel`.

## From the Mod

| `type` | Fields | |
| --- | --- | --- |
| `ready` | `protocol` | first, once |
| `look` | `closed`, `open`, `tooltip`, `live`, `tile` | what to show, all optional. **A field left out stays as it was; `null` removes it** |
| `peek` | `look`, `level` | shows a look in the Blob for a moment |
| `run` | `command`, `argument`, `request` | runs a command the user allowed. `argument` (text) and `request` (a number for `result`) are optional |
| `pong` | `n` | answers `ping` |

| Part of `look` | Shows |
| --- | --- |
| `closed` | the pill on the Bar: one row, which a Bar at the left or right stacks. Until the first one, and after `null`, the pill shows `…` |
| `open` | the popover, or the Blob's tab |
| `tooltip` | text |
| `live` | `{"look": …, "level": …}`: a row in the Blob while something runs, at most about 200 wide |
| `tile` | `{"icon": …, "title": …, "note": …, "line": …, "idle": …}`: a card on the Blob's home tab. `note`, `line` (texts) and `idle` (`true` when nothing is going on) are optional |

`level` says how much it matters: `ambient`, `running` (the default) or `alert`.

## Elements

An element is an object with a `type`, or just a text: `"3 builds"` is `{"type":"text","text":"3 builds"}`. Sizes are
in units that grow with the screen's scale. Fields marked * are required.

| `type` | Fields |
| --- | --- |
| `text` | `text`*, `size`, `tone`, `bold`, `heading`, `max_width`. One line, cut with … when too long |
| `icon` | `icon`*, `size`, `tone`. A code point of Segoe Fluent Icons (`"E930"`), or one character |
| `row`, `wrap` | `children`*, `gap`. `wrap` goes on in a new line when it is full |
| `column` | `children`*, `gap`, `align`: `start`, `centre` or `end` |
| `grid` | `columns`* (1 to 12), `children`* |
| `card` | `content`* |
| `progress` | `value`* (0 to 1), `width`*, `tone` |
| `spacer` | `size`* |
| `button` | `id`* or `link`*, `content`*, `label`, `filled` |
| `switch` | `id`*, `on`*, `label`* |
| `slider` | `id`*, `value`* (0 to 1), `width`*, `label`* |
| `input` | `id`*, `width`*, `label`*, `value`, `placeholder` |
| `list` | `items`*: objects with `content`*, `id`, `label`, `selected`. An item without `id` cannot be pressed |

- `size` is `caption`, `body` (the default), `subtitle` or `title`; `tone` is `normal` (the default), `muted`, `accent` or
  `warning`. The user's theme decides what they look like.
- Widths, `max_width` and a spacer's `size` go up to 1000, `gap` up to 100. A popover on the Bar shows about 380 of the
  width and a tab of the Blob about 530; what is wider is cut.
- A button or a list item with an `id` is pressed as a whole, so no other control can be in it.
- A slider shows its value in percent beside it.
- `id` is 1 to 64 of `A-Z`, `a-z`, `0-9`, `_`, `-` and `.`, used once in a look.
- `label` is what a screen reader says. A button or list item without any text in it needs one.
- A button with `link` opens that address and sends nothing. It needs the permission `links`.
- `closed`, `live` and `peek` take only `text`, `icon`, `row`, `progress` and `spacer`.
- **Typing and dragging show at once,** without waiting for the Mod. A `value` or `on` in a new look counts only if it differs
  from the last one the Mod sent, so a look sent while the user types does not undo it.

## Limits

| What | Limit | Beyond it |
| --- | --- | --- |
| `ready` after `hello` | 10 s | the Mod is stopped |
| `pong` after `ping` (every minute, and after something the user did) | 5 s | the Mod is stopped |
| Ending after `stop` | 2 s | the Mod is stopped |
| A line | 256 KB | the Mod is stopped |
| Messages waiting for the Mod to read (of a slider being dragged, only the newest waits) | 64 | the Mod is stopped |
| A look | 500 elements, 16 deep, 1,000 characters in a text | `error` |
| `look` | 10 a second | only the newest is shown |
| `peek` | 6 a minute | `error` |
| `run` | 10 a second | `error` |

A Mod that ends or is stopped by a limit is started again after 1, 10 and 60 seconds. After a fourth time within ten
minutes it stays off, and its pill says so until the user starts it again. `stop` is not counted. A Mod runs at a priority below
normal, so a busy one gives way to what the user does.

## Languages

- **Compiled programs** work best: small, and quick to start. Link what they need into the program or put it beside it.
- **Node** works when it is installed in Program Files, with
  `program = '%ProgramFiles%\nodejs\node.exe'` and
  `args = ["--preserve-symlinks", "--preserve-symlinks-main", "main.js"]`.
- **Python** installed for one user cannot be reached from a Mod. Put a copy of it, such as the embeddable package, in the
  Mod's folder.
