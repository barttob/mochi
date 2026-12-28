//! Snap's rules that need no window: zones and layouts, which zone a point or a key leads to, and saved sets of
//! windows (workspaces) with the text they are kept as (`snap.txt`).

use crate::geometry::Rect;

/// Zones and saved places are kept in hundredths of a percent of a screen's work area.
const WHOLE: i32 = 10_000;
/// A window this close to a zone on every side is in it, pixels: some apps size themselves in steps.
const SLACK: i32 = 24;

/// A named part of a screen.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Zone {
    pub name: String,
    x: u16,
    y: u16,
    w: u16,
    h: u16,
}

impl Zone {
    /// Reads `x y width height`, in percent of the work area.
    pub fn parse(name: &str, text: &str) -> Result<Self, String> {
        let numbers: Option<Vec<f32>> = text.split_whitespace().map(|word| word.parse().ok()).collect();
        let Some([x, y, w, h]) = numbers.as_deref().and_then(|n| <[f32; 4]>::try_from(n).ok()) else {
            return Err(format!("\"{text}\" must be x y width height in percent, such as \"0 0 50 100\""));
        };
        let part = |value: f32| (value * 100.0).round();
        let fits = |at: f32, size: f32| part(at) >= 0.0 && part(size) >= 500.0 && part(at) + part(size) <= WHOLE as f32;
        if !fits(x, w) || !fits(y, h) {
            return Err(format!("\"{text}\" must stay within 0 to 100, at least 5 wide and high"));
        }
        let part = |value: f32| part(value) as u16;
        Ok(Self { name: name.to_string(), x: part(x), y: part(y), w: part(w), h: part(h) })
    }

    /// Where the zone is on `work`, pixels, with `gap` pixels between zones and around them.
    pub fn rect(&self, work: Rect, gap: i32) -> Rect {
        let area = Rect::new(work.x + gap / 2, work.y + gap / 2, work.width - gap, work.height - gap);
        let along = |from: i32, size: i32, part: u16| from + (i64::from(size) * i64::from(part) / 10_000) as i32;
        let (x, right) = (along(area.x, area.width, self.x), along(area.x, area.width, self.x + self.w));
        let (y, bottom) = (along(area.y, area.height, self.y), along(area.y, area.height, self.y + self.h));
        let half = gap - gap / 2;
        Rect::new(x + gap / 2, y + gap / 2, (right - x - half - gap / 2).max(1), (bottom - y - half - gap / 2).max(1))
    }
}

/// The layouts Mochi has, by name.
pub const LAYOUTS: [&str; 5] = ["halves", "thirds", "quarters", "focus", "main"];

/// A layout's zones in the order they are numbered, for screens of either shape.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Layout {
    wide: Vec<Zone>,
    /// For a screen that is higher than wide.
    upright: Vec<Zone>,
}

impl Layout {
    /// One of `LAYOUTS`. On an upright screen it divides the height where it would divide the width.
    pub fn built_in(name: &str) -> Option<Self> {
        type Places = &'static [(&'static str, &'static str)];
        const QUARTERS: Places = &[
            ("top left", "0 0 50 50"),
            ("top right", "50 0 50 50"),
            ("bottom left", "0 50 50 50"),
            ("bottom right", "50 50 50 50"),
        ];
        let (wide, upright): (Places, Places) = match name {
            "halves" => (
                &[("left", "0 0 50 100"), ("right", "50 0 50 100")],
                &[("top", "0 0 100 50"), ("bottom", "0 50 100 50")],
            ),
            "thirds" => (
                &[("left", "0 0 33.33 100"), ("centre", "33.33 0 33.34 100"), ("right", "66.67 0 33.33 100")],
                &[("top", "0 0 100 33.33"), ("centre", "0 33.33 100 33.34"), ("bottom", "0 66.67 100 33.33")],
            ),
            "quarters" => (QUARTERS, QUARTERS),
            "focus" => (
                &[("left", "0 0 25 100"), ("centre", "25 0 50 100"), ("right", "75 0 25 100")],
                &[("top", "0 0 100 25"), ("centre", "0 25 100 50"), ("bottom", "0 75 100 25")],
            ),
            "main" => (
                &[("main", "0 0 65 100"), ("top", "65 0 35 50"), ("bottom", "65 50 35 50")],
                &[("main", "0 0 100 65"), ("left", "0 65 50 35"), ("right", "50 65 50 35")],
            ),
            _ => return None,
        };
        let zones = |places: Places| {
            let zone = |(name, place): &(&str, &str)| Zone::parse(name, place).expect("built-in zones are right");
            in_order(places.iter().map(zone).collect())
        };
        Some(Self { wide: zones(wide), upright: zones(upright) })
    }

    /// The user's own zones, which stay as written on every screen.
    pub fn own(zones: Vec<Zone>) -> Self {
        let wide = in_order(zones);
        Self { upright: wide.clone(), wide }
    }

    /// The zones for a screen of the shape of `screen`.
    pub fn on(&self, screen: Rect) -> &[Zone] {
        if screen.height > screen.width { &self.upright } else { &self.wide }
    }
}

/// Zones in the order they are numbered: rows from the top, each from the left.
fn in_order(mut zones: Vec<Zone>) -> Vec<Zone> {
    zones.sort_by_key(|zone| (zone.y, zone.x));
    zones
}

/// The zone under a point: the smallest where they overlap.
pub fn at(zones: &[Rect], x: i32, y: i32) -> Option<usize> {
    let holds = |r: &Rect| x >= r.x && x < r.right() && y >= r.y && y < r.bottom();
    let area = |r: &Rect| i64::from(r.width) * i64::from(r.height);
    zones.iter().enumerate().filter(|(_, r)| holds(r)).min_by_key(|(_, r)| area(r)).map(|(i, _)| i)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// The zone a window is in.
pub fn zone_of(zones: &[Rect], window: Rect) -> Option<usize> {
    let near = |a: i32, b: i32| (a - b).abs() <= SLACK;
    let fits = |r: &Rect| {
        near(r.x, window.x)
            && near(r.y, window.y)
            && near(r.right(), window.right())
            && near(r.bottom(), window.bottom())
    };
    zones.iter().position(fits)
}

fn centre(r: Rect) -> (i32, i32) {
    (r.x + r.width / 2, r.y + r.height / 2)
}

/// How far `to` is from `from` in direction `dir`, counting ways aside double; None when it is not that way.
fn way(from: Rect, to: Rect, dir: Dir) -> Option<i64> {
    let ((x, y), (cx, cy)) = (centre(from), centre(to));
    let (ahead, aside) = match dir {
        Dir::Left => (x - cx, y - cy),
        Dir::Right => (cx - x, y - cy),
        Dir::Up => (y - cy, x - cx),
        Dir::Down => (cy - y, x - cx),
    };
    (ahead > SLACK).then_some(i64::from(ahead) + 2 * i64::from(aside.abs()))
}

/// Where a window goes from `window` in direction `dir`, among `screens`' zones: `here` is the window's own screen.
/// A window that is in no zone takes the nearest that way on its screen, or else the nearest there; one in a zone
/// goes on to the next, over to another screen at the edge. None when there is nothing further.
pub fn toward(screens: &[Vec<Rect>], here: usize, window: Rect, dir: Dir) -> Option<(usize, usize)> {
    let zones = screens.get(here)?;
    let nearest = |zones: &[Rect]| {
        let found = zones.iter().enumerate().filter_map(|(i, zone)| Some((way(window, *zone, dir)?, i)));
        found.min().map(|(_, i)| i)
    };
    if let Some(zone) = nearest(zones) {
        return Some((here, zone));
    }
    if zone_of(zones, window).is_none() {
        let (x, y) = centre(window);
        let off = |r: &Rect| {
            let (cx, cy) = centre(*r);
            i64::from((cx - x).abs()) + i64::from((cy - y).abs())
        };
        return zones.iter().enumerate().min_by_key(|(_, r)| off(r)).map(|(i, _)| (here, i));
    }
    let others = screens.iter().enumerate().filter(|(i, _)| *i != here);
    others
        .filter_map(|(i, zones)| nearest(zones).map(|zone| (way(window, zones[zone], dir), i, zone)))
        .min()
        .map(|(_, screen, zone)| (screen, zone))
}

/// How a window is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shown {
    #[default]
    Normal,
    Maximised,
    Minimised,
}

/// A window in a workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    /// Which app it is (`AppIdentity::key`), and what starts that app.
    pub key: String,
    pub target: String,
    pub title: String,
    /// 0 is the main screen.
    pub screen: usize,
    /// Its place when neither maximised nor minimised: x, y, width and height in hundredths of a percent.
    place: [i32; 4],
    pub shown: Shown,
}

impl Saved {
    pub fn new(key: String, target: String, title: String, screen: usize, shown: Shown) -> Self {
        let line = |text: String| text.replace(char::is_control, " ");
        Self { key: line(key), target: line(target), title: line(title), screen, place: [0, 0, WHOLE, WHOLE], shown }
    }

    /// At `rect` on `work`, pixels.
    pub fn at(mut self, rect: Rect, work: Rect) -> Self {
        let part = |at: i32, of: i32| (i64::from(at) * i64::from(WHOLE) / i64::from(of.max(1))) as i32;
        self.place = [
            part(rect.x - work.x, work.width),
            part(rect.y - work.y, work.height),
            part(rect.width, work.width),
            part(rect.height, work.height),
        ];
        self
    }

    /// Where it goes on `work`, pixels: the same share of it, moved inside when it would stick out entirely.
    pub fn rect(&self, work: Rect) -> Rect {
        let along = |part: i32, of: i32| ((i64::from(part) * i64::from(of) + 5_000) / i64::from(WHOLE)) as i32;
        let [x, y, w, h] = self.place;
        let (w, h) = (along(w, work.width).clamp(100, work.width.max(100)), along(h, work.height).max(60));
        let x = (work.x + along(x, work.width)).clamp(work.x - w / 2, work.right() - w / 2);
        let y = (work.y + along(y, work.height)).clamp(work.y, (work.bottom() - 40).max(work.y));
        Rect::new(x, y, w, h)
    }
}

/// A saved set of windows, front to back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    pub name: String,
    pub windows: Vec<Saved>,
}

/// An open window, to match with a saved one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    pub id: isize,
    pub key: String,
    pub title: String,
}

/// Which open window takes each saved one's place: of the same app, with the same title if there is one. Each open
/// window is taken once; `taken` ones not at all.
pub fn assign(saved: &[Saved], open: &[Open], taken: &[isize]) -> Vec<Option<isize>> {
    let mut found: Vec<Option<isize>> = vec![None; saved.len()];
    for same_title in [true, false] {
        for (i, wanted) in saved.iter().enumerate() {
            if found[i].is_some() {
                continue;
            }
            found[i] = open
                .iter()
                .find(|window| {
                    window.key == wanted.key
                        && (!same_title || window.title == wanted.title)
                        && !taken.contains(&window.id)
                        && !found.contains(&Some(window.id))
                })
                .map(|window| window.id);
        }
    }
    found
}

/// Reads `snap.txt`; lines that make no sense are passed over.
pub fn parse_workspaces(text: &str) -> Vec<Workspace> {
    let mut all: Vec<Workspace> = Vec::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields[..] {
            ["workspace", name] if !name.is_empty() && all.iter().all(|w| w.name != name) => {
                all.push(Workspace { name: name.to_string(), windows: Vec::new() });
            }
            ["window", key, target, screen, place, shown, title] => {
                let place: Option<Vec<i32>> = place.split(' ').map(|n| n.parse().ok()).collect();
                let shown = match shown {
                    "normal" => Shown::Normal,
                    "maximised" => Shown::Maximised,
                    "minimised" => Shown::Minimised,
                    _ => continue,
                };
                if let (Some(workspace), Ok(screen), Some(Ok(place))) =
                    (all.last_mut(), screen.parse(), place.map(<[i32; 4]>::try_from))
                    && place.iter().all(|part| (-100 * WHOLE..=100 * WHOLE).contains(part))
                {
                    let saved = Saved::new(key.into(), target.into(), title.into(), screen, shown);
                    workspace.windows.push(Saved { place, ..saved });
                }
            }
            _ => {}
        }
    }
    all
}

pub fn workspaces_text(all: &[Workspace]) -> String {
    let mut text = String::new();
    for workspace in all {
        text.push_str(&format!("workspace\t{}\n", workspace.name));
        for Saved { key, target, title, screen, place: [x, y, w, h], shown } in &workspace.windows {
            let shown = match shown {
                Shown::Normal => "normal",
                Shown::Maximised => "maximised",
                Shown::Minimised => "minimised",
            };
            text.push_str(&format!("window\t{key}\t{target}\t{screen}\t{x} {y} {w} {h}\t{shown}\t{title}\n"));
        }
    }
    text
}

/// A workspace's name as typed, without control characters and spaces around it; None when nothing is left.
pub fn clean_name(name: &str) -> Option<String> {
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let name: String = name.trim().chars().take(40).collect();
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Rect = Rect::new(-1000, 40, 1000, 600);

    const UPRIGHT: Rect = Rect::new(1920, 0, 600, 1000);

    fn rects(layout: &str, work: Rect) -> Vec<Rect> {
        spaced(layout, work, 8)
    }

    fn spaced(layout: &str, work: Rect, gap: i32) -> Vec<Rect> {
        Layout::built_in(layout).unwrap().on(work).iter().map(|zone| zone.rect(work, gap)).collect()
    }

    #[test]
    fn an_upright_screen_is_divided_from_top_to_bottom() {
        assert_eq!(rects("halves", UPRIGHT), [Rect::new(1928, 8, 584, 488), Rect::new(1928, 504, 584, 488)]);
        for layout in ["halves", "thirds", "focus"] {
            assert!(rects(layout, UPRIGHT).iter().all(|zone| zone.width == 584), "{layout} takes the whole width");
        }
        // A square screen counts as wide, and the user's own zones never turn.
        let halves = Layout::built_in("halves").unwrap();
        assert_eq!(halves.on(Rect::new(0, 0, 900, 900)), halves.on(WORK));
        let own = Layout::own(vec![Zone::parse("a", "0 0 50 100").unwrap()]);
        assert_eq!(own.on(UPRIGHT), own.on(WORK));
    }

    #[test]
    fn keys_move_within_an_upright_screen_and_beside_it() {
        let screens = [rects("halves", Rect::new(0, 0, 1920, 1080)), rects("halves", UPRIGHT)];
        let zone = |s: usize, z: usize| screens[s][z];
        assert_eq!(toward(&screens, 1, zone(1, 0), Dir::Down), Some((1, 1)));
        assert_eq!(toward(&screens, 1, zone(1, 1), Dir::Up), Some((1, 0)));
        assert_eq!(toward(&screens, 1, zone(1, 1), Dir::Down), None);
        assert_eq!(toward(&screens, 1, zone(1, 1), Dir::Left), Some((0, 1)), "the near half of the wide screen");
        assert!(matches!(toward(&screens, 0, zone(0, 1), Dir::Right), Some((1, _))));
    }

    #[test]
    fn zones_fill_the_work_area_with_even_gaps() {
        assert_eq!(rects("halves", WORK), [Rect::new(-992, 48, 488, 584), Rect::new(-496, 48, 488, 584)]);
        for (layout, work) in LAYOUTS.into_iter().flat_map(|layout| [(layout, WORK), (layout, UPRIGHT)]) {
            for gap in [0, 7, 16] {
                let zones = spaced(layout, work, gap);
                for (i, a) in zones.iter().enumerate() {
                    assert!(a.x >= work.x + gap / 2 && a.right() <= work.right() - gap / 2, "{layout} {gap} {a:?}");
                    assert!(a.y >= work.y + gap / 2 && a.bottom() <= work.bottom() - gap / 2, "{layout} {gap} {a:?}");
                    for b in &zones[i + 1..] {
                        let apart = a.right() + gap <= b.x + 1
                            || b.right() + gap <= a.x + 1
                            || a.bottom() + gap <= b.y + 1
                            || b.bottom() + gap <= a.y + 1;
                        assert!(apart, "{layout} with gap {gap}: {a:?} {b:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn reads_zones_and_says_what_is_wrong() {
        assert!(Zone::parse("a", " 0  0 33.3 100 ").is_ok());
        for bad in ["", "0 0 50", "0 0 50 100 1", "a b c d", "60 0 50 100", "-1 0 50 100", "0 0 2 100", "0 0 NaN 9"] {
            assert!(Zone::parse("a", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_smallest_zone_under_the_pointer_wins() {
        let zones = [Rect::new(0, 0, 100, 100), Rect::new(40, 40, 20, 20)];
        assert_eq!(at(&zones, 50, 50), Some(1));
        assert_eq!(at(&zones, 10, 10), Some(0));
        assert_eq!(at(&zones, 100, 10), None);
    }

    #[test]
    fn keys_go_from_zone_to_zone_and_on_to_the_next_screen() {
        let main = Rect::new(0, 0, 1920, 1080);
        let screens = [rects("quarters", main), rects("halves", WORK)];
        let loose = Rect::new(900, 500, 400, 300);
        assert_eq!(toward(&screens, 0, loose, Dir::Left), Some((0, 2)), "bottom left is nearest that way");
        let zone = |s: usize, z: usize| screens[s][z];
        assert_eq!(toward(&screens, 0, zone(0, 2), Dir::Up), Some((0, 0)));
        assert_eq!(toward(&screens, 0, zone(0, 0), Dir::Right), Some((0, 1)));
        assert_eq!(toward(&screens, 0, zone(0, 1), Dir::Right), None, "no screen there");
        assert_eq!(toward(&screens, 0, zone(0, 0), Dir::Left), Some((1, 1)), "the near half of the left screen");
        assert_eq!(toward(&screens, 1, zone(1, 1), Dir::Right), Some((0, 0)));
        // A window already at the very left, but in no zone, still takes one.
        assert_eq!(toward(&screens, 0, Rect::new(0, 0, 100, 100), Dir::Left), Some((0, 0)));
        // An app that sizes itself in steps is still in its zone.
        let r = zone(0, 0);
        assert_eq!(zone_of(&screens[0], Rect::new(r.x, r.y, r.width - 15, r.height - 9)), Some(0));
    }

    fn saved(key: &str, title: &str) -> Saved {
        Saved::new(key.into(), format!(r"C:\{key}.exe"), title.into(), 0, Shown::Normal)
    }

    fn open(id: isize, key: &str, title: &str) -> Open {
        Open { id, key: key.into(), title: title.into() }
    }

    #[test]
    fn saved_windows_find_their_own_first() {
        let set = [saved("code", "b"), saved("code", "a"), saved("mail", "Inbox"), saved("chat", "")];
        let windows = [open(1, "code", "a"), open(2, "code", "c"), open(3, "mail", "Inbox (2)"), open(4, "mail", "x")];
        assert_eq!(assign(&set, &windows, &[]), [Some(2), Some(1), Some(3), None]);
        assert_eq!(assign(&set, &windows, &[3]), [Some(2), Some(1), Some(4), None]);
    }

    #[test]
    fn places_follow_the_screens_size() {
        let window = saved("a", "").at(Rect::new(-500, 40, 500, 300), WORK);
        assert_eq!(window.rect(WORK), Rect::new(-500, 40, 500, 300));
        assert_eq!(window.rect(Rect::new(0, 0, 2000, 1000)), Rect::new(1000, 0, 1000, 500));
        let lost = saved("a", "").at(Rect::new(9000, 9000, 500, 300), WORK).rect(WORK);
        assert!(lost.x < WORK.right() && lost.y < WORK.bottom(), "{lost:?}");
    }

    #[test]
    fn text_round_trips_and_damage_is_passed_over() {
        let all = vec![
            Workspace {
                name: "Work".into(),
                windows: vec![
                    saved("code", "a\tb – c").at(Rect::new(-900, 90, 321, 234), WORK),
                    Saved { shown: Shown::Maximised, screen: 1, ..saved("mail", "") },
                ],
            },
            Workspace { name: "Empty".into(), windows: Vec::new() },
        ];
        assert_eq!(parse_workspaces(&workspaces_text(&all)), all);
        let damaged = "window\ta\tb\t0\t0 0 1 1\tnormal\tlost\nworkspace\tW\nwindow\ta\tb\tx\t0 0 1 1\tnormal\tt\n\
                       window\ta\tb\t0\t0 0 1\tnormal\tt\nwindow\ta\tb\t0\t0 0 1 1\tnormal\tkept\nworkspace\tW\n";
        let read = parse_workspaces(damaged);
        assert_eq!((read.len(), read[0].windows.len()), (1, 1));
        assert_eq!(clean_name(" My\tset \n"), Some("Myset".into()));
        assert_eq!(clean_name("  "), None);
    }
}
