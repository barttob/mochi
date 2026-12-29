# Write a built-in Bit

For a Bit that ships with Mochi, in Rust. If you are not sure that is what you need, read [create.md](create.md) first.

A Bit is plain data with a few methods. It says what it needs to know, takes in events, and returns what to show. Mochi
does the rest: windows, drawing, focus, animation and the threads behind it.

```text
service ──Event──▶ Bit::update ──true──▶ Bit::closed / open ──Node──▶ drawn
                                         a click ──▶ Bit::click or a button's Action ──▶ a command
```

**A Bit is pure.** It never reads a file, starts a thread, waits, calls Windows or goes online. What it needs from outside
comes from a service, as an `Event`.

## An example: `until`

A countdown to a time of day. It has an option, a popover with a switch, and a card on the Blob's home tab. Set up the
[toolchain](../README.md#build-from-source), work on the `dev` branch, and make a folder `bits/until/` with four files.

### 1. Options

`bits/until/config.rs`

```rust
//! The until Bit's options: the time of day it counts down to.

use crate::options::{self, OptionError, Options};

/// The hour and minute of `to`.
pub fn read(options: &Options) -> Result<(u8, u8), OptionError> {
    options::only(options, &["to"])?;
    let to = options::string(options, "to")?.unwrap_or_else(|| "17:00".into());
    time_of_day(&to).ok_or_else(|| OptionError::new("to", "must be a time of day, such as \"17:00\""))
}

fn time_of_day(text: &str) -> Option<(u8, u8)> {
    let (hour, minute) = text.split_once(':')?;
    let time = (hour.parse().ok()?, minute.parse().ok()?);
    (time.0 < 24 && time.1 < 60).then_some(time)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_time_or_says_which_option_is_wrong() {
        let parse = |text: &str| read(&toml::from_str(text).unwrap());
        assert_eq!(parse(""), Ok((17, 0)));
        assert_eq!(parse("to = \"9:30\""), Ok((9, 30)));
        for bad in ["to = \"24:00\"", "to = \"noon\"", "to = 17"] {
            assert_eq!(parse(bad).unwrap_err().key.as_deref(), Some("to"), "{bad}");
        }
        assert!(parse("at = \"17:00\"").is_err());
    }
}
```

`only` refuses options it does not know, so a typing mistake is reported with its line instead of ignored. Every Bit must work with
no options at all.

### 2. Logic

`bits/until/logic.rs`

```rust
//! How long it is until a time of day, and how to say it.

use mochi_core::time::LocalTime;

const DAY: u16 = 24 * 60;

/// Minutes from `now` until it is `to` the next time; 0 during that minute.
pub fn left(now: &LocalTime, to: (u8, u8)) -> u16 {
    let minutes = |hour: u8, minute: u8| u16::from(hour) * 60 + u16::from(minute);
    (minutes(to.0, to.1) + DAY - minutes(now.hour, now.minute)) % DAY
}

pub fn words(left: u16, minutes: bool) -> String {
    match (left / 60, left % 60) {
        (0, _) => format!("{left} min"),
        _ if minutes => format!("{left} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, rest) => format!("{hours} h {rest} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_to_the_next_time_across_midnight() {
        let at = |hour, minute| LocalTime::on_date(2026, 12, 16, hour, minute).unwrap();
        assert_eq!(left(&at(9, 15), (17, 0)), 465);
        assert_eq!(left(&at(17, 0), (17, 0)), 0);
        assert_eq!(left(&at(17, 1), (17, 0)), 1439);
    }

    #[test]
    fn says_hours_only_when_there_are_some() {
        assert_eq!([words(45, false), words(120, false), words(465, false)], ["45 min", "2 h", "7 h 45 min"]);
        assert_eq!(words(465, true), "465 min");
    }
}
```

Keep decisions here, where a test needs nothing but numbers.

### 3. Looks

`bits/until/view.rs`

```rust
//! The until Bit's looks: the time left on the Bar, and with it the time it counts to when open.

use mochi_core::command::{Action, Invocation};
use mochi_glaze::TextSize;
use mochi_ui::{Node, Tone, glyph};

pub fn closed(left: &str) -> Node {
    Node::row([Node::icon_sized(glyph::STOPWATCH, TextSize::Body, Tone::Accent), Node::text(left).into()])
}

pub fn open(id: &str, left: &str, to: &str, minutes: bool) -> Node {
    let switch = Node::Switch {
        on: minutes,
        action: Action::Command(Invocation::with_arg(format!("bit.{id}.minutes"), (!minutes).to_string())),
        label: "Only minutes".into(),
    };
    Node::column([
        Node::text(format!("Until {to}")).heading().size(TextSize::Subtitle).into(),
        Node::text(left).size(TextSize::Title).bold().into(),
        Node::row([Node::text("Only minutes").tone(Tone::Muted).into(), switch]),
    ])
}
```

### 4. The Bit

`bits/until/mod.rs`

```rust
//! The until Bit: how long it is until a time of day, such as the end of work.

mod config;
mod logic;
mod view;

use mochi_core::events::{Event, Need};
use mochi_core::time::LocalTime;
use mochi_ui::{Node, glyph};

use crate::bit::{Bit, BitContext, Glance, Kind, Tile};
use crate::options::{OptionError, Options};

pub const KIND: Kind =
    Kind { name: "until", summary: "How long it is until a time of day, such as the end of work", create, sample };

fn sample() -> Vec<Event> {
    vec![Event::Time(LocalTime::on_date(2026, 12, 16, 9, 15).unwrap_or_default())]
}

fn create(options: &Options, ctx: &BitContext) -> Result<Box<dyn Bit>, OptionError> {
    Ok(Box::new(Until { id: ctx.id.into(), to: config::read(options)?, minutes: false, left: None }))
}

struct Until {
    id: String,
    to: (u8, u8),
    /// Hours are shown as minutes too.
    minutes: bool,
    /// None until the clock's first event.
    left: Option<u16>,
}

impl Until {
    fn words(&self) -> String {
        self.left.map_or_else(|| "…".into(), |left| logic::words(left, self.minutes))
    }

    fn to(&self) -> String {
        format!("{:02}:{:02}", self.to.0, self.to.1)
    }
}

impl Bit for Until {
    fn title(&self) -> String {
        "Until".into()
    }

    fn needs(&self) -> Vec<Need> {
        vec![Need::Clock { seconds: false }]
    }

    fn update(&mut self, event: &Event) -> bool {
        let Event::Time(now) = event else { return false };
        let left = Some(logic::left(now, self.to));
        std::mem::replace(&mut self.left, left) != left
    }

    fn closed(&self) -> Node {
        view::closed(&self.words())
    }

    fn open(&self) -> Option<Node> {
        Some(view::open(&self.id, &self.words(), &self.to(), self.minutes))
    }

    fn tooltip(&self) -> Option<String> {
        Some(format!("Until {}", self.to()))
    }

    fn command(&mut self, name: &str, arg: Option<&str>) -> bool {
        let minutes = match (name, arg) {
            ("minutes", Some("true")) => true,
            ("minutes", Some("false")) => false,
            _ => return false,
        };
        std::mem::replace(&mut self.minutes, minutes) != minutes
    }

    fn glance(&self) -> Vec<Glance> {
        vec![Glance::Tile(Tile { line: self.words(), ..Tile::new(glyph::STOPWATCH, &format!("Until {}", self.to())) })]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_down_and_switches_to_minutes() {
        let locale = mochi_core::time::LocaleNames::english();
        let mut bit = create(&Options::new(), &BitContext { id: "until", locale: &locale }).unwrap();
        let now = sample().remove(0);
        assert!(bit.update(&now));
        assert!(!bit.update(&now), "nothing changed, so nothing is drawn again");
        assert_eq!(bit.closed().texts(), ["7 h 45 min"]);
        assert!(bit.command("minutes", Some("true")));
        assert_eq!(bit.closed().texts(), ["465 min"]);
        assert!(!bit.command("minutes", Some("maybe")));
    }
}
```

### 5. Tell Mochi about it

| Where | What | Needed |
| --- | --- | --- |
| `bits/lib.rs` | `pub mod until;`, and `until::KIND,` in `KINDS` | always |
| `core/mochi-core/src/config.rs`, `TEMPLATE` | the table and each option, commented out | with options; a test fails without it |
| `tools/tune/fields.rs` | a list of `field(…)`, and its line in `of_bit` | with options; a test fails without it |
| `docs/config.md` | a section with its options, what clicks do, its commands, and what goes online | always |
| `tools/tune/settings/sections.rs`, `bit_name` | its name in Tune | when the capitalised id is not a good one |
| `surfaces/blob/view.rs`, `icon` | the icon of its Blob tab | when it makes sense as a tab |
| `tools/tune/edits.rs`, `TABS`, `LEFT_BITS` or `RIGHT_BITS` | where Tune puts it when it is switched on | when its place matters |

For `until`, the template gets

```toml
# [bit.until]
# to = "17:00"                  # a time of day
```

and `tools/tune/fields.rs` gets `"until" => UNTIL,` in `of_bit`, and

```rust
const UNTIL: &[Field] = &[field("to", "Counts down to", "A time of day", Kind::Text("16:30"), "\"17:00\"")];
```

The last two are an example and the default. Give an example that is not the default: a test types it in as a change.

### 6. See it

```powershell
cargo run -- render until --open --scale 150     # its popover, with the events of `sample`
cargo run -- render until --scale 150            # its pill
```

The pictures go to `target\render`. To use it, add `"until"` to a zone of the Bar in a settings file and start the shell with it.
Only one shell runs at a time, so quit Mochi first.

```powershell
cargo run -- --config my.toml --exit-after-ms 60000
cargo run -- run bit.until.open                  # in another terminal
```

## Rules

- **Return `true` from `update` only when something visible changed.** Every event goes to every Bit, and `true` lays out
  and draws again. Compare before you store.
- **`closed` is one row,** and fits a Bar 36 units thick. Give text that can be long a `max_width`. A Bar at the left or
  right stacks the row by itself: text with a `max_width` is turned to read downwards there, and other text breaks
  between its words. `mochi render <kind> --side` draws it.
- **`needs` says what the Bit needs now.** Mochi asks again after every update, and a service runs only while a Bit on screen
  needs it. What only the popover needs, such as a camera, goes in `open_needs`.
- **Every button, switch and field has a `label`** that makes sense when read aloud, and works from the keyboard. Mochi does the
  keyboard and the screen reader part when you use `Node`'s own controls. A `Node::Button` that is on or chosen says so with
  `on`, since nobody hears a fill.
- **Names of pages and parts are headings** (`Text::heading()`). Values, times and the user's words are not.
- **Use `Tone` and `TextSize`,** never a colour or a font: the user's flavour decides.
- **What must outlive a run belongs to a service,** not to the Bit. `minutes` above is forgotten when Mochi restarts.
- **Nothing goes online** unless the user typed the address, switched it on or clicked. Then it is listed in
  [privacy.md](privacy.md) and [config.md](config.md) in the same change.

## What else a Bit can do

All are methods of the `Bit` trait in `bits/bit.rs`. Each has a default, so add only what you use.

| Method | For | See it in |
| --- | --- | --- |
| `click`, `wheel` | another click than opening the popover; the user's `on_click` … win over it | `bits/desktops` |
| `command` | `bit.<id>.<name>` from a button, a shortcut or `mochi run`. `open` and `refresh` are Mochi's own | `bits/timers` |
| `live` | a row in the Blob while something runs, at most about 200 wide | `bits/media`, `bits/timers` |
| `take_peek` | news for a moment in the Blob. Hand each out once | `bits/timers` |
| `glance` | a card on the Blob's home tab | `bits/world` |
| `item_*` | parts of a look with clicks, hover, previews and dragging of their own | `bits/tasks`, `bits/desktops` |

**A text field:** `Node::input(value, placeholder, "bit.<id>.<command>", width).on_submit(command)`. The Bit keeps the text:
each key runs the first command with the whole new text, and Enter runs the second one, then the first with nothing.

**Commands of Mochi's own,** such as `media.next` or `text.copy`, are listed by `cargo run -- commands`. Use one in a button with
`Action::command("media.next")`. `Action::Open` opens a web page or a `ms-settings:` page.

## When no service knows it

Look through `Need` in `core/mochi-core/src/events.rs` first: time, media, sound, power, network, windows, files and more are there.
`Need::Output` runs a command, or fetches a file or web address, now and then. For anything else:

1. Add a variant to `Need`, and one to `Event` with its line in `state_key`: a key for state, so that Bits made later get
   the latest; `None` for news.
2. Put every Windows call in `core/mochi-windows`. All other crates forbid `unsafe`.
3. Add a folder in `services/` and a branch in `start()` in `services/lib.rs`. `services/zones/mod.rs` is the smallest one to
   learn from. Send the state at once, wait on the inbox and never in a loop, and stop promptly.
4. For something the user can change, add a `ServiceCommand`, a command in `BUILT_IN` (`core/mochi-core/src/command.rs`), and
   its line in `run_command` (`app/src/roles/shell.rs`).
5. Write down why in `docs/decisions/` when it stores something, goes online or could have been done another way.

## Before you send it

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The tests also draw every Bit in `KINDS`: the pill must fit the Bar of each flavour, and controls must stay inside the popover.

- [ ] Works with no options, and names the option when one is wrong
- [ ] `sample` shows a typical state, and both pictures look right
- [ ] `update` returns `false` for the same event twice
- [ ] Tried on the real Bar: mouse, keyboard only, and as a tab in the Blob
- [ ] In `docs/config.md`, and in `docs/privacy.md` if it stores something or goes online
- [ ] A commit subject a user understands: it becomes the release notes, unless it starts with `Internal: `
