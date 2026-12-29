//! The render role: draws Bits, the Blob's looks, Puff's pop-ups, Pop, Flip, Box, Spread and Snap's zones with
//! sample data into PNG files, for visual checks and tests.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use mochi_bits::options::Options;
use mochi_bits::{Bit, BitContext, KINDS, Kind};
use mochi_blob::geometry::{self, Boxed};
use mochi_blob::logic::{Mode, Sourced};
use mochi_blob::view;
use mochi_core::geometry::Rect;
use mochi_core::time::LocaleNames;
use mochi_glaze::{Palette, Rgba, Scheme, Theme};
use mochi_ui::{DrawOp, Laid, Measure, Node, RectF, controls, layout, layout_upright};
use mochi_windows::paint::{TextMeasurer, render_png};

use super::sample_icons::dress;
use crate::args::RenderOptions;
use crate::theme::SystemColours;

/// Padding around a pill and a popover's content, as on the Bar.
const PILL_PAD: f32 = mochi_bar::geometry::PILL_PAD;
const POPOVER_PAD: f32 = 14.0;
const MAX_WIDTH: f32 = 420.0;
/// The Blob as it sits in the default Bar's gap: a pill 28 DIPs tall and 160 wide, in its 560 by 680 window.
const BLOB_BASE: f32 = 28.0;
const BLOB_REST_WIDTH: f32 = 160.0;
const BLOB_ROOM: (f32, f32) = (560.0, 644.0);

pub fn run(options: RenderOptions) -> crate::Result {
    let out = PathBuf::from(&options.out);
    std::fs::create_dir_all(&out)?;
    let theme = sample_theme(if options.light { Scheme::Light } else { Scheme::Dark });
    let measure = TextMeasurer::new()?;
    let scale = options.scale_percent as f32 / 100.0;
    if options.bit.as_deref() == Some("blob") {
        for path in render_blob(&theme.on_black(), &measure, scale, &out)? {
            println!("{}", path.display());
        }
        return Ok(ExitCode::SUCCESS);
    }
    if options.bit.as_deref() == Some("puff") {
        for path in render_puff(&theme, &measure, scale, &out)? {
            println!("{}", path.display());
        }
        return Ok(ExitCode::SUCCESS);
    }
    if options.bit.as_deref() == Some("pop") {
        for path in render_pop(&theme, &measure, scale, &out)? {
            println!("{}", path.display());
        }
        return Ok(ExitCode::SUCCESS);
    }
    if options.bit.as_deref() == Some("flip") {
        for path in render_flip(&theme, &measure, scale, &out)? {
            println!("{}", path.display());
        }
        return Ok(ExitCode::SUCCESS);
    }
    if options.bit.as_deref() == Some("box") {
        for path in render_box(&theme, &measure, scale, &out)? {
            println!("{}", path.display());
        }
        return Ok(ExitCode::SUCCESS);
    }
    if options.bit.as_deref() == Some("spread") {
        for path in render_spread(&theme, &measure, scale, &out)? {
            println!("{}", path.display());
        }
        return Ok(ExitCode::SUCCESS);
    }
    if options.bit.as_deref() == Some("tune") {
        for path in render_tune(&measure, scale, &out)? {
            println!("{}", path.display());
        }
        return Ok(ExitCode::SUCCESS);
    }
    // Snap is also a Bit, drawn below like the others.
    if options.bit.as_deref() == Some("snap") {
        for path in render_zones(&theme, scale, &out)? {
            println!("{}", path.display());
        }
    }
    let kinds: Vec<&Kind> = match &options.bit {
        Some(name) => vec![mochi_bits::resolve::kind(name).ok_or_else(|| {
            format!(
                "there is no Bit kind '{name}' (or 'blob', 'puff', 'pop', 'flip', 'box', 'spread' or 'tune' for their looks)"
            )
        })?],
        None => KINDS.iter().collect(),
    };
    for kind in kinds {
        if options.side && !options.open {
            println!("{}", render_side(kind, &theme, &measure, scale, &out)?.display());
            continue;
        }
        match render(kind, options.open, None, &theme, &measure, scale, &out)? {
            Some(path) => println!("{}", path.display()),
            None => println!("{}: no open look", kind.name),
        }
        if options.open {
            for page in pages(kind) {
                if let Some(path) = render(kind, true, Some(page), &theme, &measure, scale, &out)? {
                    println!("{}", path.display());
                }
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// The colours of a sunset over water, as a wallpaper gives them.
const WALLPAPER: [Rgba; 2] = [Rgba::rgb(62, 92, 168), Rgba::rgb(214, 122, 74)];

pub fn sample_theme(scheme: Scheme) -> Theme {
    Theme { palette: Palette::toned(scheme, WALLPAPER[0]), wash: Some(WALLPAPER), ..Theme::default() }
}

/// A Bit of `kind` with `options` and its sample events applied.
fn sample_bit(kind: &Kind, mut options: Options) -> Option<Box<dyn Bit>> {
    let locale = LocaleNames::english();
    // Every kind works with no options except custom and mod, which need to know where their looks come from; the
    // calendar's sample event comes from a link, the weather's from a place, and the status Bit's custom tile state from
    // its check, which they accept only when configured.
    match kind.name {
        "custom" => {
            options.insert("source".into(), "echo sample".into());
        }
        "mod" => {
            options.insert("mod".into(), "builds".into());
        }
        "weather" => {
            options.insert("place".into(), "Krakow".into());
        }
        "calendar" => {
            options.insert("links".into(), vec!["https://example.com/calendar.ics"].into());
        }
        "status" => {
            // A custom tile, whose state the sample reports.
            let tile: Options = concat!(
                "name = \"Work VPN\"\nglyph = \"shield\"\non = \"rasdial Work\"\n",
                "off = \"rasdial Work /disconnect\"\ncheck = \"vpn-state.cmd\"",
            )
            .parse()
            .expect("a custom tile");
            options.insert("custom".into(), vec![tile].into());
        }
        _ => {}
    }
    let mut bit = (kind.create)(&options, &BitContext { id: kind.name, locale: &locale }).ok()?;
    for event in (kind.sample)() {
        bit.update(&event);
    }
    Some(bit)
}

/// The pages of a Bit's open look (as `bit.<id>.page` takes them) that `--open` draws too.
fn pages(kind: &Kind) -> &'static [&'static str] {
    match kind.name {
        "status" => &mochi_bits::status::PAGES,
        "pings" => &mochi_bits::pings::PAGES,
        "notes" => &["note"],
        _ => &[],
    }
}

/// The Bit's closed (or open, on `page`) look laid out with the sample events applied; None when it has no open
/// look.
pub fn sample_look(kind: &Kind, open: bool, page: Option<&str>, theme: &Theme, measure: &dyn Measure) -> Option<Laid> {
    let mut bit = sample_bit(kind, Options::new())?;
    match page {
        // A note opens through its service.
        Some("note") => {
            use mochi_core::events::Event;
            for event in (kind.sample)() {
                if let Event::Notes(mut state) = event {
                    state.shown = state.notes.first().map(|note| note.id);
                    bit.update(&Event::Notes(state));
                }
            }
        }
        Some(page) => bit.command("page", Some(page)).then_some(())?,
        None => {}
    }
    let node = if open { bit.open()? } else { bit.closed() };
    Some(layout(&node, MAX_WIDTH, theme, measure))
}

/// The Bit's closed look as a default Bar at the side of the screen shows it.
fn sample_side_look(kind: &Kind, theme: &Theme, measure: &dyn Measure) -> Laid {
    let bit = sample_bit(kind, Options::new()).expect("every Bit has a closed look");
    layout_upright(&bit.closed(), mochi_bar::geometry::upright_room(BLOB_BASE), theme, measure)
}

fn render_side(kind: &Kind, theme: &Theme, measure: &dyn Measure, scale: f32, out: &Path) -> crate::Result<PathBuf> {
    let mut laid = sample_side_look(kind, theme, measure);
    let places: Vec<_> = laid.hits.iter().map(|hit| (hit.rect, hit.label.as_str())).collect();
    laid.ops = dress(laid.ops, &places, theme);
    let (w, h) = (BLOB_BASE, laid.height + 2.0 * PILL_PAD);
    let bounds = RectF::new(0.0, 0.0, w, h);
    let radius = theme.radius.min(w / 2.0);
    let mut ops = vec![DrawOp::Fill { rect: bounds, radius, colour: theme.palette.surface.with_alpha(255) }];
    ops.extend(DrawOp::wash(bounds, radius, theme));
    ops.extend(controls::draw(&laid, None, None, None, (((w - laid.width) / 2.0).round(), PILL_PAD), 0.0, theme));
    let path = out.join(format!("{}-side@{}.png", kind.name, (scale * 100.0).round()));
    render_png(&ops, w, h, scale, None, &path)?;
    Ok(path)
}

/// The Blob's four looks with sample Bits: a song and a live Custom Bit side by side, a text peek and a
/// notification's peek, and the media tab open. Each with its box and its laid-out content.
pub fn blob_looks(theme: &Theme, measure: &dyn Measure) -> Vec<(&'static str, Mode, Boxed, Laid)> {
    let mut media_options = Options::new();
    media_options.insert("lyrics".into(), true.into());
    let media = sample_bit(&mochi_bits::media::KIND, media_options).expect("media");
    let names = ["calendar", "weather", "todo", "timers", "world", "clipboard", "pocket", "pings"];
    let others = names.map(|name| {
        let kind = mochi_bits::resolve::kind(name).expect("a kind");
        (name.to_string(), sample_bit(kind, Options::new()).expect("a Bit"))
    });
    let home = sample_bit(&mochi_bits::home::KIND, Options::new()).expect("home");
    let cards = media.glance().into_iter().map(|card| ("media".to_string(), card));
    let cards = cards.chain(others.iter().flat_map(|(id, bit)| bit.glance().into_iter().map(|c| (id.clone(), c))));
    let every: Vec<_> = cards.collect();
    let usual = ["media", "calendar", "timers", "clipboard", "pocket", "pings"];
    let usual = every.iter().filter(|(id, _)| usual.contains(&id.as_str())).cloned();
    let header = || home.open().expect("an open look");
    let overview = mochi_bits::home::with_cards(header(), usual);
    let everything = mochi_bits::home::with_cards(header(), every.iter().cloned());
    let mut live = Options::new();
    live.insert("live".into(), true.into());
    let custom = sample_bit(&mochi_bits::custom::KIND, live).expect("custom");
    let sourced = |id: &str, bit: &dyn Bit| Sourced { id: Some(id.into()), activity: bit.live().expect("live") };
    let song = sample_bit(&mochi_bits::media::KIND, Options::new()).expect("media");
    let activities = [sourced("media", song.as_ref()), sourced("custom", custom.as_ref())];
    let tabs = [
        view::Tab { id: "home", kind: "home", title: home.title() },
        view::Tab { id: "media", kind: "media", title: media.title() },
        view::Tab { id: "calendar", kind: "calendar", title: "Calendar".into() },
        view::Tab { id: "timers", kind: "timers", title: "Timers".into() },
        view::Tab { id: "clipboard", kind: "clipboard", title: "Clipboard".into() },
        view::Tab { id: "pocket", kind: "pocket", title: "Pocket".into() },
    ];
    let ping = Sourced { id: Some("pings".into()), activity: ping_peek() };
    let player = media.open().expect("an open look");
    let opened = |chosen, content: Node| {
        let width = layout(&content, geometry::content_room(Mode::Open, BLOB_ROOM), theme, measure).width;
        view::open(&tabs, chosen, content, geometry::open_width(width))
    };
    let looks = [
        ("rest", Mode::Rest, home.closed()),
        ("rest-line", Mode::Rest, view::line(Some(tabs[0].kind), tabs.len(), 0, BLOB_REST_WIDTH)),
        ("live", Mode::Live, view::live(&activities)),
        (
            "live-rest",
            Mode::Live,
            view::live_beside(
                &activities[..1],
                home.closed(),
                geometry::content_room(Mode::Live, BLOB_ROOM),
                theme,
                measure,
            ),
        ),
        ("lyrics", Mode::Live, view::live(&[sourced("media", media.as_ref())])),
        ("peek", Mode::Peek, view::peek(&Sourced { id: None, activity: view::text_peek("Download finished") })),
        ("peek-ping", Mode::Peek, view::peek(&ping)),
        ("home", Mode::Open, opened(0, overview)),
        ("home-all", Mode::Open, opened(0, everything)),
        ("open", Mode::Open, opened(1, player)),
    ];
    looks
        .into_iter()
        .map(|(name, mode, node)| {
            let laid = layout(&node, geometry::content_room(mode, BLOB_ROOM), theme, measure);
            let boxed = geometry::boxed(mode, (laid.width, laid.height), BLOB_BASE, BLOB_REST_WIDTH, BLOB_ROOM, false);
            (name, mode, boxed, laid)
        })
        .collect()
}

/// The Pings Bit's peek for a login code arriving after its sample notifications.
fn ping_peek() -> mochi_bits::Activity {
    use mochi_core::events::{Event, Ping};
    let mut bit = sample_bit(&mochi_bits::pings::KIND, Options::new()).expect("pings");
    let mut state = (mochi_bits::pings::KIND.sample)()
        .into_iter()
        .find_map(|event| match event {
            Event::Pings(state) => Some(state),
            _ => None,
        })
        .expect("a sample state");
    let newest = state.pings[0].clone();
    let code = "Your Microsoft account security code is 7741";
    let ping =
        Ping { id: 100, app_name: "Microsoft account".into(), title: code.into(), code: Some("7741".into()), ..newest };
    state.pings.insert(0, ping);
    bit.update(&Event::Pings(state));
    bit.take_peek().expect("a new notification peeks")
}

fn render_blob(theme: &Theme, measure: &dyn Measure, scale: f32, out: &Path) -> crate::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for (name, mode, boxed, laid) in blob_looks(theme, measure) {
        let bounds = RectF::new(0.0, 0.0, boxed.width, boxed.height);
        let mut ops =
            vec![DrawOp::Fill { rect: bounds, radius: boxed.radius, colour: theme.palette.surface.with_alpha(255) }];
        ops.extend(DrawOp::wash(bounds, boxed.radius, theme));
        ops.extend(controls::draw(&laid, None, None, None, boxed.offset, 0.0, theme).into_iter().map(|op| match op {
            // On screen the Blob's shape clips it.
            DrawOp::Glow { rect, colour, .. } => DrawOp::Glow { rect, colour, within: Some((bounds, boxed.radius)) },
            op => op,
        }));
        ops.extend(view::rim(bounds, boxed.radius, mode, false, theme));
        let path = out.join(format!("blob-{name}@{}.png", (scale * 100.0).round()));
        render_png(&ops, boxed.width, boxed.height, scale, None, &path)?;
        paths.push(path);
    }
    Ok(paths)
}

/// Puff's sample pop-ups, each laid out as its bubble shows it, named by kind (a second of a kind gets `-2`, and so on).
pub fn puff_looks(theme: &Theme, measure: &dyn Measure) -> Vec<(String, Laid)> {
    let mut looks: Vec<(String, Laid)> = Vec::new();
    for news in mochi_puff::view::samples() {
        let mut name = news.kind.name().replace('_', "-");
        let before = looks.iter().filter(|(n, _)| n.trim_end_matches(|c: char| c == '-' || c.is_ascii_digit()) == name);
        let before = before.count();
        if before > 0 {
            name.push_str(&format!("-{}", before + 1));
        }
        looks.push((name, layout(&mochi_puff::view::look(&news), mochi_puff::view::WIDTH, theme, measure)));
    }
    looks
}

fn render_puff(theme: &Theme, measure: &dyn Measure, scale: f32, out: &Path) -> crate::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for (name, laid) in puff_looks(theme, measure) {
        let pad = mochi_puff::PAD;
        let (w, h) = (laid.width + 2.0 * pad, laid.height + 2.0 * pad);
        let bounds = RectF::new(0.0, 0.0, w, h);
        let mut ops =
            vec![DrawOp::Fill { rect: bounds, radius: theme.radius, colour: theme.palette.surface.with_alpha(255) }];
        ops.extend(DrawOp::wash(bounds, theme.radius, theme));
        ops.extend(laid.ops.into_iter().map(|op| op.offset(pad, pad)));
        ops.extend(DrawOp::border(bounds, theme.radius, theme));
        let path = out.join(format!("puff-{name}@{}.png", (scale * 100.0).round()));
        render_png(&ops, w, h, scale, None, &path)?;
        paths.push(path);
    }
    Ok(paths)
}

/// Pop's sample looks, named, each with its width as Pop's window on `work` at `scale` would show it.
pub fn pop_looks(
    theme: &Theme,
    measure: &dyn Measure,
    work: Rect,
    scale: f32,
) -> Vec<(&'static str, f32, mochi_pop::view::Look)> {
    mochi_pop::view::samples()
        .into_iter()
        .map(|(name, snapshot)| {
            let width = mochi_pop::geometry::width(work, scale, f32::from(snapshot.width));
            (name, width, mochi_pop::view::look(&snapshot.state, snapshot.hover, width, theme, measure))
        })
        .collect()
}

fn render_pop(theme: &Theme, measure: &dyn Measure, scale: f32, out: &Path) -> crate::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    // A full HD screen's work area at this scale: room for every sample's own width.
    let work = Rect::new(0, 0, (1920.0 * scale) as i32, (1032.0 * scale) as i32);
    for (name, width, look) in pop_looks(theme, measure, work, scale) {
        let bounds = RectF::new(0.0, 0.0, width, look.height);
        let p = &theme.palette;
        let mut ops = vec![DrawOp::Fill { rect: bounds, radius: theme.radius, colour: p.surface.with_alpha(255) }];
        ops.extend(DrawOp::wash(bounds, theme.radius, theme));
        ops.extend(dress(look.ops, &[], theme));
        ops.extend(DrawOp::border(bounds, theme.radius, theme));
        let path = out.join(format!("pop-{name}@{}.png", (scale * 100.0).round()));
        render_png(&ops, width, look.height, scale, None, &path)?;
        paths.push(path);
    }
    Ok(paths)
}

/// Where a window is in a look, and its app's name.
type AppPlace = (RectF, String);

/// Flip's sample looks, named, as Flip's window on `work` at `scale` would show them, each with its windows' apps.
pub fn flip_looks(
    theme: &Theme,
    measure: &dyn Measure,
    work: Rect,
    scale: f32,
) -> Vec<(&'static str, mochi_flip::view::Look, Vec<AppPlace>)> {
    let room = mochi_flip::geometry::room(work, scale);
    mochi_flip::view::samples()
        .into_iter()
        .map(|(name, s)| {
            let look = mochi_flip::view::look(&s.state, s.layout, s.hover, room, theme, measure);
            let apps = look.tiles.iter().map(|tile| (tile.rect, s.state.windows[tile.index].app.clone())).collect();
            (name, look, apps)
        })
        .collect()
}

/// Live previews are DWM's; here each preview box gets a stand-in so the PNG shows where it goes.
fn stand_ins(ops: Vec<DrawOp>, colour: Rgba) -> impl Iterator<Item = DrawOp> {
    ops.into_iter().map(move |op| match op {
        DrawOp::Thumbnail { rect, .. } => DrawOp::Fill { rect: rect.inset(10.0), radius: 4.0, colour },
        op => op,
    })
}

fn render_flip(theme: &Theme, measure: &dyn Measure, scale: f32, out: &Path) -> crate::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    let work = Rect::new(0, 0, (1920.0 * scale) as i32, (1032.0 * scale) as i32);
    for (name, look, apps) in flip_looks(theme, measure, work, scale) {
        let places: Vec<_> = apps.iter().map(|(rect, app)| (*rect, app.as_str())).collect();
        let bounds = RectF::new(0.0, 0.0, look.width, look.height);
        let p = &theme.palette;
        let mut ops = vec![DrawOp::Fill { rect: bounds, radius: theme.radius, colour: p.surface.with_alpha(255) }];
        ops.extend(DrawOp::wash(bounds, theme.radius, theme));
        ops.extend(stand_ins(dress(look.ops, &places, theme), p.text_muted.with_alpha(60)));
        ops.extend(DrawOp::border(bounds, theme.radius, theme));
        let path = out.join(format!("flip-{name}@{}.png", (scale * 100.0).round()));
        render_png(&ops, look.width, look.height, scale, None, &path)?;
        paths.push(path);
    }
    Ok(paths)
}

/// Box's sample looks, named, each with its size as Box's window on `work` at `scale` would show it.
pub fn box_looks(
    theme: &Theme,
    measure: &dyn Measure,
    work: Rect,
    scale: f32,
) -> Vec<(&'static str, (f32, f32), mochi_box::view::Look)> {
    let size = mochi_box::geometry::size(work, scale, (720.0, 560.0));
    mochi_box::view::samples()
        .into_iter()
        .map(|(name, state)| (name, size, mochi_box::view::look(&state, size, theme, measure)))
        .collect()
}

/// Tune's sections, one picture each, as tall as what they hold.
fn render_tune(measure: &dyn Measure, scale: f32, out: &Path) -> crate::Result<Vec<PathBuf>> {
    let theme = sample_theme(Scheme::Dark);
    let system = SystemColours { dark: true, accent: Rgba::rgb(0, 120, 212), wallpaper: Some(WALLPAPER) };
    let themes: mochi_tune::ThemeFor = Box::new(move |glaze, _| crate::theme::theme(glaze, &system, false));
    let (margin, sections) = mochi_tune::samples(themes, &theme, measure);
    let mut paths = Vec::new();
    for (name, laid) in sections {
        let (w, h) = (laid.width + 2.0 * margin, laid.height + 2.0 * margin);
        let rect = RectF::new(0.0, 0.0, w, h);
        let mut ops = vec![DrawOp::Fill { rect, radius: 0.0, colour: theme.palette.surface.with_alpha(255) }];
        ops.extend(laid.ops.into_iter().map(|op| op.offset(margin, margin)));
        let path = out.join(format!("tune-{name}@{}.png", (scale * 100.0).round()));
        render_png(&ops, w, h, scale, None, &path)?;
        paths.push(path);
    }
    Ok(paths)
}

fn render_box(theme: &Theme, measure: &dyn Measure, scale: f32, out: &Path) -> crate::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    let work = Rect::new(0, 0, (1920.0 * scale) as i32, (1032.0 * scale) as i32);
    for (name, (w, h), look) in box_looks(theme, measure, work, scale) {
        let bounds = RectF::new(0.0, 0.0, w, h);
        let p = &theme.palette;
        let mut ops = vec![DrawOp::Fill { rect: bounds, radius: theme.radius, colour: p.surface.with_alpha(255) }];
        ops.extend(DrawOp::wash(bounds, theme.radius, theme));
        ops.extend(dress(look.ops, &[], theme));
        ops.extend(DrawOp::border(bounds, theme.radius, theme));
        let path = out.join(format!("box-{name}@{}.png", (scale * 100.0).round()));
        render_png(&ops, w, h, scale, None, &path)?;
        paths.push(path);
    }
    Ok(paths)
}

/// Spread's sample looks, named, over `size` DIPs.
pub fn spread_looks(
    theme: &Theme,
    measure: &dyn Measure,
    size: (f32, f32),
) -> Vec<(&'static str, mochi_spread::view::Look)> {
    mochi_spread::view::samples()
        .into_iter()
        .map(|(name, state, edge)| {
            (name, mochi_spread::view::look(&state, edge, Default::default(), size, theme, measure))
        })
        .collect()
}

fn render_spread(theme: &Theme, measure: &dyn Measure, scale: f32, out: &Path) -> crate::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    let (w, h) = (1600.0, 860.0);
    for (name, look) in spread_looks(theme, measure, (w, h)) {
        let p = &theme.palette;
        let rect = RectF::new(0.0, 0.0, w, h);
        let colour = mochi_spread::view::backdrop(theme).with_alpha(255);
        let mut ops = vec![DrawOp::Fill { rect, radius: 0.0, colour }];
        ops.extend(stand_ins(look.ops, p.text_muted.with_alpha(60)));
        let path = out.join(format!("spread-{name}@{}.png", (scale * 100.0).round()));
        render_png(&ops, w, h, scale, None, &path)?;
        paths.push(path);
    }
    Ok(paths)
}

/// Snap's zones, one picture per built-in layout.
fn render_zones(theme: &Theme, scale: f32, out: &Path) -> crate::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    let (w, h) = (960.0, 516.0);
    for (name, ops) in mochi_snap::view::samples(w, h, theme) {
        let path = out.join(format!("zones-{name}@{}.png", (scale * 100.0).round()));
        render_png(&ops, w, h, scale, Some(Rgba::rgb(90, 110, 140)), &path)?;
        paths.push(path);
    }
    Ok(paths)
}

fn render(
    kind: &Kind,
    open: bool,
    page: Option<&str>,
    theme: &Theme,
    measure: &dyn Measure,
    scale: f32,
    out: &Path,
) -> crate::Result<Option<PathBuf>> {
    let Some(mut laid) = sample_look(kind, open, page, theme, measure) else { return Ok(None) };
    let places: Vec<_> = laid.hits.iter().map(|hit| (hit.rect, hit.label.as_str())).collect();
    laid.ops = dress(laid.ops, &places, theme);
    let pad = if open { POPOVER_PAD } else { PILL_PAD };
    let (w, h) = (laid.width + 2.0 * pad, if open { laid.height + 2.0 * pad } else { BLOB_BASE });
    let bounds = RectF::new(0.0, 0.0, w, h);
    let radius = if open { theme.radius } else { theme.radius.min(h / 2.0) };
    let mut ops = vec![DrawOp::Fill { rect: bounds, radius, colour: theme.palette.surface.with_alpha(255) }];
    ops.extend(DrawOp::wash(bounds, radius, theme));
    let dy = if open { pad } else { ((h - laid.height) / 2.0).round() };
    ops.extend(controls::draw(&laid, None, None, None, (pad, dy), 0.0, theme));
    ops.extend(DrawOp::border(bounds, radius, theme));
    let suffix = match (open, page) {
        (true, Some(page)) => format!("-open-{}", page.replace('_', "-")),
        (true, None) => "-open".to_string(),
        (false, _) => String::new(),
    };
    let path = out.join(format!("{}{suffix}@{}.png", kind.name, (scale * 100.0).round()));
    render_png(&ops, w, h, scale, None, &path)?;
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The default Bar is 36 DIPs thick and pills keep 4 DIPs from its sides.
    const PILL_CONTENT_HEIGHT: f32 = 36.0 - 2.0 * 4.0;

    #[test]
    fn every_closed_look_fits_a_default_bar() {
        let measure = TextMeasurer::new().unwrap();
        for scheme in [Scheme::Dark, Scheme::Light] {
            let theme = sample_theme(scheme);
            for kind in KINDS {
                let laid = sample_look(kind, false, None, &theme, &measure).expect("every Bit has a closed look");
                assert!(laid.height <= PILL_CONTENT_HEIGHT, "{}: {} DIPs tall", kind.name, laid.height);
                assert!(laid.width > 0.0 && laid.width <= MAX_WIDTH, "{}: {} DIPs wide", kind.name, laid.width);
                assert!(!laid.ops.is_empty(), "{} draws nothing", kind.name);
            }
        }
    }

    /// Every built-in flavour's Bar holds every Bit's closed look, with the flavour's own fonts and sizes.
    #[test]
    fn every_closed_look_fits_each_flavours_bar() {
        use crate::theme::{SystemColours, theme};
        use mochi_core::config::Config;
        let measure = TextMeasurer::new().unwrap();
        let system = SystemColours { dark: true, accent: Rgba::rgb(0x4c, 0xc2, 0xff), wallpaper: None };
        for name in mochi_core::flavour::BUILT_IN {
            let (config, _) = Config::with_profiles(&format!("flavour = \"{name}\"\n"), &[]).unwrap();
            let theme = theme(&config.glaze, &system, true);
            let room = config.bar["main"].thickness.get_ref() - 2.0 * mochi_bar::geometry::PILL_INSET;
            for kind in KINDS {
                let laid = sample_look(kind, false, None, &theme, &measure).expect("every Bit has a closed look");
                assert!(laid.height <= room, "{name}: {} is {} DIPs tall, the Bar has {room}", kind.name, laid.height);
            }
        }
    }

    /// On a Bar at the side of the screen every Bit fits across, and shows all of what it says.
    #[test]
    fn every_closed_look_shows_all_of_itself_on_a_side_bar() {
        use crate::theme::{SystemColours, theme};
        use mochi_core::config::Config;
        let measure = TextMeasurer::new().unwrap();
        let system = SystemColours { dark: true, accent: Rgba::rgb(0x4c, 0xc2, 0xff), wallpaper: None };
        for name in mochi_core::flavour::BUILT_IN {
            let (config, _) = Config::with_profiles(&format!("flavour = \"{name}\"\n"), &[]).unwrap();
            let theme = theme(&config.glaze, &system, true);
            for kind in KINDS {
                let laid = sample_side_look(kind, &theme, &measure);
                let about = format!("{name}: {}", kind.name);
                assert!(laid.width <= BLOB_BASE, "{about} is {} DIPs wide", laid.width);
                let mut shown = String::new();
                for op in &laid.ops {
                    let r = op.rect();
                    let inside = r.x >= -0.5 && r.y >= -0.5 && r.right() <= laid.width + 0.5;
                    assert!(inside && r.bottom() <= laid.height + 0.5, "{about}: {op:?} sticks out");
                    let (text, font, room) = match op {
                        DrawOp::Text { text, font, rect, .. } => (text, font, rect.w),
                        DrawOp::Turned { text, font, rect, .. } => (text, font, rect.h),
                        _ => continue,
                    };
                    let long = measure.text(text, font).0;
                    // Titles are as long as in a row, where the longest have 260 DIPs and more.
                    assert!(long <= room + 0.5 || room >= 260.0 || font.family == theme.icon_font, "{about}: {text:?}");
                    shown.extend(text.split_whitespace());
                }
                let bit = sample_bit(kind, Options::new()).unwrap();
                for text in bit.closed().texts() {
                    let text: String = text.split_whitespace().collect();
                    assert!(shown.contains(&text), "{about}: {text:?} is not in {shown:?}");
                }
            }
        }
    }

    #[test]
    fn open_looks_have_reachable_controls() {
        let measure = TextMeasurer::new().unwrap();
        let theme = sample_theme(Scheme::Dark);
        for kind in KINDS {
            let looks = std::iter::once(None).chain(pages(kind).iter().map(|&p| Some(p)));
            for page in looks {
                let Some(laid) = sample_look(kind, true, page, &theme, &measure) else {
                    assert!(page.is_none(), "{}: no page {page:?} with the sample", kind.name);
                    continue;
                };
                for hit in &laid.hits {
                    let inside = hit.rect.x >= 0.0
                        && hit.rect.y >= 0.0
                        && hit.rect.right() <= laid.width + 0.5
                        && hit.rect.bottom() <= laid.height + 0.5;
                    assert!(inside, "{} {page:?}: control '{}' sticks out at {:?}", kind.name, hit.label, hit.rect);
                }
            }
        }
    }

    #[test]
    fn dragging_updates_the_matching_readout_without_moving_other_controls() {
        use mochi_ui::HitTarget;
        let measure = TextMeasurer::new().unwrap();
        let theme = sample_theme(Scheme::Dark);
        for name in ["media", "status"] {
            let kind = KINDS.iter().find(|k| k.name == name).unwrap();
            for page in std::iter::once(None).chain(pages(kind).iter().map(|&p| Some(p))) {
                let laid = sample_look(kind, true, page, &theme, &measure).unwrap();
                let offset = (14.0, 14.0);
                let original = controls::draw(&laid, None, None, None, offset, 5.0, &theme);
                for (i, hit) in laid.hits.iter().enumerate() {
                    let HitTarget::Slider { track, .. } = hit.target else { continue };
                    let mut drag = controls::SliderDrag::begin(&laid, i, track.x).unwrap();
                    drag.move_to(track.x + track.w / 2.0);
                    let mut ops = original.clone();
                    drag.preview(&laid, &mut ops, offset, &theme);
                    let expected = if name == "media" { "2:45" } else { "50%" };
                    let changed: Vec<_> = ops
                        .iter()
                        .zip(&original)
                        .filter_map(|(op, old)| match op {
                            DrawOp::Text { text, .. } if op != old => Some(text.as_str()),
                            _ => None,
                        })
                        .collect();
                    assert_eq!(changed, [expected], "{}", hit.label);
                    assert!(ops.iter().any(|op| matches!(op, DrawOp::Fill { rect, .. }
                        if rect.x == track.x + offset.0 && rect.y == track.y + offset.1 && rect.w == track.w / 2.0)));
                }
            }
        }
    }

    #[test]
    fn full_clipboard_page_keeps_copy_actions_and_next_page_reachable() {
        use mochi_core::events::{ClipEntry, Event};
        let measure = TextMeasurer::new().unwrap();
        let theme = sample_theme(Scheme::Dark);
        let mut bit = sample_bit(&mochi_bits::clipboard::KIND, Options::new()).unwrap();
        let entries = (1..=13)
            .map(|id| ClipEntry {
                id,
                text: "Long preview ".repeat(20),
                copied: Default::default(),
                secret: false,
                pinned: id == 1,
            })
            .collect();
        bit.update(&Event::Clipboard(entries));
        let laid = paged_tab(bit.as_ref(), &theme, &measure);
        assert_eq!(laid.hits.iter().filter(|hit| hit.label.starts_with("Copy ")).count(), 12);
        assert_eq!(laid.hits.iter().filter(|hit| hit.label == "Remove").count(), 12);
    }

    #[test]
    fn full_pocket_page_keeps_drag_targets_separate_from_remove() {
        use mochi_core::events::{Event, PocketItem, PocketKind, PocketState};
        let measure = TextMeasurer::new().unwrap();
        let theme = sample_theme(Scheme::Dark);
        let mut bit = sample_bit(&mochi_bits::pocket::KIND, Options::new()).unwrap();
        let items = (1..=11)
            .map(|id| PocketItem {
                id,
                kind: PocketKind::File,
                value: format!(r"C:\Long folder name\Long filename for the preview {id}.txt"),
                missing: false,
                saved: false,
                picture: None,
            })
            .collect();
        bit.update(&Event::Pocket(PocketState {
            pockets: vec![("Desk".into(), 11), ("Trip".into(), 0)],
            items,
            ..Default::default()
        }));
        let laid = paged_tab(bit.as_ref(), &theme, &measure);
        let mut pairs = 0;
        for pair in laid.hits.windows(2).filter(|pair| pair[0].label.starts_with("Open ")) {
            let (item, remove) = (&pair[0], &pair[1]);
            assert!(item.drag.is_some() && remove.drag.is_none());
            assert!(remove.label.starts_with("Remove ") && remove.rect.x >= item.rect.right());
            assert!(remove.rect.y < item.rect.bottom());
            pairs += 1;
        }
        assert_eq!(pairs, 10);
    }

    fn paged_tab(bit: &dyn Bit, theme: &Theme, measure: &dyn Measure) -> Laid {
        let tabs = ["media", "calendar", "timers", "clipboard", "pocket", "pings"].map(|id| {
            let mut title = id.to_owned();
            title[..1].make_ascii_uppercase();
            view::Tab { id, kind: id, title }
        });
        let title = bit.title();
        let chosen = tabs.iter().position(|tab| tab.title == title).unwrap();
        let content = bit.open().unwrap();
        let width = layout(&content, geometry::content_room(Mode::Open, BLOB_ROOM), theme, measure).width;
        let node = view::open(&tabs, chosen, content, geometry::open_width(width));
        let laid = layout(&node, geometry::content_room(Mode::Open, BLOB_ROOM), theme, measure);
        let boxed =
            geometry::boxed(Mode::Open, (laid.width, laid.height), BLOB_BASE, BLOB_REST_WIDTH, BLOB_ROOM, false);
        let next = laid.hits.iter().find(|hit| hit.label == "Next page").unwrap();
        assert!(next.rect.bottom() <= boxed.height - 2.0 * boxed.offset.1, "Next page at {:?} in {boxed:?}", next.rect);
        laid
    }

    #[test]
    fn blob_looks_fit_and_keep_their_controls_inside() {
        let measure = TextMeasurer::new().unwrap();
        for scheme in [Scheme::Dark, Scheme::Light] {
            let theme = sample_theme(scheme);
            for (name, mode, boxed, laid) in blob_looks(&theme, &measure) {
                if matches!(mode, Mode::Rest | Mode::Live) {
                    assert_eq!(boxed.height, BLOB_BASE, "{name}: rest and live stay as tall as the gap");
                }
                assert!(boxed.width <= BLOB_ROOM.0 && boxed.height <= BLOB_ROOM.1, "{name}: {boxed:?}");
                let (dx, dy) = boxed.offset;
                assert!(dx >= 0.0 && dy >= 0.0, "{name}: content starts outside at {:?}", boxed.offset);
                assert!(dx + laid.width <= boxed.width + 0.5, "{name}: {} DIPs too wide", laid.width);
                assert!(dy + laid.height <= boxed.height + 0.5, "{name}: {} DIPs too tall", laid.height);
                for hit in &laid.hits {
                    let r = hit.rect.offset(dx, dy);
                    let inside = r.x >= 0.0 && r.y >= 0.0 && r.right() <= boxed.width && r.bottom() <= boxed.height;
                    assert!(inside, "{name}: control '{}' sticks out at {r:?}", hit.label);
                }
            }
        }
    }

    #[test]
    fn puff_looks_fit_the_bubble_and_the_blob() {
        let measure = TextMeasurer::new().unwrap();
        let theme = sample_theme(Scheme::Dark);
        let looks = puff_looks(&theme, &measure);
        assert!(looks.len() >= mochi_core::events::PuffKind::ALL.len(), "a sample for every kind");
        for (name, laid) in &looks {
            assert!(laid.width <= 320.5, "{name}: {} DIPs wide", laid.width);
            assert!(laid.height <= 40.0, "{name}: {} DIPs tall", laid.height);
        }
        for news in mochi_puff::view::samples() {
            let laid =
                layout(&mochi_puff::view::look(&news), geometry::content_room(Mode::Peek, BLOB_ROOM), &theme, &measure);
            let boxed =
                geometry::boxed(Mode::Peek, (laid.width, laid.height), BLOB_BASE, BLOB_REST_WIDTH, BLOB_ROOM, false);
            assert!(boxed.offset.0 + laid.width <= boxed.width + 0.5, "{:?} does not fit a Blob peek", news.kind);
        }
        let dir = std::env::temp_dir().join(format!("mochi-render-puff-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for scale in [1.0, 1.5, 2.0] {
            for path in render_puff(&theme, &measure, scale, &dir).unwrap() {
                let bytes = std::fs::read(&path).unwrap();
                assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() > 200, "{}", path.display());
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn pop_looks_keep_their_rows_inside_and_grow_up_to_rows() {
        let measure = TextMeasurer::new().unwrap();
        // A small screen (1280 × 720 pixels), where Pop gets narrower at 200%.
        let work = Rect::new(0, 0, 1280, 680);
        for scheme in [Scheme::Dark, Scheme::Light] {
            let theme = sample_theme(scheme);
            for scale in [1.0, 1.5, 2.0] {
                for (name, width, look) in pop_looks(&theme, &measure, work, scale) {
                    assert!(width * scale <= 1280.0, "{name} at {scale}: {width} DIPs wide");
                    let inside = |r: RectF| {
                        r.x >= 0.0 && r.y >= 0.0 && r.right() <= width + 0.5 && r.bottom() <= look.height + 0.5
                    };
                    for op in &look.ops {
                        let rect = op.rect();
                        assert!(inside(rect), "{name} at {scale}: {op:?} sticks out");
                    }
                    for row in &look.rows {
                        assert!(inside(row.rect), "{name} at {scale}: row {} at {:?}", row.index, row.rect);
                    }
                }
            }
        }
        let theme = sample_theme(Scheme::Dark);
        let (_, sample) = mochi_pop::view::samples().into_iter().find(|(name, _)| *name == "mixed").unwrap();
        let rows = sample.state.rows;
        let mut last = 0.0;
        for count in 0..rows + 4 {
            let mut snapshot = sample.clone();
            snapshot.state.items = sample.state.items.iter().cycle().take(count).cloned().collect();
            snapshot.state.selected = 0;
            let look = snapshot.look(&theme, &measure);
            assert_eq!(look.rows.len(), count.min(rows), "{count} results");
            assert!(look.height > last || count > rows, "{count} results: {} DIPs tall", look.height);
            assert!(look.height <= mochi_pop::view::height(rows));
            last = look.height;
        }
        let dir = std::env::temp_dir().join(format!("mochi-render-pop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for scale in [1.0, 1.5, 2.0] {
            for path in render_pop(&theme, &measure, scale, &dir).unwrap() {
                let bytes = std::fs::read(&path).unwrap();
                assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() > 200, "{}", path.display());
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn flip_looks_fit_small_screens_and_render() {
        let measure = TextMeasurer::new().unwrap();
        // A small screen (1280 × 720 pixels) and a full HD one, at every scale.
        for work in [Rect::new(0, 0, 1280, 680), Rect::new(-1920, 0, 1920, 1032)] {
            for scheme in [Scheme::Dark, Scheme::Light] {
                let theme = sample_theme(scheme);
                for scale in [1.0, 1.5, 2.0] {
                    for (name, look, _) in flip_looks(&theme, &measure, work, scale) {
                        let rect = mochi_flip::geometry::place(work, scale, look.width, look.height);
                        assert!(
                            rect.x >= work.x && rect.right() <= work.right() && rect.bottom() <= work.bottom(),
                            "{name} at {scale}: {rect:?} outside {work:?}"
                        );
                        for op in &look.ops {
                            let r = op.rect();
                            let inside = r.x >= 0.0
                                && r.y >= 0.0
                                && r.right() <= look.width + 0.5
                                && r.bottom() <= look.height + 0.5;
                            assert!(inside, "{name} at {scale}: {op:?} sticks out");
                        }
                    }
                }
            }
        }
        let dir = std::env::temp_dir().join(format!("mochi-render-flip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for scale in [1.0, 1.5, 2.0] {
            for path in render_flip(&sample_theme(Scheme::Dark), &measure, scale, &dir).unwrap() {
                let bytes = std::fs::read(&path).unwrap();
                assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() > 200, "{}", path.display());
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn spread_and_zones_render_at_every_scale() {
        let measure = TextMeasurer::new().unwrap();
        let dir = std::env::temp_dir().join(format!("mochi-render-spread-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for scheme in [Scheme::Dark, Scheme::Light] {
            let theme = sample_theme(scheme);
            for size in [(1280.0, 680.0), (2293.0, 912.0)] {
                for (name, look) in spread_looks(&theme, &measure, size) {
                    for op in &look.ops {
                        let r = op.rect();
                        let inside =
                            r.x >= 0.0 && r.y >= 0.0 && r.right() <= size.0 + 0.5 && r.bottom() <= size.1 + 0.5;
                        assert!(inside, "{name}: {op:?} sticks out of {size:?}");
                    }
                }
            }
            for scale in [1.0, 1.5, 2.0] {
                let mut paths = render_spread(&theme, &measure, scale, &dir).unwrap();
                paths.extend(render_zones(&theme, scale, &dir).unwrap());
                for path in paths {
                    let bytes = std::fs::read(&path).unwrap();
                    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() > 200, "{}", path.display());
                }
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn box_looks_stay_inside_and_render() {
        let measure = TextMeasurer::new().unwrap();
        for work in [Rect::new(0, 0, 1280, 680), Rect::new(-1920, 0, 1920, 1032)] {
            for scheme in [Scheme::Dark, Scheme::Light] {
                let theme = sample_theme(scheme);
                for scale in [1.0, 1.5, 2.0] {
                    for (name, (w, h), look) in box_looks(&theme, &measure, work, scale) {
                        assert!(w * scale <= work.width as f32 && h * scale <= work.height as f32);
                        for op in &look.ops {
                            let r = op.rect();
                            let inside = r.x >= 0.0 && r.y >= 0.0 && r.right() <= w + 0.5 && r.bottom() <= h + 0.5;
                            assert!(inside, "{name} at {scale}: {op:?} sticks out of {w} by {h}");
                        }
                    }
                }
            }
        }
        let dir = std::env::temp_dir().join(format!("mochi-render-box-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for scale in [1.0, 1.5, 2.0] {
            let tune = render_tune(&measure, scale, &dir).unwrap();
            for path in render_box(&sample_theme(Scheme::Dark), &measure, scale, &dir).unwrap().into_iter().chain(tune)
            {
                let bytes = std::fs::read(&path).unwrap();
                assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() > 200, "{}", path.display());
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn renders_the_blob_to_png() {
        let dir = std::env::temp_dir().join(format!("mochi-render-blob-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let measure = TextMeasurer::new().unwrap();
        for scale in [1.0, 1.5, 2.0] {
            for path in render_blob(&sample_theme(Scheme::Dark), &measure, scale, &dir).unwrap() {
                let bytes = std::fs::read(&path).unwrap();
                assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() > 200, "{}", path.display());
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn renders_every_bit_to_png() {
        let dir = std::env::temp_dir().join(format!("mochi-render-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let measure = TextMeasurer::new().unwrap();
        let theme = sample_theme(Scheme::Dark);
        for kind in KINDS {
            let pages = pages(kind).iter().map(|&p| (true, Some(p), 2.0));
            for (open, page, scale) in
                [(false, None, 1.0), (false, None, 2.0), (true, None, 1.5)].into_iter().chain(pages)
            {
                if let Some(path) = render(kind, open, page, &theme, &measure, scale, &dir).unwrap() {
                    let bytes = std::fs::read(&path).unwrap();
                    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "{}", path.display());
                    assert!(bytes.len() > 200, "{} is suspiciously small", path.display());
                }
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
