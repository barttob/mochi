//! Tune's window, tested without one: changes on files in a temporary folder, and every section laid out.

use mochi_ui::{DrawOp, Font, RectF};

use super::*;
use crate::TUNE;

/// Every character is half the font size wide, as in mochi-ui's layout tests; lines are 1.3 times the size.
struct FixedMeasure;

impl Measure for FixedMeasure {
    fn text(&self, text: &str, font: &Font) -> (f32, f32) {
        (text.chars().count() as f32 * font.size * 0.5, font.size * 1.3)
    }
}

const WIDTH: f32 = TUNE.min_width - 2.0 * PAD;
const HEIGHT: f32 = TUNE.min_height - 2.0 * PAD;

/// A Tune on its own mochi.toml, in a temporary folder that goes with it.
struct Test(Settings);

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0.path.parent().unwrap());
    }
}

impl std::ops::Deref for Test {
    type Target = Settings;
    fn deref(&self) -> &Settings {
        &self.0
    }
}

impl std::ops::DerefMut for Test {
    fn deref_mut(&mut self) -> &mut Settings {
        &mut self.0
    }
}

fn on_file(name: &str, text: &str) -> Test {
    let dir = std::env::temp_dir().join(format!("mochi-tune-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("mochi.toml");
    std::fs::write(&path, text).unwrap();
    let dark = mochi_glaze::Scheme::Dark;
    let themes = move |_: &GlazeConfig, wallpaper: Option<[Rgba; 2]>| {
        let plain = Palette::new(dark, Rgba::rgb(76, 194, 255));
        let palette = wallpaper.map_or(plain, |[main, _]| Palette::toned(dark, main));
        Theme { palette, wash: wallpaper, ..Theme::default() }
    };
    let mut s = Settings::new(path, LocaleNames::english(), Box::new(themes));
    s.take(text.to_string());
    Test(s)
}

impl Test {
    fn file(&self) -> String {
        std::fs::read_to_string(&self.path).unwrap()
    }

    fn run(&mut self, name: &str, parts: &[&str]) {
        self.act(Invocation::with_arg(name, args(parts)));
    }

    fn pick(&mut self, table: &[&str], key: &str, value: &str) {
        self.run("pick", &[&Place::new(table, key).id(), value]);
    }

    fn type_in(&mut self, field: &str, text: &str) {
        self.act(Invocation::with_arg(format!("draft:{field}"), text));
    }

    fn enter(&mut self, field: &str) {
        self.act(Invocation::new(format!("save:{field}")));
    }

    fn lay(&self) -> Laid {
        lay_out(&self.0, WIDTH, HEIGHT, &Theme::default(), &FixedMeasure).0
    }

    fn shown(&self, table: &[&str], key: &str) -> String {
        let place = Place::new(table, key);
        let field = fields::find(&place.0, |id| self.kind_of(id)).unwrap();
        self.value(&place, field).as_ref().map(shown).unwrap_or_default()
    }
}

/// Presses the control `label`, as a click on it would.
fn press(s: &mut Test, label: &str) {
    let laid = s.lay();
    let hit = laid.hits.iter().find(|hit| hit.label == label);
    let hit =
        hit.unwrap_or_else(|| panic!("no {label} among {:?}", laid.hits.iter().map(|h| &h.label).collect::<Vec<_>>()));
    let HitTarget::Action(Action::Command(invocation)) = hit.target.clone() else { panic!("{label} is no button") };
    s.act(invocation);
}

#[test]
fn the_first_change_writes_a_commented_file() {
    let mut s = on_file("first", "");
    std::fs::remove_file(&s.path).unwrap();
    s.reload(true);
    s.pick(&["glaze"], "motion", "false");
    s.type_in("new-command", "tune.open");
    s.type_in("new-keys", "Win+Alt+T");
    s.enter("new-keys");
    assert_eq!(s.message, None);
    let text = s.file();
    assert!(text.contains("animations off\nmotion = false\n"), "{text}");
    let config = Config::parse(&text).unwrap();
    assert!(!config.glaze.motion);
    assert_eq!(config.keys.len(), Config::default().keys.len() + 1, "the default shortcuts stay");
    s.run("reset-keys", &[]);
    assert_eq!(Config::parse(&s.file()).unwrap().keys, Config::default().keys);
    assert!(s.file().contains("# [bit.pings]"));
}

/// Every option of every section can be changed on the file an install writes, and comes back with Reset.
#[test]
fn every_option_can_be_changed_and_reset() {
    let mut s = on_file("all", TEMPLATE);
    let tables: [(&[&str], &[Field]); 13] = [
        (&["glaze"], fields::LOOK),
        (&["glaze"], fields::EFFECTS),
        (&["glaze", "bit", "clock"], fields::EFFECTS),
        (&["bar", "main"], fields::BAR),
        (&["blob"], fields::BLOB),
        (&["puff"], fields::PUFF),
        (&["pop"], fields::POP),
        (&["box"], fields::BOX),
        (&["flip"], fields::FLIP),
        (&["spread"], fields::SPREAD),
        (&["snap"], fields::SNAP),
        (&["fresh"], fields::FRESH),
        (&["bit", "clock"], fields::CLICKS),
    ];
    let bits = KINDS.iter().map(|kind| (vec!["bit", kind.name], fields::of_bit(kind.name)));
    let tables = tables.into_iter().map(|(table, fields)| (table.to_vec(), fields)).chain(bits);
    for (table, field) in tables.flat_map(|(table, fields)| fields.iter().map(move |field| (table.clone(), field))) {
        if table.get(1).is_some_and(|kind| needs_setup(kind)) {
            continue;
        }
        let at = format!("{table:?} {}", field.key);
        let (id, before) = (Place::new(&table, field.key).id(), s.shown(&table, field.key));
        let value = match field.kind {
            Kind::Switch => (before != "true").to_string(),
            Kind::Pick(options) | Kind::Colour(options) => {
                options.iter().rev().find(|(value, _)| *value != before).map_or("#3366cc", |(value, _)| value).into()
            }
            Kind::Number { min, max, .. } => if before == max.to_string() { min } else { max }.to_string(),
            Kind::Text(hint) if hint != before => hint.to_string(),
            Kind::Text(_) => match field.key {
                "delay" => "0ms".into(),
                "every" => "45m".into(),
                _ => "9s".replace("9s", if table[0] == "bit" { "9m" } else { "9s" }),
            },
            Kind::Choose(fields::Source::Rest) => "line".into(),
            Kind::Choose(fields::Source::WebKeyword) => String::new(),
            Kind::Choose(fields::Source::SnapLayout) => "thirds".into(),
            Kind::Choose(fields::Source::WindowSet) => "Work".into(),
            Kind::Font => "Arial".into(),
            Kind::Several(_) | Kind::Words(_) | Kind::Map(..) | Kind::Tiles => continue,
        };
        s.run("pick", &[&id, &value]);
        assert_eq!(s.message, None, "{at} = {value}");
        assert_eq!(s.shown(&table, field.key), value, "{at}");
        s.run("reset", &[&id]);
        assert_eq!(s.message, None, "{at}");
        assert_eq!(s.shown(&table, field.key), before, "{at} after Reset");
    }
}

#[test]
fn a_profile_gets_saved_windows() {
    let mut s = on_file("windows", "[profile.desk]\nscreens = 2\n[profile.code]\napps = [\"code\"]\n");
    s.sets = vec!["Work".into()];
    s.section = Section::Profiles;
    let texts = |s: &Test| format!("{:?}", s.lay().hits);
    assert!(texts(&s).contains("Work"), "the saved sets are offered");
    s.pick(&["profile", "desk"], "windows", "Work");
    assert_eq!((s.message.clone(), s.shown(&["profile", "desk"], "windows").as_str()), (None, "Work"));
    s.pick(&["profile", "desk"], "windows", "");
    assert_eq!(s.message, None, "none can be chosen again");
    let before = s.file();
    s.pick(&["profile", "code"], "windows", "Work");
    assert!(s.message.as_ref().is_some_and(|m| m.contains("windows cannot go with apps")), "{:?}", s.message);
    assert_eq!(s.file(), before);
}

#[test]
fn a_backup_is_reviewed_before_it_is_restored() {
    let mut s = on_file("restore", "");
    s.section = Section::General;
    let settings: String = (0..30).map(|i| format!("[bit.b{i:02}]\non_click = \"tool{i}.exe\"\n")).collect();
    let text = |settings: &str| format!("backup = 1\nmade = \"2026-07-14\"\n[files]\n\"mochi.toml\" = {settings:?}\n");
    let backup = mochi_core::backup::Backup::read(&text(&settings)).unwrap();
    s.picked(Ok(Some(backup)));
    let shown = |s: &Test| format!("{:?}", s.lay().ops);
    assert!(shown(&s).contains("Restore the backup of 2026-07-14?"));
    assert!(shown(&s).contains("tool0.exe") && !shown(&s).contains("tool29.exe"));
    let pages = 30usize.div_ceil(super::RUNS_PAGE);
    (1..pages).for_each(|_| s.run("restore-next", &[]));
    assert!(shown(&s).contains("tool29.exe"), "every command can be read");
    s.run("restore-no", &[]);
    assert!(s.restoring.is_none() && s.file().is_empty(), "Cancel changes nothing");

    s.picked(Err("this is not a backup of Mochi".into()));
    assert!(s.restoring.is_none() && s.message.is_some());
    s.picked(Ok(None));
    assert!(s.restoring.is_none(), "no file was chosen");
}

/// A first change shows the Reset icon; the controls must stay under the pointer for the next click.
#[test]
fn a_change_moves_no_control() {
    let mut s = on_file("still", TEMPLATE);
    s.section = Section::Look;
    let places = |s: &Test| {
        let laid = s.lay();
        let hits = laid.hits.iter().filter(|hit| !hit.label.starts_with("Reset") && !hit.label.starts_with("Undo"));
        (laid.height, hits.map(|hit| (hit.label.clone(), hit.rect.y)).collect::<Vec<_>>())
    };
    let before = places(&s);
    s.run("pick", &[&Place::new(&["glaze"], "colour").id(), "dark"]);
    s.run("pick", &[&Place::new(&["glaze"], "gap").id(), "9"]);
    assert!(s.lay().hits.iter().any(|hit| hit.label.starts_with("Reset")));
    assert_eq!(places(&s), before);
}

#[test]
fn a_font_is_chosen_from_the_installed_ones() {
    let mut s = on_file("font", "[glaze]\nfont = \"georgia\"\n");
    s.section = Section::Look;
    let id = Place::new(&["glaze"], "font").id();
    let family = |name: &str, symbols| Family { name: name.into(), symbols };
    let fonts = vec![family("Arial", false), family("Georgia", false), family("Wingdings", true)];
    s.tx.send(Done::Fonts(id, Ok(fonts))).unwrap();
    s.woke();
    let menu = s.take_menu().unwrap();
    assert!(s.take_menu().is_none(), "opens once");
    let laid = s.lay();
    let button = laid.hits.iter().find(|hit| hit.target == HitTarget::Action(menu.anchor.clone())).unwrap();
    assert_eq!(button.label, "Font: georgia");
    assert_eq!(menu.chosen, Some(1), "whatever its case");
    assert_eq!(menu.choices[2].font, None, "a name in pictures cannot be read");
    let Action::Command(pick) = menu.choices[0].action.clone() else { panic!("a command") };
    s.act(pick);
    assert_eq!((s.message.as_deref(), s.config.glaze.font.as_str()), (None, "Arial"));
}

#[test]
fn lists_and_tables_gain_and_lose_entries() {
    let mut s = on_file("lists", "");
    let show = Place::new(&["puff"], "show").id();
    s.run("toggle", &[&show, "volume"]);
    assert!(!s.config.puff.show.iter().any(|kind| kind.get_ref() == "volume"), "{:?}", s.config.puff.show);
    s.run("toggle", &[&show, "volume"]);
    assert_eq!(s.config.puff.show.iter().map(|k| k.get_ref().as_str()).next(), Some("volume"), "in its usual place");

    let places = Place::new(&["bit", "world"], "places").id();
    let field = args(&["add", &places]);
    s.type_in(&field, "Ana = Lisbon");
    s.enter(&field);
    s.run("drop", &[&places, "0"]);
    assert_eq!(s.message, None);
    let world = "places = [\"New York\", \"Tokyo\", { name = \"Ana\", zone = \"Lisbon\" }]";
    assert!(s.file().contains(world), "{}", s.file());

    let web = Place::new(&["pop"], "web").id();
    s.type_in(&args(&["mapkey", &web]), "mdn");
    s.type_in(&args(&["maptext", &web]), "https://mdn.test/?q={query}");
    s.enter(&args(&["maptext", &web]));
    assert!(s.config.pop.web.contains_key("mdn") && s.config.pop.web.contains_key("yt"), "{:?}", s.config.pop.web);
    s.pick(&["pop", "web"], "mdn", "https://other.test/?q={query}");
    assert_eq!(s.config.pop.web["mdn"].get_ref(), "https://other.test/?q={query}");
    s.act(Invocation::with_arg("unmap", Place::new(&["pop", "web"], "yt").id()));
    assert!(!s.config.pop.web.contains_key("yt"));

    for (key, text) in [("name", "VPN"), ("glyph", "shield"), ("on", "rasdial Work")] {
        s.type_in(&args(&["tile", key]), text);
    }
    s.act(Invocation::with_arg("add-tile", Place::new(&["bit", "status"], "custom").id()));
    assert_eq!(s.message, None);
    assert!(
        s.file().contains("custom = [{ name = \"VPN\", glyph = \"shield\", on = \"rasdial Work\" }]"),
        "{}",
        s.file()
    );
    assert!(s.drafts.keys().all(|key| !key.starts_with("tile")));
}

#[test]
fn new_things_are_chosen_and_go_away_again() {
    let mut s = on_file("new", "");
    s.type_in("new-bar", "second");
    s.enter("new-bar");
    assert_eq!((s.message.as_deref(), s.bar.as_str(), s.config.bar.len()), (None, "second", 2));
    s.type_in("new-bit", "vpn");
    s.enter("new-bit");
    assert!(s.message.is_some(), "a command is needed");
    s.type_in("new-source", "vpn.cmd");
    s.enter("new-source");
    assert_eq!((s.message.as_deref(), s.bit.as_deref()), (None, Some("vpn")));
    assert_eq!(edits::zones(&s.config, "second")[2], ["vpn"]);
    s.pick(&["bit", "vpn"], "file", "C:\\status.txt");
    assert!(s.message.is_none() && !s.file().contains("vpn.cmd"), "{}", s.file());
    for (field, text) in [("zone-layout", "coding"), ("zone-name", "editor"), ("zone-place", "0 0 65 100")] {
        s.type_in(field, text);
    }
    s.enter("zone-place");
    s.pick(&["snap"], "layout", "coding");
    assert_eq!((s.message.as_deref(), s.config.snap.layout.get_ref().as_str()), (None, "coding"));
    s.run("remove-bit", &["vpn"]);
    s.run("remove-bar", &["second"]);
    assert_eq!((s.message.as_deref(), s.bar.as_str(), s.bit.as_deref()), (None, "main", None));
    assert!(!s.file().contains("vpn"), "{}", s.file());
}

#[test]
fn undo_and_redo_follow_the_file() {
    let mut s = on_file("undo", "# mine\n[glaze]\ncolour = \"dark\" # night\n");
    s.pick(&["glaze"], "colour", "light");
    s.pick(&["glaze"], "motion", "false");
    let both = s.file();
    assert!(both.contains("colour = \"light\" # night") && both.contains("motion = false"), "{both}");
    s.restore(false);
    assert!(!s.file().contains("motion"));
    s.restore(false);
    assert_eq!(s.file(), "# mine\n[glaze]\ncolour = \"dark\" # night\n", "back to the very same text");
    s.restore(true);
    s.restore(true);
    assert_eq!(s.file(), both);
    assert!(s.redo.is_empty() && s.undo.len() == 2);

    // A change made elsewhere ends the history rather than undo over it.
    std::fs::write(&s.path, "[glaze]\nradius = 4\n").unwrap();
    s.restore(false);
    assert_eq!(s.file(), "[glaze]\nradius = 4\n");
    assert!(s.undo.is_empty() && s.message.as_deref().is_some_and(|m| m.contains("outside Tune")));

    // A refused change is not a step.
    s.pick(&["blob"], "edge", "left");
    assert!(s.message.is_some() && s.undo.is_empty());
}

#[test]
fn search_finds_settings_in_every_section() {
    let mut s = on_file("search", "");
    let found = |s: &mut Test, query: &str| -> Vec<String> {
        s.query = query.into();
        s.results(500.0)
            .into_iter()
            .flat_map(|g| g.rows.into_iter().map(move |r| format!("{}: {}", g.title, r.title)))
            .collect()
    };
    assert_eq!(found(&mut s, "WALLPAPER colour"), ["Look: Colour"], "every word must match");
    assert_eq!(found(&mut s, "quiet_hours"), ["Bits  ›  Pings: Quiet hours"], "the name in mochi.toml works too");
    assert!(found(&mut s, "crash").contains(&"General  ›  Problems: Crash reports".to_string()));
    assert!(found(&mut s, "lyrics").contains(&"Bits  ›  Media: Lyrics".to_string()));
    assert!(found(&mut s, "Alt+Space").iter().any(|row| row.ends_with("Open Pop")));
    assert!(found(&mut s, "pop.open").iter().any(|row| row.ends_with("Open Pop")), "its name in mochi.toml works too");
    assert!(found(&mut s, "kumquat").is_empty());
}

#[test]
fn dragging_and_selecting_move_bits() {
    let mut s = on_file("layout", "");
    s.dropped("2:3", "0:0");
    assert_eq!(edits::zones(&s.config, "main")[0], ["clock", "launcher", "tasks"]);
    assert_eq!(s.selected, Some(Spot::Bar(0, 0)), "the moved Bit stays chosen");
    s.item("0:0");
    assert_eq!(s.selected, None, "choosing it again lets go");
    s.item("2:0");
    s.item(&Spot::Bar(0, usize::MAX).key());
    assert_eq!(edits::zones(&s.config, "main")[0], ["clock", "launcher", "tasks", "tray"]);
    assert_eq!(s.selected, Some(Spot::Bar(0, 3)));
    s.section = Section::Bar;
    press(&mut s, "Reset what is where");
    assert_eq!(edits::zones(&s.config, "main"), edits::zones(&Config::default(), "main"));

    let tabs = |s: &Test| edits::ids(&s.config.blob.bits);
    s.dropped("tab:5", "tab:0");
    assert_eq!(tabs(&s)[..2], ["pocket", "home"]);
    s.step(1);
    assert_eq!(tabs(&s)[..2], ["home", "pocket"]);
    s.section = Section::Blob;
    press(&mut s, "pocket goes first when several things run");
    assert_eq!(edits::ids(&s.config.blob.priority), ["pocket"]);
    assert_eq!(s.selected, Some(Spot::Tab(1)), "the tab stays chosen");
    s.unplace();
    assert!(!tabs(&s).contains(&"pocket".to_string()) && s.config.blob.priority.is_empty());
    s.dropped("tab:0", "2:0");
    assert_eq!(s.message, None, "a tab dropped on the Bar does nothing");
}

#[test]
fn a_bit_is_added_where_the_plus_was_pressed() {
    let mut s = on_file("adding", "");
    s.section = Section::Bar;
    let offers = |s: &Test| s.lay().hits.iter().filter(|hit| hit.label.starts_with("Add Weather")).count();
    assert_eq!(offers(&s), 0, "the list waits until it is asked for");
    s.item(&Spot::Bar(0, usize::MAX).key());
    press(&mut s, "Add Weather to the left");
    press(&mut s, "Add Notes to the left");
    assert_eq!(edits::zones(&s.config, "main")[0], ["launcher", "tasks", "weather", "notes"]);
    press(&mut s, "Done");
    assert_eq!((offers(&s), s.adding), (0, None));

    s.section = Section::Blob;
    s.item(&Spot::Tab(usize::MAX).key());
    press(&mut s, "Add Weather to the Blob");
    assert_eq!(edits::ids(&s.config.blob.bits).last().map(String::as_str), Some("weather"));
    s.item(&Spot::Tab(0).key());
    assert_eq!(s.adding, None, "choosing a tab ends adding");
}

#[test]
fn a_bit_has_a_page_and_a_way_back() {
    let mut s = on_file("bit-page", "");
    s.section = Section::Bits;
    press(&mut s, "Options of Weather");
    press(&mut s, "Weather on the Bar");
    assert!(edits::zones(&s.config, "main").concat().contains(&"weather".to_string()));
    assert_eq!(s.bit.as_deref(), Some("weather"), "a change stays on the page");
    press(&mut s, "All Bits");
    assert!(find(&s.lay(), "Options of Clock").is_some());
    s.act(Invocation::with_arg("bit", "clock"));
    s.key(VK_ESCAPE, Modifiers::default(), None);
    assert_eq!((s.section, s.bit.as_deref()), (Section::Bits, None));
}

#[test]
fn previews_show_each_bit_without_controls() {
    let s = on_file("looks", "");
    for kind in KINDS.iter().filter(|kind| !needs_setup(kind.name) && kind.name != "home") {
        let look = s.looks.get(kind.name).unwrap_or_else(|| panic!("{} has no look", kind.name));
        let laid = mochi_ui::layout(look, 400.0, &Theme::default(), &FixedMeasure);
        assert!(laid.width > 0.0, "{} shows something", kind.name);
        assert!(laid.hits.is_empty(), "{} has nothing to press in the preview", kind.name);
    }
}

#[test]
fn a_profile_is_edited_apart() {
    let mut s = on_file("profiles", "[glaze]\nblur = 12\n[glaze.pop]\nblur = 14\n");
    s.type_in("profile-name", "evening");
    s.type_in("profile-time", "20:00-07:00");
    s.enter("profile-name");
    assert_eq!(s.message, None);
    let blur = Place::new(&["glaze", "pop"], "blur").id();
    s.type_in(&blur, "33");
    s.run("scope", &["evening"]);
    assert!(s.drafts.is_empty(), "what was typed for the everyday settings does not leak");
    s.pick(&["glaze"], "colour", "dark");
    assert!(s.file().contains("[profile.evening.glaze]"), "{}", s.file());
    assert_eq!(
        (s.base.glaze.colour.get_ref().as_str(), s.config.glaze.colour.get_ref().as_str()),
        ("wallpaper", "dark")
    );
    s.pick(&["glaze"], "blur", "16");
    assert_eq!((s.shown(&["glaze", "pop"], "blur"), s.shown(&["glaze", "blob"], "blur")), ("14".into(), "16".into()));
    s.pick(&["profile", "evening"], "time", "19:00-07:00");
    assert!(s.message.is_none() && s.file().contains("time = \"19:00-07:00\""), "{}", s.file());
    assert_eq!(s.shown(&["profile", "evening"], "time"), "19:00-07:00");
    s.run("unprofile", &["evening"]);
    assert_eq!(s.scope, Scope::Everyday, "a removed profile is no longer edited");
}

#[test]
fn typed_values_are_saved_apart_and_bad_ones_refused() {
    let mut s = on_file("sizes", "[bar.main]\nthickness = 36 # keep\n");
    let (wide, thick) =
        (Place::new(&["bar", "main"], "max_width").id(), Place::new(&["bar", "main"], "thickness").id());
    s.type_in(&wide, " 1580 ");
    s.type_in(&thick, "41.5");
    assert_eq!(s.file(), "[bar.main]\nthickness = 36 # keep\n");
    s.enter(&wide);
    s.enter(&thick);
    let saved = s.file();
    assert!(saved.contains("max_width = 1580") && saved.contains("thickness = 41.5 # keep"), "{saved}");
    let colour = Place::new(&["glaze"], "border_colour").id();
    for (id, value) in
        [(&wide, "100"), (&thick, "99"), (&thick, "NaN"), (&thick, "inf"), (&wide, "abc"), (&colour, "#abc")]
    {
        s.type_in(id, value);
        s.enter(id);
        assert!(s.message.is_some(), "{value}");
        assert_eq!(s.file(), saved);
        assert_eq!(s.drafts.get(id).map(String::as_str), Some(value), "it stays to be corrected");
    }
    s.type_in(&wide, "");
    s.enter(&wide);
    assert_eq!(s.shown(&["bar", "main"], "max_width"), "0", "an empty field is full width");
}

#[test]
fn a_draft_stays_until_saved_or_cancelled() {
    let mut s = on_file("drafts", "");
    let field = args(&["key", "pop.open"]);
    s.type_in(&field, "Ctrl+");
    s.pick(&["glaze"], "motion", "false");
    s.query = "Alt+Space".into();
    let laid = s.lay();
    let input = laid.hits.iter().find(|h| {
        matches!(&h.target, HitTarget::Input { on_change, value, .. }
            if *on_change == format!("draft:{field}") && value == "Ctrl+")
    });
    s.key(VK_ESCAPE, Modifiers::default(), Some(&input.unwrap().target));
    assert!(s.drafts.is_empty());
    assert_eq!(s.config.keys["pop.open"].get_ref(), "Alt+Space");
}

#[test]
fn changed_zones_do_not_apply_a_move_to_a_different_bit() {
    let mut s = on_file("external", "");
    s.item("2:1");
    let outside = "[bar.main]\nright = [\"system\", \"power\"]\n";
    std::fs::write(&s.path, outside).unwrap();
    s.dropped("2:1", "0:0");
    assert_eq!(s.file(), outside);
    assert_eq!(s.selected, None);
    assert_eq!(edits::zones(&s.config, "main")[2], ["system", "power"]);
    assert!(s.message.as_deref().is_some_and(|m| m.contains("outside Tune")));
}

#[test]
fn effects_target_a_named_bar_and_bits_apart() {
    let mut s = on_file(
        "effect-rails",
        "[bar.main]\nrail = 'solid'\n[bar.'work . a']\ncentre = []\nright = ['clock', 'vpn']\n\
         [bit.vpn]\ntype = 'custom'\nsource = 'echo online'\n\
         [glaze]\nblur = 11\n[glaze.bar.'work . a']\nblur = 28\n[glaze.bar.\"work.a\"]\nblur = 13\n",
    );
    s.section = Section::Effects;
    press(&mut s, "Effects of Bar work . a");
    press(&mut s, "Background: Glass");
    press(&mut s, "More Blur");
    assert_eq!(s.message, None);
    assert_eq!(s.shown(&["bar", "work . a"], "rail"), "glass");
    assert_eq!(s.shown(&["bar", "main"], "rail"), "solid");
    assert_eq!(s.shown(&["glaze", "bar", "work . a"], "blur"), "30");
    press(&mut s, "Reset blur");
    assert_eq!(s.shown(&["glaze", "bar", "work . a"], "blur"), "11");
    assert_eq!(s.shown(&["glaze", "bar", "work.a"], "blur"), "13");
    press(&mut s, "Effects of Vpn");
    assert_eq!(s.target, Target::Bit("vpn".into()));
    s.external(String::new());
    assert_eq!(s.target, Target::Everything);
}

/// The place of the control `label`, or of the text field that runs `label`.
fn find(laid: &Laid, label: &str) -> Option<usize> {
    laid.hits.iter().position(|hit| {
        hit.label == label || matches!(&hit.target, HitTarget::Input { on_change, .. } if on_change == label)
    })
}

#[test]
fn focus_stays_where_it_was_after_a_change() {
    let mut s = on_file("focus", "");
    s.section = Section::Shortcuts;
    let before = s.lay();
    let at = find(&before, "draft:new-keys");
    s.type_in("new-command", "tune.open");
    s.type_in("new-keys", "Win+Alt+T");
    s.enter("new-keys");
    let after = s.lay();
    let moved = crate::kit::follow(&before, &after, at);
    assert_eq!(moved, find(&after, "draft:new-keys"));
    assert!(moved > at, "the field moved down with the new row");

    s.section = Section::Bar;
    s.selected = Some(Spot::Bar(2, 0));
    let before = s.lay();
    let at = find(&before, "Move tray right");
    press(&mut s, "Move tray right");
    assert_eq!(edits::zones(&s.config, "main")[2], ["system", "tray", "status", "clock"]);
    let after = s.lay();
    assert_eq!(crate::kit::follow(&before, &after, at), find(&after, "Move tray right"));
}

/// Pressing Enter twice allows one Mod, not the next one too.
#[test]
fn allowing_a_mod_does_not_focus_anothers_button() {
    let mut s = on_file("mods-focus", "");
    (s.mods, s.running) = sections::sample_mods();
    s.section = Section::Mods;
    let agreed = s.mods[0].agreed.take();
    let before = s.lay();
    let allow = "Allow this and switch it on";
    let at = find(&before, allow);
    s.mods[0].agreed = agreed;
    let after = s.lay();
    assert!(at.is_some() && find(&after, allow).is_some(), "Builds was allowed, Words is not");
    assert_eq!(crate::kit::follow(&before, &after, at), None);
}

#[test]
fn a_flavour_is_reviewed_before_it_is_imported() {
    let mut s = on_file("import", "[glaze]\nmotion = false\n");
    let path = s.path.parent().unwrap().join("night.toml");
    let night = concat!(
        "name = \"night\"\ndescription = \"Dark\"\n[glaze]\ncolour = \"dark\"\n",
        "[bit.vpn]\ntype = \"custom\"\nsource = \"pwsh -File vpn.ps1\"\n",
    );
    std::fs::write(&path, night).unwrap();
    s.type_in("import", &format!("\"{}\"", path.display()));
    s.enter("import");
    let review = s.review.as_ref().expect("the flavour is shown first");
    assert!(review.runs.iter().any(|r| r.contains("pwsh -File vpn.ps1")), "{:?}", review.runs);
    assert!(!s.file().contains("night"), "nothing is written before Import");
    let rows = s.groups(Section::Flavours, 500.0).into_iter().flat_map(|group| group.rows);
    let shown: Vec<Node> = rows.flat_map(|row| row.below).collect();
    assert!(Node::column(shown).texts().iter().any(|t| t.contains("pwsh -File vpn.ps1")), "the review lists it");
    s.run("import-yes", &[]);
    assert_eq!((s.base.flavour_name(), s.message.as_deref()), ("night", None));
    assert_eq!(s.config.glaze.colour.get_ref(), "dark");
    assert!(!s.config.glaze.motion, "the user's own settings stay");
    s.restore(false);
    assert!(!s.file().contains("night"), "Undo takes the whole import back");

    std::fs::write(&path, "name = \"kuro\"\n").unwrap();
    s.type_in("import", &path.display().to_string());
    s.enter("import");
    assert!(s.review.is_none() && s.message.is_some(), "a built-in name is refused");
}

#[test]
fn exports_and_templates_never_write_over_a_file() {
    let mut s = on_file("export", "flavour = \"kuro\"\n[glaze]\nradius = 2\n");
    let mut export = |name: &str| {
        s.type_in("export", name);
        s.enter("export");
        s.saved.clone()
    };
    let (first, second) = (export("mine").expect("saved"), export("mine").unwrap());
    assert!(first.ends_with("flavours/mine.toml") && second.ends_with("flavours/mine-2.toml"), "{second:?}");
    export("kuro");
    assert!(s.message.as_deref().is_some_and(|m| m.contains("built-in")));
    let exported = flavour::read_file(&std::fs::read_to_string(&first).unwrap()).unwrap();
    assert_eq!(exported.name, "mine");
    assert!(flavour::file_text(&exported).contains("radius = 2"), "the user's own look goes along");

    s.template(false);
    let first = s.saved.clone().unwrap();
    assert!(std::fs::read_to_string(&first).unwrap().contains("workbench.colorCustomizations"));
    std::fs::write(&first, "edited").unwrap();
    s.template(false);
    assert_ne!(s.saved.as_ref(), Some(&first));
    assert_eq!(std::fs::read_to_string(first).unwrap(), "edited");
}

#[test]
fn wallpaper_preview_matches_the_window() {
    let mut s = on_file("wallpaper", "[glaze]\ncolour = \"wallpaper\"");
    s.wallpaper = Some([Rgba::rgb(234, 65, 24); 2]);
    s.refresh_colours();
    assert_eq!(s.window, s.palette_named("wallpaper"));
    assert!(s.window.accent.r > s.window.accent.b);
}

#[test]
fn a_colour_can_be_pressed_on_its_picture_and_its_name() {
    let mut s = on_file("preview", "");
    s.section = Section::Look;
    let laid = s.lay();
    for name in ["Wallpaper", "Accent", "System", "Dark", "Light"] {
        let i = find(&laid, &format!("Colour: {name}")).unwrap();
        let rect = laid.hits[i].rect;
        for y in [rect.y + 10.0, rect.bottom() - 10.0] {
            assert_eq!(laid.hit_at(rect.x + rect.w / 2.0, y).unwrap().0, i);
        }
    }
}

#[test]
fn each_flavour_shows_a_desktop_with_what_it_changes() {
    let text = "[flavours.dusk]\n[flavours.dusk.glaze]\ncolour = \"#402060\"\n[flavours.dusk.bar]\nedge = \"bottom\"\n";
    let mut s = on_file("desks", text);
    s.section = Section::Flavours;
    let laid = s.lay();
    let picture = |name: &str| {
        let i = find(&laid, &format!("Flavour: {name}")).unwrap();
        assert_eq!(laid.hits[i].on, Some(name == "Mochi"));
        let card = laid.hits[i].rect;
        let inside =
            |r: RectF| r.x >= card.x && r.y >= card.y && r.right() <= card.right() && r.bottom() <= card.bottom();
        let fills = laid.ops.iter().filter_map(|op| match op {
            DrawOp::Fill { rect, colour, .. } if inside(*rect) => Some((rect.offset(-card.x, -card.y), *colour)),
            _ => None,
        });
        (card, fills.collect::<Vec<_>>())
    };
    let (mochi, kuro, dusk) = (picture("Mochi"), picture("Kuro"), picture("Dusk"));
    assert_eq!((mochi.0.w, mochi.0.h), (kuro.0.w, kuro.0.h));
    let black = |(card, fills): &(RectF, Vec<(RectF, Rgba)>)| {
        let blob = fills.iter().find(|(rect, colour)| *colour == Rgba::rgb(0, 0, 0) && rect.w < card.w / 2.0);
        blob.expect("the Blob").0
    };
    assert!(black(&mochi).y > black(&kuro).y, "a pill floats, a notch hangs from the edge");
    assert!(black(&dusk).y > dusk.0.h / 3.0, "the Bar and the Blob are at the bottom");
}

/// Settings with something in every list, for the longest look of each section.
fn busy() -> Test {
    let text = concat!(
        "flavour = \"night-owl\"\n[glaze]\ncolour = \"dark\"\nsurface = \"solid\"\nmotion = false\n",
        "[puff]\nposition = \"top\"\n[blob]\nstyle = \"notch\"\nbits = [\"media\", \"timers\"]\n",
        "[bar.main]\nleft = [\"launcher\", \"window\"]\nright = [\"status\", \"system\", \"clock\", \"power\", \"vpn\"]\n",
        "[bar.a-second-bar-at-the-left]\nedge = \"left\"\ncentre = []\n",
        "[bit.vpn]\ntype = \"custom\"\nsource = \"x\"\n[bit.status]\ncustom = [{ name = \"Work\", on = \"y\" }]\n",
        "[snap.layouts.coding]\neditor = \"0 0 65 100\"\n[snap.screens]\n2 = \"thirds\"\n",
        "[keys]\n\"bar.focus\" = \"Win+Alt+Y\"\n\"bit.clock.open\" = \"Win+Alt+C\"\n",
        "[profile.laptop]\nscreens = 1\napps = [\"code\", \"teams\"]\ntime = \"09:00-17:00\"\n",
        "[profile.night]\ntime = \"22:00-07:00\"\n",
        "[flavours.night-owl]\ndescription = \"Dark, small and quiet, for late work\"\n",
        "[flavours.night-owl.glaze]\ncolour = \"dark\"\nradius = 2\nsurface = \"solid\"\n",
    );
    let mut s = on_file("busy", text);
    assert_eq!(s.broken, None);
    s.sign_in = Some(true);
    s.message = Some("The Blob needs at least one tab.".into());
    s.undo.push(Step { label: "Colour: dark".into(), before: String::new(), after: String::new() });
    s.redo.push(Step { label: "Motion off".into(), before: String::new(), after: String::new() });
    let report = crash::Report {
        path: PathBuf::from("report.txt"),
        when: "2026-12-17 00:41".into(),
        summary: "panic: index out of bounds: the len is 3 but the index is 7 at bits/clock/view.rs:42".into(),
        text: String::new(),
    };
    s.reports = vec![report; 8];
    s.updating = Updating::Found(Manifest {
        version: "0.4.0".into(),
        url: "https://example.com/MochiShellSetup.exe".into(),
        size: 4_000_000,
        sha256: [0; 32],
        notes: "Tune, the settings window, and Fresh, signed updates. ".repeat(6),
    });
    s
}

/// Nothing sticks out at the smallest size, no two controls overlap, and the sidebar needs no scrolling.
#[test]
fn every_section_fits_the_window() {
    let mut s = busy();
    let check = |s: &Test, what: &str| {
        let laid = s.lay();
        assert!(laid.width <= WIDTH, "{what} is {} wide", laid.width);
        for (i, hit) in laid.hits.iter().enumerate() {
            assert!(hit.rect.right() <= WIDTH + 0.5, "{what}: {} sticks out", hit.label);
            let (x, y) = (hit.rect.x + hit.rect.w / 2.0, hit.rect.y + hit.rect.h / 2.0);
            assert_eq!(laid.hit_at(x, y).map(|(top, _)| top), Some(i), "{what}: something covers {}", hit.label);
        }
        let sidebar = laid.hits.iter().take(1 + Section::ALL.len()).map(|hit| hit.rect.bottom()).fold(0.0, f32::max);
        assert!(sidebar <= HEIGHT, "the sidebar is {sidebar} tall");
    };
    for scope in [Scope::Everyday, Scope::Profile("laptop".into())] {
        s.scope = scope;
        for section in Section::ALL {
            s.section = section;
            s.selected = match section {
                Section::Bar => Some(Spot::Bar(2, 1)),
                Section::Blob => Some(Spot::Tab(1)),
                _ => None,
            };
            check(&s, &format!("{section:?} in {:?}", s.scope));
            s.selected = None;
            for spot in [Spot::Bar(2, usize::MAX), Spot::Tab(usize::MAX)] {
                s.adding = Some(spot);
                check(&s, &format!("adding in {section:?}"));
            }
            s.adding = None;
        }
        s.section = Section::Bits;
        for id in s.bit_ids().collect::<Vec<_>>() {
            s.bit = Some(id.clone());
            check(&s, &format!("the options of {id}"));
        }
        s.bit = None;
        s.section = Section::Effects;
        s.target = Target::Bar("main".into());
        check(&s, "effects of a Bar");
        s.target = Target::Everything;
    }
    // A flavour file with many commands, under review.
    let mut changes = toml::Table::new();
    let keys = (0..12).map(|i| (format!("bit.c{i}.refresh"), Value::String(format!("Win+Alt+{i}"))));
    changes.insert("keys".into(), Value::Table(keys.collect()));
    let f = Flavour { name: "busy".into(), description: "Many shortcuts. ".repeat(3), changes };
    s.review = Some(Review { runs: flavour::runs(&f), flavour: f, page: 0, replaces: true });
    s.section = Section::Flavours;
    check(&s, "a review");
    s.section = Section::General;
    let files = mochi_core::backup::FILES.iter().map(|(name, _)| (name.to_string(), String::new())).collect();
    let backup = mochi_core::backup::Backup { made: "2026-07-14".into(), version: "0.2.0".into(), files };
    s.restoring =
        Some(Restoring { backup, runs: flavour::runs(&s.review.take().unwrap().flavour), page: 0, working: false });
    check(&s, "a backup to restore");
    s.restoring.as_mut().unwrap().working = true;
    check(&s, "restoring");
    s.restoring = None;
    s.backed_up = Some(PathBuf::from("C:\\Users\\someone\\OneDrive\\Documents\\Mochi backup 2026-07-14 (2).toml"));
    check(&s, "General with a backup made");
    s.section = Section::Flavours;
    s.saved = Some(PathBuf::from("C:\\Users\\someone\\AppData\\Roaming\\MochiShell\\flavours\\my-look.toml"));
    check(&s, "Flavours with a saved file");
    for query in ["e", "o", "s", "on", "effects", "border"] {
        s.query = query.into();
        check(&s, &format!("search for {query}"));
    }
}

#[test]
fn long_sections_scroll_under_the_message() {
    let mut s = on_file("scroll", "");
    s.section = Section::Bar;
    s.message = Some("Something is wrong.".into());
    let (mut laid, mut scroll) = lay_out(&s.0, WIDTH, HEIGHT, &Theme::default(), &FixedMeasure);
    let (search, last, footer) = (laid.hits[0].rect, laid.hits.len() - 1, laid.ops.last().cloned());
    let before = laid.hits[last].rect;
    assert!(before.bottom() > HEIGHT);
    scroll.reveal(&mut laid, Some(last));
    let visible = laid.hits[last].rect;
    assert!(visible.y >= 0.0 && visible.bottom() < HEIGHT - 20.0, "above the message: {visible:?}");
    assert_eq!((laid.hits[0].rect, laid.ops.last().cloned()), (search, footer), "neither moves");
    scroll.to(&mut laid, 0.0);
    assert_eq!(laid.hits[last].rect, before);
}

#[test]
fn sections_cycle() {
    assert_eq!(Section::Profiles.step(1), Section::General);
    assert_eq!(Section::General.step(-1), Section::Profiles);
}

/// Everything a Mod asks for is on the page before the button that allows it, with the whole line it runs.
#[test]
fn a_mod_shows_what_it_asks_for_before_it_is_switched_on() {
    let mut s = on_file("mods", "[bit.builds]\ntype = \"mod\"\nmod = \"builds\"\n");
    (s.mods, s.running) = sections::sample_mods();
    s.section = Section::Mods;
    let groups = s.groups(Section::Mods, 600.0);
    let group = |title: &str| groups.iter().find(|group| group.title == title).unwrap();
    let has =
        |title: &str, action: &str| {
            group(title).rows.iter().filter_map(|row| row.control.as_ref()).any(|control| {
                control.actions().iter().any(|a| matches!(a, Action::Command(run) if run.name == action))
            })
        };
    let words = group("Words");
    let asks = words.rows.iter().find(|row| row.title == "It asks to").unwrap();
    assert!(asks.below[0].texts()[0].contains("text.copy"));
    assert!(words.rows.iter().any(|row| row.help.contains("python.exe main.py") && row.help.contains("64 MB")));
    assert!(has("Words", "mod-allow") && !has("Words", "mod-refuse"));
    assert!(has("Builds", "mod-refuse") && has("Builds", "mod-log") && !has("Builds", "mod-add"));
    assert!(!has("tides", "mod-allow"), "one that cannot run cannot be allowed");

    // One that asks for more than it was allowed says so, and is off.
    s.mods[0].agreed.as_mut().unwrap().permissions.internet = false;
    let groups = s.groups(Section::Mods, 600.0);
    let changed = groups.iter().find(|group| group.title == "Builds").unwrap();
    assert!(changed.rows.iter().any(|row| row.title == "It has changed"));

    s.act(Invocation::with_arg("mod-add", "words"));
    assert_eq!((s.message.as_deref(), s.kind_of("words")), (None, "mod".into()));
    assert_eq!(s.bits_of("words").collect::<Vec<_>>(), ["words"]);
}
