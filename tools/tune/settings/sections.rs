//! What each of Tune's sections shows: groups of rows made from the list of options, and what no single option covers, such
//! as the layout of a Bar, the Blob's tabs, shortcuts and profiles.

use std::collections::BTreeSet;

use mochi_bits::{KINDS, needs_setup};
use mochi_core::command::{Action, BUILT_IN};
use mochi_core::config::{BLOB, BlobStyle};
use mochi_core::edit;
use mochi_core::flavour;
use mochi_core::mods::Manifest;
use mochi_core::profile::value_text;
use mochi_core::snap::LAYOUTS;
use mochi_glaze::TextSize;
use mochi_services::mods::{Found, Report};
use mochi_ui::{ItemState, Node, Tone, glyph};
use toml::Value;

use super::page::{Desk, Group, Preview, Row};
use super::{
    CHIPS, SEP, Section, Settings, Spot, Target, Updating, args, button, capital, chip, chips, command, icon_button,
    line, segment, tile, tile_width,
};
use crate::edits::{self, Place, Scope, ZONES};
use crate::fields::{self, Field, Kind, Source};

/// Room at the end of a line for its Add or remove button, DIPs, so that the fields before them end in one place.
const END: f32 = 42.0;
/// How wide the button that saves a typed text is, with the gap before it.
const TICK: f32 = 38.0;
/// Crash reports listed; the rest stay in the folder.
const MAX_REPORTS: usize = 6;
/// Lines of what an imported flavour would run, shown at once; Next shows the rest.
pub(super) const RUNS_PAGE: usize = 8;

/// What a new Bit can be: the id of the choice, its words, and the hint for its source when it needs one.
pub(super) const NEW_BITS: [(&str, &str, &str); 8] = [
    ("source", "Command", "pwsh -File vpn-status.ps1"),
    ("file", "File", "C:\\builds\\status.txt"),
    ("url", "Web address", "https://example.com/status"),
    ("launcher", "Launcher", ""),
    ("clock", "Clock", ""),
    ("world", "World clock", ""),
    ("weather", "Weather", ""),
    ("system", "System", ""),
];

/// What people call a Bit.
pub(super) fn bit_name(id: &str) -> String {
    match id {
        "ai" => "AI usage".into(),
        "todo" => "To-do".into(),
        "world" => "World clock".into(),
        "status" => "Quick settings".into(),
        "snap" => "Window sets".into(),
        "keyboard" => "Keyboard language".into(),
        "window" => "Window in front".into(),
        BLOB => "Blob".into(),
        id => capital(id),
    }
}

impl Settings {
    pub(super) fn groups(&self, section: Section, room: f32) -> Vec<Group> {
        match section {
            Section::General => self.general(),
            Section::Look => self.look(),
            Section::Effects => self.effects(),
            Section::Flavours => self.flavours(room),
            Section::Bar => self.bar_section(room),
            Section::Blob => self.blob_section(room),
            Section::Bits => self.bits_section(room),
            Section::Mods => self.mods_section(),
            Section::Pop => self.pop(room),
            Section::Box => vec![Group::new("", self.rows(&["box"], fields::BOX, room))],
            Section::Windows => self.windows(room),
            Section::Puff => vec![Group::new("", self.rows(&["puff"], fields::PUFF, room))],
            Section::Shortcuts => self.shortcuts(room),
            Section::Profiles => self.profiles(room),
        }
    }

    fn rows(&self, table: &[&str], fields: &'static [Field], room: f32) -> Vec<Row> {
        fields.iter().map(|field| self.field_row(Place::new(table, field.key), field, room)).collect()
    }

    /// A text field with what is typed in it, or `saved`; a tick appears while the two differ.
    fn text_field(&self, key: &str, saved: &str, hint: &str, width: f32) -> Vec<Node> {
        let typed = self.drafts.get(key).map_or(saved, String::as_str);
        let save = format!("save:{key}");
        let mut out = vec![Node::input(typed, hint, format!("draft:{key}"), width).on_submit(save.clone())];
        if typed != saved {
            out.push(icon_button(glyph::CHECK, format!("Apply {hint}"), Action::command(save)));
        }
        out
    }

    /// `text_field` with the tick inside `width`, so that what comes after it stays in its place.
    fn text_field_in(&self, key: &str, saved: &str, hint: &str, width: f32) -> Node {
        let typed = self.drafts.get(key).is_some_and(|typed| typed != saved);
        let children = self.text_field(key, saved, hint, if typed { width - TICK } else { width });
        Node::Row { children, gap: Some(CHIPS) }
    }

    /// A field that adds something: its text goes once it is added.
    fn add_field(&self, key: &str, hint: &str, width: f32) -> Node {
        let typed = self.drafts.get(key).map_or("", String::as_str);
        Node::input(typed, hint, format!("draft:{key}"), width).on_submit(format!("save:{key}"))
    }

    /// The row of the option at `place`: its control for what it takes.
    pub(super) fn field_row(&self, place: Place, field: &Field, room: f32) -> Row {
        let id = place.id();
        let value = self.value(&place, field);
        let mut row = Row::new(field.name, field.help).words(format!("{} {}", place.0.join(" "), field.key));
        if edits::written(&self.text, &self.scope, &place) {
            row.reset = Some(command("reset", &id));
        } else if place.0[0] == "glaze" && place.0.len() > 2 {
            row.help = "As everything else until you change it".into();
        }
        let text = value.as_ref().map(shown).unwrap_or_default();
        let pick = |value: &str| command("pick", args(&[&id, value]));
        let picks = |options: &[(String, String)]| {
            let wide: usize = options.iter().map(|(_, words)| words.chars().count() + 3).sum();
            let button = if wide > 44 { chip } else { segment };
            let buttons = options.iter().map(|(option, words)| {
                button(words, format!("{}: {words}", field.name), pick(option), *option == text)
            });
            if wide > 44 {
                chips(buttons.collect())
            } else {
                Node::segments(Node::Row { children: buttons.collect(), gap: Some(2.0) })
            }
        };
        let owned = |options: &[(&str, &str)]| -> Vec<(String, String)> {
            options.iter().map(|(value, words)| (value.to_string(), words.to_string())).collect()
        };
        match field.kind {
            Kind::Switch => {
                let on = text == "true";
                let label = format!("{}: {}", field.name, if on { "on" } else { "off" });
                row.control = Some(Node::Switch { on, action: pick(if on { "false" } else { "true" }), label });
            }
            Kind::Pick(options) => row.control = Some(picks(&owned(options))),
            Kind::Choose(source) => row.control = Some(picks(&self.choices(source, &text))),
            Kind::Colour(options) => {
                let hex = if text.starts_with('#') { text.as_str() } else { "" };
                let mut custom = self.text_field(&id, hex, "#rrggbb", 92.0);
                if place.key() == "colour" {
                    row.previews = options
                        .iter()
                        .map(|(value, name)| Preview {
                            palette: self.palette_named(value),
                            name: name.to_string(),
                            label: format!("Colour: {name}"),
                            action: pick(value),
                            selected: text == *value,
                            desk: None,
                        })
                        .collect();
                } else {
                    custom.push(picks(&owned(options)));
                }
                row.control = Some(Node::Row { children: custom, gap: Some(CHIPS) });
            }
            Kind::Number { min, max, step, unit, zero } => {
                row.control = Some(self.stepper(&id, field, &text, (min, max, step), unit, zero));
            }
            Kind::Text(hint) => {
                // Lengths of time are short.
                let width: f32 =
                    if hint.len() <= 6 && hint.starts_with(|c: char| c.is_ascii_digit()) { 90.0 } else { 230.0 };
                let children = self.text_field(&id, &text, hint, width.min(room));
                row.control = Some(Node::Row { children, gap: Some(2.0) });
            }
            Kind::Font => {
                let name = Node::text(&text).max_width(180.0).into();
                let chevron = Node::icon_sized(glyph::CHEVRON_DOWN, TextSize::Caption, Tone::Muted);
                let content = Node::Row { children: vec![super::lane(180.0, name), chevron], gap: Some(8.0) };
                let label = format!("{}: {text}", field.name);
                row.control = Some(Node::raised(Node::button(content, label, command("fonts", &id))));
            }
            Kind::Several(options) => {
                let chosen = strings(value.as_ref());
                let chips = options.iter().map(|(word, words)| {
                    let on = chosen.iter().any(|w| w == word);
                    let label = format!("{words}: {}", if on { "on" } else { "off" });
                    chip(words, label, command("toggle", args(&[&id, word])), on)
                });
                row.below = vec![super::chips(chips.collect())];
            }
            Kind::Words(hint) => row.below = self.words(&id, value.as_ref(), hint, room),
            Kind::Map(key, text) => row.below = self.entries(&place, key, text, room),
            Kind::Tiles => row.below = self.tiles(&id, value.as_ref(), room),
        }
        row
    }

    fn stepper(
        &self,
        id: &str,
        field: &Field,
        text: &str,
        (min, max, step): (f32, f32, f32),
        unit: &str,
        zero: Option<&str>,
    ) -> Node {
        let now = text.parse::<f32>().ok();
        let go = |up: bool| -> Option<f32> {
            let next = match (now, up) {
                // Nothing written: start in the middle of what is usual, or at the least.
                (None, _) => return Some(if min == 0.0 { step * 12.0 } else { min }),
                (Some(now), true) if now < min => min,
                (Some(now), true) => (now + step).min(max),
                (Some(now), false) if now <= min && zero.is_some() => 0.0,
                (Some(now), false) => (now - step).max(min),
            };
            (now != Some(next)).then_some(next)
        };
        let press = |up: bool, icon: char, word: &str| match go(up) {
            Some(next) => {
                icon_button(icon, format!("{word} {}", field.name), command("pick", args(&[id, &next.to_string()])))
            }
            // As wide as the button it takes the place of.
            None => {
                let icon = Node::icon_sized(icon, TextSize::Body, Tone::Muted);
                Node::Row { children: vec![Node::Spacer(8.0), icon, Node::Spacer(8.0)], gap: Some(0.0) }
            }
        };
        let (saved, hint) = match zero {
            Some(words) if now == Some(0.0) => ("", words),
            _ if text.is_empty() => ("", if field.key == "screens" { "Any" } else { "Auto" }),
            _ => (text, ""),
        };
        let mut children = vec![press(false, glyph::SUBTRACT, "Less")];
        children.extend(self.text_field(id, saved, hint, if zero.is_some() { 84.0 } else { 56.0 }));
        if !unit.is_empty() {
            children.push(super::lane(14.0, Node::text(unit).tone(Tone::Muted).into()));
        }
        children.push(press(true, glyph::ADD, "More"));
        Node::segments(Node::Row { children, gap: Some(4.0) })
    }

    /// What a `Kind::Choose` offers, with `now` among them even when nothing else would offer it.
    fn choices(&self, source: Source, now: &str) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        let mut offer = |value: &str, words: String| {
            if !out.iter().any(|(other, _)| other == value) {
                out.push((value.to_string(), words));
            }
        };
        match source {
            Source::Rest => {
                offer("line", "Line".into());
                edits::ids(&self.config.blob.bits).iter().for_each(|id| offer(id, bit_name(id)));
                offer(now, bit_name(now));
            }
            Source::WebKeyword => {
                offer("", "None".into());
                self.config.pop.web.keys().for_each(|keyword| offer(keyword, keyword.clone()));
            }
            Source::SnapLayout => {
                let own = self.config.snap.layouts.keys().map(String::as_str);
                LAYOUTS.into_iter().chain(own).for_each(|name| offer(name, capital(name)));
            }
            Source::WindowSet => {
                offer("", "None".into());
                self.sets.iter().for_each(|name| offer(name, name.clone()));
                offer(now, now.into());
            }
        }
        out
    }

    /// A list of texts, each with a button to take it out, and a field to add one.
    fn words(&self, id: &str, value: Option<&Value>, hint: &str, room: f32) -> Vec<Node> {
        let items = value.and_then(Value::as_array).cloned().unwrap_or_default();
        let mut out: Vec<Node> = items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let words = word(item);
                let label = format!("Remove {words}");
                let width = room - END - CHIPS;
                let children = vec![
                    super::lane(width, Node::text(words).max_width(width).into()),
                    icon_button(glyph::CLOSE, label, command("drop", args(&[id, &i.to_string()]))),
                ];
                Node::Row { children, gap: Some(CHIPS) }
            })
            .collect();
        let key = format!("add{SEP}{id}");
        out.push(Node::Row {
            children: vec![
                self.add_field(&key, hint, room - END - CHIPS),
                button("Add", Action::command(format!("save:{key}")), false),
            ],
            gap: Some(CHIPS),
        });
        out
    }

    /// A table of the user's own: each name with its text to change, and two fields to add one.
    fn entries(&self, place: &Place, key_hint: &str, text_hint: &str, room: f32) -> Vec<Node> {
        let wide = 116.0;
        let rest = room - wide - END - 2.0 * CHIPS;
        let table = match place.0[..] {
            [ref pop, ref web] if pop == "pop" && web == "web" => {
                self.config.pop.web.iter().map(|(k, v)| (k.clone(), v.get_ref().clone())).collect()
            }
            _ => self.table(&place.0),
        };
        let mut out: Vec<Node> = table
            .iter()
            .map(|(name, text)| {
                let mut path = place.0.clone();
                path.push(name.clone());
                let id = Place(path).id();
                let children = vec![
                    super::lane(wide, Node::text(name).bold().max_width(wide).into()),
                    self.text_field_in(&id, text, text_hint, rest),
                    icon_button(glyph::CLOSE, format!("Remove {name}"), command("unmap", &id)),
                ];
                Node::Row { children, gap: Some(CHIPS) }
            })
            .collect();
        let (key, text) = (format!("mapkey{SEP}{}", place.id()), format!("maptext{SEP}{}", place.id()));
        out.push(Node::Row {
            children: vec![
                self.add_field(&key, key_hint, wide),
                self.add_field(&text, text_hint, rest),
                button("Add", Action::command(format!("save:{text}")), false),
            ],
            gap: Some(CHIPS),
        });
        out
    }

    /// The Panel's own tiles, and a form for one more.
    fn tiles(&self, id: &str, value: Option<&Value>, room: f32) -> Vec<Node> {
        let mut out = Vec::new();
        for (i, tile) in value.and_then(Value::as_array).into_iter().flatten().enumerate() {
            let text = |key: &str| tile.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
            let remove = command("drop", args(&[id, &i.to_string()]));
            out.push(Node::Row {
                children: vec![
                    icon_button(glyph::CLOSE, format!("Remove {}", text("name")), remove),
                    Node::text(text("name")).bold().max_width(150.0).into(),
                    Node::text(text("on")).tone(Tone::Muted).max_width(room - 200.0).into(),
                ],
                gap: Some(6.0),
            });
        }
        let half = (room - 6.0) / 2.0;
        let field = |name: &str, hint: &str| self.add_field(&format!("tile{SEP}{name}"), hint, half);
        for pair in [
            [("name", "Name, e.g. Work VPN"), ("on", "Click runs, e.g. rasdial Work")],
            [("off", "Click again runs (needs a check)"), ("check", "Check: a command that says on or off")],
            [("every", "Check every, e.g. 30s"), ("glyph", "Icon: shield, globe, lock, bulb, star …")],
        ] {
            let children = pair.map(|(name, hint)| field(name, hint));
            out.push(Node::Row { children: children.into(), gap: Some(6.0) });
        }
        out.push(button("Add tile", command("add-tile", id), false));
        out
    }

    fn general(&self) -> Vec<Group> {
        if let Some(restoring) = &self.restoring {
            return vec![self.restore_group(restoring)];
        }
        let sign_in = Row::new("Start Mochi when I sign in", "").words("startup login windows");
        let sign_in = match self.sign_in {
            Some(on) => sign_in.control(Node::Switch {
                on,
                action: command("sign-in", if on { "off" } else { "on" }),
                label: "Start Mochi when I sign in".into(),
            }),
            None => Row { help: "Mochi is not installed, so it cannot start by itself.".into(), ..sign_in },
        };
        let check = Place::new(&["fresh"], "check");
        let mut version = Row::new(
            format!("Mochi Shell {}", mochi_fresh::VERSION),
            "Updates come from github.com/barttob/mochi and are signed, so only Mochi's own releases install.",
        )
        .words("version update install check new fresh");
        match &self.updating {
            Updating::Idle | Updating::UpToDate | Updating::Failed(_) => {
                version.control = Some(button("Check for updates", Action::command("update-check"), false));
            }
            Updating::Checking => version.control = Some(line("Looking for updates…")),
            Updating::Downloading => version.control = Some(line("Downloading…")),
            Updating::Found(found) => {
                let text = format!("Install version {}", found.version);
                version.control = Some(button(&text, Action::command("update-install"), true));
            }
        }
        match &self.updating {
            Updating::UpToDate => version.below.push(line("Mochi is up to date.")),
            Updating::Failed(e) => version.below.push(Node::text(capital(e)).tone(Tone::Warning).into()),
            Updating::Found(found) => version.help = found.notes.clone(),
            _ => {}
        }
        let mut crashes = vec![
            Row::new(
                "Crash reports",
                "Kept on this PC. Send opens GitHub with the report in the link, so GitHub receives it then; the \
                 issue is public only if you submit it.",
            )
            .words("errors")
            .control(button("Open folder", Action::command("crash-folder"), false)),
        ];
        if self.reports.is_empty() {
            crashes[0].help = "Mochi has not crashed.".into();
        }
        for (i, report) in self.reports.iter().enumerate().take(MAX_REPORTS) {
            crashes.push(Row::new(&report.when, &report.summary).words("crash reports").control(Node::row([
                button("Send", command("crash-send", i.to_string()), false),
                button("Delete", command("crash-delete", i.to_string()), false),
            ])));
        }
        if self.reports.len() > MAX_REPORTS {
            crashes.push(Row::new("", format!("{} more in the folder", self.reports.len() - MAX_REPORTS)));
        }
        vec![
            Group::new("", vec![
                sign_in,
                Row::new(
                    "mochi.toml",
                    "Every setting is in this one file. Tune saves each change to it at once, and the shell applies it.",
                )
                .words("edit file text config")
                .control(button("Edit mochi.toml", Action::command("edit-file"), false)),
            ]),
            Group::new("Updates", vec![
                version,
                self.field_row(check, &fields::FRESH[0], 400.0),
                Row::new("Release notes", "What changed in this version, on GitHub in your browser.")
                    .words("version changes changelog new")
                    .control(button("What's new", Action::command("release-notes"), false)),
            ]),
            Group::new("Backup", self.backup_rows()),
            Group::new("Problems", crashes),
        ]
    }

    fn backup_rows(&self) -> Vec<Row> {
        let mut make = Row::new(
            "Back up Mochi",
            "One file in Documents with your settings, snippets, pins, rules, window sets, reminders and to-dos. \
             Notes, Pocket, the clipboard and the Mods you allowed stay on this PC.",
        )
        .words("export save move new pc computer copy")
        .control(button("Back up", Action::command("backup"), false));
        if let Some(path) = &self.backed_up {
            make.below.push(Node::row([
                Node::text(path.to_string_lossy()).tone(Tone::Muted).max_width(500.0).into(),
                button("Show it", Action::command("backup-show"), false),
            ]));
        }
        let restore = Row::new("Restore a backup", "Tune shows what is in it before you say yes")
            .words("import load move new pc computer")
            .control(button("Choose a file", Action::command("restore"), false));
        vec![make, restore]
    }

    fn restore_group(&self, restoring: &super::Restoring) -> Group {
        let backup = &restoring.backup;
        if restoring.working {
            return Group::new("", vec![Row::new("Restoring…", "Mochi stops for a moment and comes back.")]);
        }
        let of = if backup.made.is_empty() { String::new() } else { format!(" of {}", backup.made) };
        let yes = button("Restore", Action::command("restore-yes"), true);
        let mut holds = Row::new("It replaces", "What you have now is kept in a file first.");
        holds.below = backup.holds().into_iter().map(|what| line(&capital(what))).collect();
        Group::new(
            "",
            vec![
                Row::new(
                    format!("Restore the backup{of}?"),
                    "Restore only a file you made: its pins, too, start programs.",
                ),
                holds,
                runs_row(&restoring.runs, restoring.page, "restore-next"),
                Row::new("", "").below(vec![Node::row([yes, button("Cancel", Action::command("restore-no"), false)])]),
            ],
        )
    }

    fn look(&self) -> Vec<Group> {
        let rows = |fields: &'static [Field]| {
            fields.iter().map(|field| self.field_row(Place::new(&["glaze"], field.key), field, 400.0)).collect()
        };
        let at = |key| fields::LOOK.iter().position(|field| field.key == key).unwrap_or(fields::LOOK.len());
        let (colours, rest) = fields::LOOK.split_at(at("radius"));
        let (shape, text) = rest.split_at(at("font") - colours.len());
        vec![Group::new("", rows(colours)), Group::new("Shape", rows(shape)), Group::new("Text and motion", rows(text))]
    }

    fn effects(&self) -> Vec<Group> {
        let bars = self.config.bar.keys().cloned().map(Target::Bar);
        let used: BTreeSet<_> =
            self.config.bar.values().flat_map(|bar| bar.bit_ids()).map(|id| id.get_ref().clone()).collect();
        let targets = [Target::Everything, Target::Blob, Target::Pop, Target::Puff]
            .into_iter()
            .chain(bars)
            .chain(used.into_iter().map(Target::Bit));
        let chips = targets.map(|target| {
            let name = target.name();
            chip(&name, format!("Effects of {name}"), command("target", target.id()), target == self.target)
        });
        let choose = Row::new("Change", "Everything, or one part of the shell on its own")
            .words("target effects bar bit blob pop puff")
            .below(vec![super::chips(chips.collect())]);
        let table = self.target.table();
        let table: Vec<&str> = table.iter().map(String::as_str).collect();
        let mut rows = Vec::new();
        if let Target::Bar(name) = &self.target
            && let Some(rail) = fields::BAR.iter().find(|field| field.key == "rail")
        {
            rows.push(self.field_row(Place::new(&["bar", name], rail.key), rail, 400.0));
        }
        rows.extend(self.rows(&table, fields::EFFECTS, 400.0));
        vec![Group::new("", vec![choose]), Group::new(self.target.name(), rows)]
    }

    fn flavours(&self, room: f32) -> Vec<Group> {
        if let Some(review) = &self.review {
            return vec![self.review_group(review)];
        }
        let base = &self.base;
        let current = base.flavour_name();
        let all = base.flavours();
        let previews = all.iter().map(|f| {
            let name = capital(&f.name);
            // Mochi reads no mochi.toml with a flavour that does not work.
            let config = f.alone().unwrap_or_default();
            let theme = self.theme_for(&config.glaze);
            Preview {
                palette: theme.palette,
                label: format!("Flavour: {name}"),
                name,
                action: command("flavour", &f.name),
                selected: f.name == current,
                desk: Some(Desk::new(&config, &theme)),
            }
        });
        let about = all.iter().find(|f| f.name == current).map(|f| f.description.clone()).unwrap_or_default();
        let names: Vec<&str> = all.iter().map(|f| f.name.as_str()).collect();
        let mut chosen = Row::new("Flavour", about).words(format!("theme look {}", names.join(" ")));
        chosen.previews = previews.collect();
        if !flavour::BUILT_IN.contains(&current) {
            chosen.control = Some(button("Remove", command("unflavour", current), false));
        }
        let mut rows = vec![chosen];
        let hidden = edits::overridden(&self.text, base);
        if !hidden.is_empty() {
            let keys: Vec<String> = hidden
                .iter()
                .map(|place| match place.path() {
                    [table] if table == "glaze" => place.key().to_string(),
                    path => format!("{} ({})", place.key(), path.join(".")),
                })
                .collect();
            rows.push(Row::new("Your own settings hide some of it", keys.join(", ")).control(button(
                &format!("Use {}'s", capital(current)),
                Action::command("flavour-look"),
                false,
            )));
        }
        let half = room.min(420.0) - 80.0;
        let mut export = Row::new("Share this look", "Writes a file others can import")
            .words("export flavour file")
            .below(vec![Node::row([
                self.add_field("export", "Name, e.g. my-look", half),
                button("Export", Action::command("save:export"), false),
            ])]);
        if let Some(saved) = &self.saved {
            export.below.push(Node::row([
                Node::text(saved.to_string_lossy()).tone(Tone::Muted).max_width(room - 90.0).into(),
                button("Show it", Action::command("show-saved"), false),
            ]));
        }
        let import = Row::new("Import a look", "Tune shows everything it would change and run before you say yes")
            .words("open flavour file")
            .below(vec![Node::row([
                self.add_field("import", "Path to a .toml file", half),
                button("Open", Action::command("save:import"), false),
            ])]);
        let colours = Row::new("These colours in other apps", "")
            .words("colors templates windows terminal vs code vscode theme scheme")
            .control(Node::row([
                button("Windows Terminal", Action::command("template-terminal"), false),
                button("VS Code", Action::command("template-vscode"), false),
            ]));
        vec![Group::new("", rows), Group::new("Share", vec![export, import, colours])]
    }

    /// What an opened flavour file would change and run, with Import and Cancel.
    fn review_group(&self, review: &super::Review) -> Group {
        let f = &review.flavour;
        let tables: Vec<&str> = f.changes.keys().map(String::as_str).collect();
        let changes = if tables.is_empty() { "nothing".to_string() } else { tables.join(", ") };
        let runs = runs_row(&review.runs, review.page, "review-next");
        let mut rows = vec![
            Row::new(format!("Import the flavour {}?", capital(&f.name)), &f.description),
            Row::new("It changes", changes),
            runs,
        ];
        if review.replaces {
            rows.push(Row::new(format!("It replaces the {} you have", capital(&f.name)), ""));
        }
        let yes = button("Import and use", Action::command("import-yes"), true);
        rows.push(
            Row::new("", "").below(vec![Node::row([yes, button("Cancel", Action::command("import-no"), false)])]),
        );
        Group::new("", rows)
    }

    fn bar_section(&self, room: f32) -> Vec<Group> {
        let bars = self
            .config
            .bar
            .keys()
            .map(|name| chip(&capital(name), format!("Bar {name}"), command("bar", name), *name == self.bar));
        let mut which = Row::new("Bars", "Each has its own edge, screens and Bits").words("new second add");
        which.below = vec![chips(bars.collect())];
        if self.scope == Scope::Everyday {
            which.below.push(Node::row([
                self.add_field("new-bar", "Name, e.g. bottom", 160.0),
                button("Add a Bar", Action::command("save:new-bar"), false),
            ]));
            if self.config.bar.len() > 1 {
                let text = format!("Remove {}", capital(&self.bar));
                which.control = Some(button(&text, command("remove-bar", &self.bar), false));
            }
        }
        let vertical = self.config.bar.get(&self.bar).is_some_and(|bar| bar.edge.is_vertical());
        let mut rows = self.rows(&["bar", &self.bar], fields::BAR, room);
        // A side Bar is always as long as the screen.
        rows.retain(|row| !(vertical && row.words.ends_with("max_width")));
        let look = rows.split_off(if vertical { 3 } else { 4 });
        // With several Bars, say which one: a search shows these without the choice above.
        let several = self.config.bar.len() > 1;
        let of = |what: &str| if several { format!("{what} of {}", capital(&self.bar)) } else { what.into() };
        vec![
            Group::new("", vec![which]),
            Group::new(of("Layout"), vec![self.layout_row(room)]),
            Group::new(of("Size and place"), rows),
            Group::new(of("Look"), look),
        ]
    }

    /// A Bit's look with sample data, or its name.
    fn look_of(&self, id: &str) -> Node {
        self.looks.get(id).cloned().unwrap_or_else(|| Node::text(bit_name(id)).into())
    }

    /// What `adding` can still get, in columns, with a button to be done.
    fn offered(&self, to: &str, ids: impl Iterator<Item = String>, room: f32) -> Node {
        let width = tile_width(room - 20.0);
        let tiles = ids.map(|id| {
            let name = bit_name(&id);
            let face = vec![
                Node::icon_sized(glyph::ADD, TextSize::Caption, Tone::Accent),
                Node::text(&name).max_width(width - 40.0).into(),
            ];
            let face = Node::Row { children: face, gap: Some(CHIPS) };
            tile(width, face, format!("Add {name} to {to}"), command("put", &id), None)
        });
        let title = super::lane(room - 80.0, Node::text(format!("Add to {to}")).bold().into());
        let head =
            Node::Row { children: vec![title, button("Done", Action::command("added"), false)], gap: Some(CHIPS) };
        let children = vec![head, chips(tiles.collect())];
        Node::card(Node::Column { children, gap: Some(10.0), align: mochi_ui::Align::Start })
    }

    fn layout_row(&self, room: f32) -> Row {
        let zones = edits::zones(&self.config, &self.bar);
        let mut below = Vec::new();
        for (z, ids) in zones.iter().enumerate() {
            let mut lane: Vec<Node> = ids
                .iter()
                .enumerate()
                .map(|(i, id)| {
                    let chosen = self.selected == Some(Spot::Bar(z, i));
                    let state = if chosen { ItemState::Active } else { ItemState::Plain };
                    let label = format!("{} in {}", bit_name(id), ZONES[z]);
                    Node::raised(Node::item(padded(self.look_of(id)), Spot::Bar(z, i).key(), label, state))
                })
                .collect();
            lane.push(self.end_of(Spot::Bar(z, usize::MAX), &format!("the {}", ZONES[z])));
            let name = super::lane(50.0, Node::text(capital(ZONES[z])).tone(Tone::Muted).into());
            below.push(Node::Row { children: vec![name, chips(lane)], gap: Some(CHIPS) });
        }
        if let Some(Spot::Bar(z, i)) = self.selected
            && let Some(id) = zones[z].get(i)
        {
            let mut row = vec![Node::text(bit_name(id)).bold().max_width(150.0).into()];
            for (direction, icon, word) in [(-1, glyph::CHEVRON_LEFT, "left"), (1, glyph::CHEVRON_RIGHT, "right")] {
                if edits::step(&zones, (z, i), direction).is_some() {
                    row.push(icon_button(icon, format!("Move {id} {word}"), command("step", direction.to_string())));
                }
            }
            row.push(button("Remove", Action::command("unplace"), false));
            if id != BLOB {
                row.push(button("Options", command("bit", id), false));
            }
            below.push(Node::card(Node::row(row)));
        }
        if let Some(Spot::Bar(zone, _)) = self.adding {
            let placed: Vec<&String> = zones.iter().flatten().collect();
            // The Blob has one place, which may be on another Bar.
            let blob = edits::blob_bar(&self.config).is_none().then(|| BLOB.to_string());
            let left = blob.into_iter().chain(self.bit_ids()).filter(|id| !placed.contains(&id) && id != "home");
            below.push(self.offered(&format!("the {}", ZONES[zone]), left, room));
        }
        let places: Vec<Place> = ZONES.iter().map(|zone| Place::new(&["bar", &self.bar], zone)).collect();
        let help = "Drag a Bit to another place, click it to move or remove it, or add one with +";
        let mut row = Row::new("What is where", help)
            .words("bar layout zones left centre right order bits add remove")
            .below(below);
        row.reset = self.reset_all(&places);
        row
    }

    fn reset_all(&self, places: &[Place]) -> Option<Action> {
        let written = places.iter().any(|place| edits::written(&self.text, &self.scope, place));
        let ids: Vec<String> = places.iter().map(Place::id).collect();
        written.then(|| command("reset", ids.join(&SEP.to_string())))
    }

    fn blob_section(&self, room: f32) -> Vec<Group> {
        let config = &self.config;
        let bar = edits::blob_bar(config);
        let help = match bar {
            Some(name) if config.bar.len() > 1 => format!("The island in the middle; it sits in the Bar {name}"),
            _ => "The island in the middle of the Bar".to_string(),
        };
        let on = Row::new("Blob", help).words("island on off").control(Node::Switch {
            on: bar.is_some(),
            action: command("place", args(&[BLOB, if bar.is_some() { "off" } else { "on" }])),
            label: "Blob".into(),
        });
        let side = config.bar.values().any(|bar| bar.has_blob() && bar.edge.is_vertical());
        let mut rows = self.rows(&["blob"], fields::BLOB, room);
        let of = |key: &str| fields::BLOB.iter().position(|field| field.key == key).unwrap_or(0);
        let news = rows.split_off(of("peek"));
        let rest = rows.split_off(of("rest"));
        if !side {
            rows.remove(of("edge"));
        }
        let mut out = vec![
            Group::new("", vec![on]),
            Group::new("Tabs", vec![self.tabs_row(room)]),
            Group::new("Look", rows),
            Group::new("At rest", rest),
            Group::new("Opening and news", news),
        ];
        if config.blob.style == BlobStyle::Hidden {
            out.remove(3);
        }
        out
    }

    fn tabs_row(&self, room: f32) -> Row {
        let blob = &self.config.blob;
        let tabs = edits::ids(&blob.bits);
        let (first, quiet) = (edits::ids(&blob.priority), edits::ids(&blob.mute));
        let mut items: Vec<Node> = tabs
            .iter()
            .enumerate()
            .map(|(i, id)| {
                let state = if self.selected == Some(Spot::Tab(i)) { ItemState::Active } else { ItemState::Plain };
                let mut face = vec![Node::text(bit_name(id)).into()];
                if quiet.contains(id) {
                    face.push(Node::icon_sized(glyph::BELL_OFF, TextSize::Caption, Tone::Muted));
                } else if first.contains(id) {
                    face.push(Node::icon_sized(glyph::ARROW_UP, TextSize::Caption, Tone::Accent));
                }
                let label = format!("{} tab", bit_name(id));
                Node::raised(Node::item(padded(Node::row(face)), Spot::Tab(i).key(), label, state))
            })
            .collect();
        items.push(self.end_of(Spot::Tab(usize::MAX), "the tabs"));
        let mut below = vec![chips(items)];
        if let Some(Spot::Tab(i)) = self.selected
            && let Some(id) = tabs.get(i)
        {
            let mut row = vec![Node::text(bit_name(id)).bold().max_width(150.0).into()];
            for (direction, icon, word) in [(-1, glyph::CHEVRON_LEFT, "left"), (1, glyph::CHEVRON_RIGHT, "right")] {
                if (0..tabs.len() as i32).contains(&(i as i32 + direction)) {
                    row.push(icon_button(icon, format!("Move {id} {word}"), command("step", direction.to_string())));
                }
            }
            let list = |key: &str| Place::new(&["blob"], key).id();
            row.push(chip(
                "Goes first",
                format!("{id} goes first when several things run"),
                command("member", args(&[&list("priority"), id])),
                first.contains(id),
            ));
            row.push(chip(
                "Quiet",
                format!("{id} shows no activity or news"),
                command("member", args(&[&list("mute"), id])),
                quiet.contains(id),
            ));
            row.push(button("Remove", Action::command("unplace"), false));
            row.push(button("Options", command("bit", id), false));
            below.push(Node::card(chips(row)));
        }
        if let Some(Spot::Tab(_)) = self.adding {
            below.push(self.offered("the Blob", self.bit_ids().filter(|id| !tabs.contains(id)), room));
        }
        let places = ["bits", "priority", "mute"].map(|key| Place::new(&["blob"], key));
        let help = "Drag a tab to another place, click it for more, or add one with +";
        let mut row =
            Row::new("What it holds", help).words("blob tabs bits order priority mute quiet first").below(below);
        row.reset = self.reset_all(&places);
        row
    }

    /// Every Bit there is: Mochi's own kinds, then those of the user's own.
    pub(super) fn bit_ids(&self) -> impl Iterator<Item = String> {
        let own = self.config.bit.keys().filter(|id| !KINDS.iter().any(|kind| kind.name == *id));
        KINDS.iter().map(|kind| kind.name.to_string()).filter(|name| !needs_setup(name)).chain(own.cloned())
    }

    /// The place after the last item of a zone or the tabs: things are dropped, moved or added there.
    fn end_of(&self, spot: Spot, of: &str) -> Node {
        let (face, label) = if self.selected.is_some_and(|now| now.beside(spot)) {
            (Node::text("Move here").tone(Tone::Accent).into(), format!("Move to the end of {of}"))
        } else {
            (Node::icon_sized(glyph::ADD, TextSize::Caption, Tone::Accent), format!("Add to {of}"))
        };
        let state = if self.adding == Some(spot) { ItemState::Active } else { ItemState::Plain };
        Node::item(padded(face), spot.key(), label, state)
    }

    fn uses(&self, id: &str) -> (bool, bool) {
        let bar = self.config.bar.values().any(|bar| bar.bit_ids().any(|other| other.get_ref() == id));
        (bar, self.config.blob.bits.iter().any(|other| other.get_ref() == id))
    }

    fn bits_section(&self, room: f32) -> Vec<Group> {
        if let Some(bit) = &self.bit {
            let mut groups = self.bit_groups(bit, room);
            // The page is named after it already.
            groups[0].title.clear();
            return groups;
        }
        let (used, spare): (Vec<String>, Vec<String>) = self.bit_ids().partition(|id| {
            let (bar, blob) = self.uses(id);
            bar || blob
        });
        let width = tile_width(room);
        let tiles = |ids: &[String]| {
            let tiles = ids.iter().map(|id| {
                let name = bit_name(id);
                let mut lines = vec![Node::text(&name).max_width(width - 16.0).into()];
                let place = match self.uses(id) {
                    (true, true) => "Bar and Blob",
                    (true, false) => "Bar",
                    (false, true) => "Blob",
                    (false, false) => "",
                };
                if !place.is_empty() {
                    lines.push(Node::text(place).size(TextSize::Caption).tone(Tone::Muted).into());
                }
                let face = Node::Column { children: lines, gap: Some(1.0), align: mochi_ui::Align::Start };
                tile(width, face, format!("Options of {name}"), command("bit", id), None)
            });
            vec![chips(tiles.collect())]
        };
        let mut out = vec![Group::new(
            "",
            vec![
                Row::new("In use", "Click one for its options").words("bits widgets").below(tiles(&used)),
                Row::new("Not in use", "Click one to see it and switch it on")
                    .words("bits widgets")
                    .below(tiles(&spare)),
            ],
        )];
        if self.scope == Scope::Everyday {
            let kinds = NEW_BITS.iter().map(|(id, words, _)| {
                chip(words, format!("New Bit from: {words}"), command("new-kind", *id), *id == self.new_kind)
            });
            let mut fields = vec![self.add_field("new-bit", "Name, e.g. vpn", 130.0)];
            if let Some((_, _, hint)) = NEW_BITS.iter().find(|(id, _, hint)| *id == self.new_kind && !hint.is_empty()) {
                fields.push(self.add_field("new-source", hint, room - 130.0 - END - 2.0 * CHIPS));
            }
            fields.push(button("Add", Action::command("save:new-bit"), false));
            out.push(Group::new(
                "A Bit of your own",
                vec![
                    Row::new(
                        "Shows",
                        "What a command, a file or a web address says, or another of Mochi's Bits with its own options",
                    )
                    .words("new custom bit command file url add")
                    .below(vec![chips(kinds.collect()), Node::Row { children: fields, gap: Some(CHIPS) }]),
                ],
            ));
        }
        out
    }

    /// Where a Bit is, and its options.
    pub(super) fn bit_groups(&self, id: &str, room: f32) -> Vec<Group> {
        let kind = self.kind_of(id);
        let name = bit_name(id);
        let about = KINDS.iter().find(|k| k.name == kind).map_or("", |k| k.summary);
        let (bar, blob) = self.uses(id);
        let look = Node::card(self.look_of(id));
        let mut rows = vec![Row::new("", about).words(format!("{id} {kind}")).below(vec![look])];
        if id != "home" {
            let help = if self.config.bar.len() > 1 { format!("The Bar {}", self.bar) } else { String::new() };
            let here = self.config.bar.get(&self.bar).is_some_and(|b| b.bit_ids().any(|other| other.get_ref() == id));
            rows.push(Row::new("On the Bar", help).words(id).control(Node::Switch {
                on: here,
                action: command("place", args(&[id, if here { "off" } else { "on" }])),
                label: format!("{name} on the Bar"),
            }));
        }
        rows.push(Row::new("In the Blob", "As a tab, with what it has to say").words(id).control(Node::Switch {
            on: blob,
            action: command("tab", args(&[id, if blob { "off" } else { "on" }])),
            label: format!("{name} in the Blob"),
        }));
        let options = fields::of_bit(&kind);
        rows.extend(self.rows(&["bit", id], options, room));
        if self.scope == Scope::Everyday && self.base.bit.contains_key(id) && !KINDS.iter().any(|k| k.name == id) {
            let remove = button("Remove", command("remove-bit", id), false);
            rows.push(Row::new("Remove this Bit", "With its options and shortcuts").control(remove));
        }
        let mut out = vec![Group::new(&name, rows)];
        if bar && id != "home" {
            let mut clicks = self.rows(&["bit", id], fields::CLICKS, room);
            clicks[0].help =
                "A command, a link, a settings page or a command line, instead of what the Bit does by itself".into();
            out.push(Group::new(format!("What clicks on {name} do"), clicks));
        }
        out
    }

    fn mods_section(&self) -> Vec<Group> {
        let help = "Each Mod is a folder in it. Put in only what you got from someone you trust";
        let open = button("Open the folder", Action::command("mod-folder"), false);
        let mut first = vec![Row::new("Mods folder", help).words("mods plugins extensions add install").control(open)];
        if self.mods.is_empty() {
            first.push(Row::new("There are no Mods yet", ""));
        }
        std::iter::once(Group::new("", first)).chain(self.mods.iter().map(|found| self.mod_group(found))).collect()
    }

    /// A Mod: what it asks to do before it may, and how it is doing once it does.
    fn mod_group(&self, found: &Found) -> Group {
        let name = found.name.as_str();
        let manifest = match &found.manifest {
            Ok(manifest) => manifest,
            Err(why) => return Group::new(name, vec![Row::new("It cannot run", why)]),
        };
        let allowed = found.allowed();
        let version = if manifest.version.is_empty() { String::new() } else { format!(" {}", manifest.version) };
        let mut rows = vec![Row::new(format!("{name}{version}"), &manifest.description).words("mod plugin")];
        if !allowed && found.agreed.is_some() {
            let help = "It asks for something else than what you allowed before, so it is off until you look at it";
            rows.push(Row::new("It has changed", help));
        }
        let terms = &manifest.terms;
        let mut may: Vec<Node> = terms.allows().iter().map(|allows| line(allows)).collect();
        if may.is_empty() {
            may.push(line("Nothing but show its Bit"));
        }
        let never = "It never gets at your files, the clipboard's text, the screen, other windows or other programs";
        rows.push(Row::new(if allowed { "It may" } else { "It asks to" }, never).below(may));
        rows.push(Row::new("It runs", format!("{}, with at most {} MB of memory", terms.line(), terms.memory)));
        let switch = if allowed {
            button("Switch off", command("mod-refuse", name), false)
        } else {
            button("Allow this and switch it on", command("mod-allow", name), true)
        };
        rows.push(Row::new(if allowed { "Switched on" } else { "Switched off" }, "").control(switch));
        let mut bits = self.bits_of(name).peekable();
        if allowed && bits.peek().is_none() {
            let add = button("Add it to the Bar", command("mod-add", name), true);
            rows.push(Row::new("It has no Bit yet", "Once it has one, Bits can put it in the Blob").control(add));
        }
        for id in bits {
            let report = self.running.iter().find(|report| report.bit == *id && report.name == name);
            let options = button("Options", command("bit", id), false);
            let log = report.map(|_| button("Log", command("mod-log", id), false));
            let buttons = Node::row(std::iter::once(options).chain(log));
            rows.push(Row::new(bit_name(id), doing(report)).words(id).control(buttons));
        }
        Group::new(&manifest.title, rows)
    }

    fn pop(&self, room: f32) -> Vec<Group> {
        let mut rows = self.rows(&["pop"], fields::POP, room);
        let web = fields::POP.iter().position(|field| field.key == "search").unwrap_or(rows.len());
        let own = rows.split_off(web);
        vec![Group::new("", rows), Group::new("Web, snippets and scripts", own)]
    }

    fn windows(&self, room: f32) -> Vec<Group> {
        let mut snap = self.rows(&["snap"], fields::SNAP, room);
        snap.push(self.snap_layouts(room));
        vec![
            Group::new("Alt+Tab", self.rows(&["flip"], fields::FLIP, room)),
            Group::new("Win+Tab", self.rows(&["spread"], fields::SPREAD, room)),
            Group::new("Zones", snap),
        ]
    }

    /// Snap's layouts of the user's own, zone by zone.
    fn snap_layouts(&self, room: f32) -> Row {
        let third = (room - END - 3.0 * CHIPS) / 3.0;
        let mut below = Vec::new();
        for name in self.config.snap.layouts.keys() {
            let mut path: Vec<String> = ["snap", "layouts"].map(String::from).into();
            path.push(name.clone());
            below.push(Node::text(capital(name)).bold().into());
            for (zone, place) in self.table(&path) {
                let id = Place([path.clone(), vec![zone.clone()]].concat()).id();
                let children = vec![
                    super::lane(2.0 * third + CHIPS, Node::text(&zone).max_width(2.0 * third).into()),
                    self.text_field_in(&id, &place, "0 0 50 100", third),
                    icon_button(glyph::CLOSE, format!("Remove {zone}"), command("unmap", &id)),
                ];
                below.push(Node::Row { children, gap: Some(CHIPS) });
            }
        }
        below.push(Node::Row {
            children: vec![
                self.add_field("zone-layout", "Layout, e.g. coding", third),
                self.add_field("zone-name", "Zone, e.g. editor", third),
                self.add_field("zone-place", "0 0 65 100", third),
                button("Add", Action::command("save:zone-place"), false),
            ],
            gap: Some(CHIPS),
        });
        let help = "Each zone has a name and its left, top, width and height in percent of the screen";
        Row::new("Zones of your own", help).words("snap layouts custom").below(below)
    }

    fn shortcuts(&self, room: f32) -> Vec<Group> {
        let mut rows = Vec::new();
        for (name, saved) in edits::shortcuts(&self.config) {
            let about = BUILT_IN.iter().find(|(n, _)| n == name).map_or(name.as_str(), |(_, about)| about);
            let remove = command("unkey", name);
            let children = vec![
                self.text_field_in(&format!("key{SEP}{name}"), saved.get_ref(), "Shortcut", 170.0),
                icon_button(glyph::CLOSE, format!("Remove the shortcut for {name}"), remove),
            ];
            // What it does in a few words; the command below it is what mochi.toml and `mochi run` call it.
            let title = about.split([',', ';']).next().unwrap_or(about);
            let mut row = Row::new(title, if about == name { "" } else { name })
                .words(format!("shortcut keys hotkey {} {about}", saved.get_ref()))
                .control(Node::Row { children, gap: Some(2.0) });
            if edits::reset_shortcut(&self.text, &self.base, &self.config, &self.scope, name).is_some() {
                row.reset = Some(command("reset-key", name));
            }
            rows.push(row);
        }
        if rows.is_empty() {
            rows.push(Row::new("No shortcuts", "").words("keys hotkey"));
        }
        let width = (room - END - 2.0 * CHIPS) / 2.0;
        let mut add = Row::new("Add one", "Any command `mochi commands` lists, such as tune.open or bit.clock.open")
            .words("new shortcut keys hotkey command")
            .below(vec![Node::Row {
                children: vec![
                    self.add_field("new-command", "Command", width),
                    self.add_field("new-keys", "Keys, e.g. Win+Alt+T", width),
                    button("Add", Action::command("save:new-keys"), false),
                ],
                gap: Some(CHIPS),
            }]);
        if edits::reset_shortcuts(&self.text, &self.scope).is_some() {
            add.control = Some(button("Reset them all", Action::command("reset-keys"), false));
        }
        vec![Group::new("", rows), Group::new("", vec![add])]
    }

    fn profiles(&self, room: f32) -> Vec<Group> {
        let mut out = Vec::new();
        for profile in self.base.profiles() {
            let name = profile.name.as_str();
            let editing = self.scope == Scope::Profile(name.to_string());
            let edit = if editing { "Editing" } else { "Change its settings" };
            let buttons = vec![
                chip(edit, format!("Change the settings of {name}"), command("scope", name), editing),
                button("Remove", command("unprofile", name), false),
            ];
            let mut rows = vec![
                Row::new("When it applies", profile.summary())
                    .words(format!("profile {name}"))
                    .control(Node::Row { children: buttons, gap: Some(CHIPS) }),
            ];
            rows.extend(self.rows(&["profile", name], fields::PROFILE, room));
            out.push(Group::new(capital(name), rows));
        }
        let half = (room - 6.0) / 2.0;
        let field = |key: &str, hint: &str| self.add_field(key, hint, half);
        let pair = |a, b| Node::Row { children: vec![a, b], gap: Some(6.0) };
        let mut add = Row::new("New profile", "Fill in only the conditions it needs; all of them have to hold")
            .words("add screens time apps condition");
        add.below = vec![
            pair(field("profile-name", "Name, e.g. laptop"), field("profile-screens", "Screens, e.g. 1")),
            pair(field("profile-time", "Time, e.g. 09:00-17:00"), field("profile-apps", "Apps, e.g. code, teams")),
            button("Add", Action::command("save:profile-name"), false),
        ];
        out.push(Group::new("", vec![add]));
        out
    }
}

/// How a Mod's Bit is doing, in a sentence.
fn doing(report: Option<&Report>) -> String {
    let Some(report) = report else { return "Not on screen, so it is not running".into() };
    let memory = report.memory.map(|bytes| format!(", with {} MB of memory", bytes.div_ceil(1024 * 1024)));
    match report.status.as_str() {
        "running" => format!("Running{}", memory.unwrap_or_default()),
        "starting" => "Starting".into(),
        "waiting" => "Waiting for you to switch the Mod on".into(),
        "again" => format!("Stopped, and about to start again: {}", report.why),
        "off" => format!("Off after breaking four times; Start again is in the Bit. The last time: {}", report.why),
        _ => report.why.clone(),
    }
}

/// Mods in every state, for `samples`.
pub(super) fn sample_mods() -> (Vec<Found>, Vec<Report>) {
    let manifest = |text: &str| Manifest::parse(text).expect("a sample Mod");
    let builds = manifest(concat!(
        "protocol = 1\ntitle = \"Builds\"\nversion = \"1.2.0\"\nprogram = '%ProgramFiles%\\nodejs\\node.exe'\n",
        "description = \"Shows how your builds are doing\"\nargs = [\"main.js\"]\nmemory = 128\n",
        "[permissions]\ninternet = true\nlinks = true\n"
    ));
    let words = manifest(concat!(
        "protocol = 1\ntitle = \"Words\"\nprogram = 'python\\python.exe'\nargs = [\"main.py\"]\n",
        "description = \"Changes a text into others\"\n[permissions]\ncommands = [\"text.copy\"]\n"
    ));
    let found = |name: &str, manifest: &Manifest, allowed: bool| Found {
        name: name.into(),
        manifest: Ok(manifest.clone()),
        agreed: allowed.then(|| manifest.terms.clone()),
    };
    let broken =
        Found { name: "tides".into(), manifest: Err("mod.toml, line 3: missing field `program`".into()), agreed: None };
    let report = Report {
        bit: "builds".into(),
        name: "builds".into(),
        status: "running".into(),
        why: String::new(),
        memory: Some(38 << 20),
    };
    (vec![found("builds", &builds, true), broken, found("words", &words, false)], vec![report])
}

/// `node` with the room at its sides that a pill has.
fn padded(node: Node) -> Node {
    Node::Row { children: vec![Node::Spacer(5.0), node, Node::Spacer(5.0)], gap: Some(0.0) }
}

/// A value as a control shows it.
pub(super) fn shown(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => value_text(other).trim_end_matches(".0").to_string(),
    }
}

/// A page of everything a flavour or a backup would run or reach, with a button for the next one.
fn runs_row(runs: &[String], page: usize, next: &str) -> Row {
    if runs.is_empty() {
        return Row::new("It runs no commands and reaches no addresses", "");
    }
    let mut row = Row::new(format!("Everything it would run or reach ({})", runs.len()), "");
    row.below = runs.iter().skip(page * RUNS_PAGE).take(RUNS_PAGE).map(|run| line(run)).collect();
    let pages = runs.len().div_ceil(RUNS_PAGE);
    if pages > 1 {
        row.control = Some(button(&format!("Page {} of {pages}: next", page + 1), Action::command(next), false));
    }
    row
}

pub(super) fn strings(value: Option<&Value>) -> Vec<String> {
    value.and_then(Value::as_array).into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect()
}

/// An entry of a list as it is typed: its text, or `Ana = Lisbon` for a place with a name of its own.
fn word(value: &Value) -> String {
    let text = |key: &str| value.get(key).and_then(Value::as_str);
    match (text("name"), text("zone")) {
        (Some(name), Some(zone)) => format!("{name} = {zone}"),
        _ => shown(value),
    }
}

/// `word` read back, as a TOML literal.
pub(super) fn word_literal(place: &Place, text: &str) -> String {
    match text.split_once('=') {
        Some((name, zone)) if place.key() == "places" => {
            format!("{{ name = {}, zone = {} }}", edit::string(name.trim()), edit::string(zone.trim()))
        }
        _ => edit::string(text),
    }
}
