# 0032: Tune drawn from one list of options

## Decision

- **One list, `tools/tune/fields.rs`,** has every option of mochi.toml: its key, name, help, default and what it takes
  (a switch, one of a few values, a number with its range, a text, a list, a table). Tune makes its controls, its search
  and Reset from it. Before, each of about 30 settings had its own code in four places, and the other 70 were only in
  the file. An option's place in the file (its table's names and its key) is what a button carries, so a Bar, a Bit or a
  part's effects need no code of their own.
- **Tests keep the list, the parser and the template together.** They ask the parser for the keys it takes, through its
  own message about one it does not know, and fail when Tune or the commented template lacks one, when a control offers a
  value the shell refuses, or when a default differs. A new option therefore needs a line in `fields.rs` and `TEMPLATE`.
- **Written by hand:** what no single option covers: a Bar's zones, the Blob's tabs, shortcuts, flavours, and adding
  Bars, Bits and profiles (`settings/sections.rs`).
- **A change is a list of line edits** worked out from the settings (`edits.rs`) and checked as before (0020). Tune always
  writes the value chosen, also when it is the default, so that a comment beside it stays; Reset takes it out.
- **Sections scroll**, so a section and a search show all they have. Only the sidebar has to fit the smallest window. A
  problem or a notice stays at the bottom, however far a section is scrolled.
- **`Node::Switch`** is new in `mochi-ui`: On and Off as two buttons took too much room for forty of them.
- **`mochi render tune`** draws every section with sample settings.

## Turned down

- **Making the list from the parser's types.** They have no names, help or steps for people, and a derive macro would be
  a dependency for one window.
- **Rewriting an existing mochi.toml with the new descriptions.** It is the user's file; a new one gets them all.

## Limits

- Lists take one entry at a time and are ordered by hand only for zones and tabs; the rest keep the order they are
  added in, or their usual one.
- A profile's own Bars, new Bits and new layouts are made in the everyday settings.
- Tune does not list the installed fonts: the name is typed, and Windows picks another font when it has none like it.
