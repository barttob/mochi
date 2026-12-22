//! What is pinned to Box: named groups of apps, files and folders of apps, the changes that can be made to them, and
//! the text they are kept as (`box.txt`).
//!
//! Something pinned is named by its key: an app's id in Start's list, or a full path. A key is pinned at most once,
//! and the names of groups and of folders are unique, so each change can name what it is about.

/// The group the first pin makes.
const FIRST_GROUP: &str = "Pinned";
const NEW_GROUP: &str = "Group";
const NEW_FOLDER: &str = "Folder";
/// Longest name of a group or folder, in characters.
const NAME: usize = 40;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pins {
    pub groups: Vec<Group>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    pub tiles: Vec<Tile>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tile {
    /// An app, a file or a folder on disk, by key.
    Pin(String),
    Folder(Folder),
}

/// Several pins behind one tile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub name: String,
    pub pins: Vec<String>,
}

/// Names a tile.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TileId {
    Pin(String),
    Folder(String),
}

/// Where tiles sit: a group or a folder, by name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    Group(String),
    Folder(String),
}

/// A change to the pins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PinEdit {
    /// Pin this key at the end of the first group.
    Pin(String),
    Unpin(String),
    /// Move a tile into `to`, in front of `before` or at the end. A folder cannot go into a folder.
    Move {
        tile: TileId,
        to: Place,
        before: Option<TileId>,
    },
    /// Move a tile one place on or back within its group or folder; at a group's end, into the next one.
    Nudge {
        tile: TileId,
        forward: bool,
    },
    /// Put a pin and `with` in a new folder where `with` is.
    Together {
        pin: String,
        with: String,
    },
    /// Put a pin in a new folder of its own, where it is.
    NewFolder(String),
    /// Move a pin out of its folder, to just after it.
    TakeOut(String),
    /// Put a folder's pins in its place.
    Unfold(String),
    /// Move a tile to a new group at the end.
    NewGroup(TileId),
    RenameGroup {
        from: String,
        to: String,
    },
    RenameFolder {
        from: String,
        to: String,
    },
    /// Swap a group with the one before or after it.
    MoveGroup {
        name: String,
        down: bool,
    },
}

/// What a change did, with the name of the group or folder it made or renamed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Changed {
    Pins,
    Group(String),
    Folder(String),
}

impl Tile {
    pub fn id(&self) -> TileId {
        match self {
            Self::Pin(key) => TileId::Pin(key.clone()),
            Self::Folder(folder) => TileId::Folder(folder.name.clone()),
        }
    }

    fn is(&self, id: &TileId) -> bool {
        match (self, id) {
            (Self::Pin(key), TileId::Pin(other)) => key == other,
            (Self::Folder(folder), TileId::Folder(name)) => folder.name == *name,
            _ => false,
        }
    }
}

impl Pins {
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    pub fn contains(&self, key: &str) -> bool {
        self.groups.iter().flat_map(|group| &group.tiles).any(|tile| match tile {
            Tile::Pin(pin) => pin == key,
            Tile::Folder(folder) => folder.pins.iter().any(|pin| pin == key),
        })
    }

    pub fn folder(&self, name: &str) -> Option<&Folder> {
        self.folders().find(|folder| folder.name == name)
    }

    /// Every folder, in order.
    pub fn folders(&self) -> impl Iterator<Item = &Folder> {
        self.groups.iter().flat_map(|group| &group.tiles).filter_map(|tile| match tile {
            Tile::Folder(folder) => Some(folder),
            Tile::Pin(_) => None,
        })
    }

    /// The name of the folder holding pin `key`.
    pub fn folder_of(&self, key: &str) -> Option<&str> {
        self.folders().find(|folder| folder.pins.iter().any(|pin| pin == key)).map(|folder| folder.name.as_str())
    }

    /// The name of the group holding `tile`, or holding the folder a pin is in.
    pub fn group_of(&self, tile: &TileId) -> Option<&str> {
        self.spot(tile).map(|(group, _)| self.groups[group].name.as_str())
    }

    /// Where `tile` is among the groups; for a pin in a folder, where that folder is.
    fn spot(&self, tile: &TileId) -> Option<(usize, usize)> {
        self.groups.iter().enumerate().find_map(|(g, group)| {
            let at = group.tiles.iter().position(|t| {
                t.is(tile)
                    || matches!((t, tile), (Tile::Folder(f), TileId::Pin(key)) if f.pins.iter().any(|pin| pin == key))
            });
            at.map(|i| (g, i))
        })
    }

    fn folder_mut(&mut self, name: &str) -> Option<&mut Folder> {
        self.groups.iter_mut().flat_map(|group| &mut group.tiles).find_map(|tile| match tile {
            Tile::Folder(folder) if folder.name == name => Some(folder),
            _ => None,
        })
    }

    /// Takes `tile` from wherever it is, leaving an emptied group or folder for `tidy`.
    fn take(&mut self, tile: &TileId) -> Option<Tile> {
        let (g, i) = self.spot(tile)?;
        if self.groups[g].tiles[i].is(tile) {
            return Some(self.groups[g].tiles.remove(i));
        }
        let (Tile::Folder(folder), TileId::Pin(key)) = (&mut self.groups[g].tiles[i], tile) else { return None };
        folder.pins.retain(|pin| pin != key);
        Some(Tile::Pin(key.clone()))
    }

    /// Drops folders and groups with nothing in them.
    fn tidy(&mut self) {
        for group in &mut self.groups {
            group.tiles.retain(|tile| !matches!(tile, Tile::Folder(folder) if folder.pins.is_empty()));
        }
        self.groups.retain(|group| !group.tiles.is_empty());
    }

    fn free_group(&self, wanted: &str) -> String {
        free_name(wanted, |name| self.groups.iter().any(|group| group.name == name))
    }

    fn free_folder(&self, wanted: &str) -> String {
        free_name(wanted, |name| self.folder(name).is_some())
    }

    /// Makes `edit`; None when it changes nothing (what it names is gone, or is so already).
    pub fn apply(&mut self, edit: &PinEdit) -> Option<Changed> {
        let changed = self.change(edit)?;
        self.tidy();
        Some(changed)
    }

    fn change(&mut self, edit: &PinEdit) -> Option<Changed> {
        match edit {
            PinEdit::Pin(key) => {
                if key.is_empty() || key.chars().any(char::is_control) || self.contains(key) {
                    return None;
                }
                if self.groups.is_empty() {
                    self.groups.push(Group { name: FIRST_GROUP.into(), tiles: Vec::new() });
                }
                self.groups[0].tiles.push(Tile::Pin(key.clone()));
            }
            PinEdit::Unpin(key) => {
                self.take(&TileId::Pin(key.clone()))?;
            }
            PinEdit::Move { tile, to, before } => return self.move_tile(tile, to, before.as_ref()),
            PinEdit::Nudge { tile, forward } => return self.nudge(tile, *forward),
            PinEdit::Together { pin, with } => {
                if pin == with || self.folder_of(with).is_some() || !self.contains(with) {
                    return None;
                }
                let Tile::Pin(pin) = self.take(&TileId::Pin(pin.clone()))? else { return None };
                return self.wrap(with, Some(pin));
            }
            PinEdit::NewFolder(key) => {
                if self.folder_of(key).is_some() {
                    return None;
                }
                return self.wrap(key, None);
            }
            PinEdit::TakeOut(key) => {
                self.folder_of(key)?;
                let tile = TileId::Pin(key.clone());
                let (g, i) = self.spot(&tile)?;
                let taken = self.take(&tile)?;
                self.groups[g].tiles.insert(i + 1, taken);
            }
            PinEdit::Unfold(name) => {
                let (g, i) = self.spot(&TileId::Folder(name.clone()))?;
                let Tile::Folder(folder) = self.groups[g].tiles.remove(i) else { return None };
                self.groups[g].tiles.splice(i..i, folder.pins.into_iter().map(Tile::Pin));
            }
            PinEdit::NewGroup(tile) => {
                let name = self.free_group(NEW_GROUP);
                let taken = self.take(tile)?;
                self.groups.push(Group { name: name.clone(), tiles: vec![taken] });
                return Some(Changed::Group(name));
            }
            PinEdit::RenameGroup { from, to } => {
                let to = clean(to).filter(|to| to != from)?;
                let at = self.groups.iter().position(|group| group.name == *from)?;
                let name = self.free_group(&to);
                self.groups[at].name.clone_from(&name);
                return Some(Changed::Group(name));
            }
            PinEdit::RenameFolder { from, to } => {
                let to = clean(to).filter(|to| to != from)?;
                let name = self.free_folder(&to);
                self.folder_mut(from)?.name.clone_from(&name);
                return Some(Changed::Folder(name));
            }
            PinEdit::MoveGroup { name, down } => {
                let at = self.groups.iter().position(|group| group.name == *name)?;
                let other = if *down { at + 1 } else { at.checked_sub(1)? };
                if other >= self.groups.len() {
                    return None;
                }
                self.groups.swap(at, other);
            }
        }
        Some(Changed::Pins)
    }

    /// Puts the pin `key`, and `more` after it, in a new folder where the pin is.
    fn wrap(&mut self, key: &str, more: Option<String>) -> Option<Changed> {
        let name = self.free_folder(NEW_FOLDER);
        let (g, i) = self.spot(&TileId::Pin(key.to_string()))?;
        let pins = std::iter::once(key.to_string()).chain(more).collect();
        self.groups[g].tiles[i] = Tile::Folder(Folder { name: name.clone(), pins });
        Some(Changed::Folder(name))
    }

    fn move_tile(&mut self, tile: &TileId, to: &Place, before: Option<&TileId>) -> Option<Changed> {
        if before == Some(tile) {
            return None;
        }
        let old = self.clone();
        match to {
            Place::Group(name) => {
                let group = self.groups.iter().position(|group| group.name == *name)?;
                let taken = self.take(tile)?;
                let tiles = &mut self.groups[group].tiles;
                let at = before.and_then(|id| tiles.iter().position(|t| t.is(id))).unwrap_or(tiles.len());
                tiles.insert(at, taken);
            }
            Place::Folder(name) => {
                self.folder(name)?;
                let TileId::Pin(key) = tile else { return None };
                self.take(tile)?;
                let pins = &mut self.folder_mut(name)?.pins;
                let at = match before {
                    Some(TileId::Pin(id)) => pins.iter().position(|pin| pin == id),
                    _ => None,
                };
                pins.insert(at.unwrap_or(pins.len()), key.clone());
            }
        }
        (*self != old).then_some(Changed::Pins)
    }

    fn nudge(&mut self, tile: &TileId, forward: bool) -> Option<Changed> {
        let next = |at: usize, len: usize| if forward { Some(at + 1).filter(|n| *n < len) } else { at.checked_sub(1) };
        if let TileId::Pin(key) = tile
            && let Some(folder) = self.folder_of(key).map(str::to_string)
        {
            let pins = &mut self.folder_mut(&folder)?.pins;
            let at = pins.iter().position(|pin| pin == key)?;
            let other = next(at, pins.len())?;
            pins.swap(at, other);
            return Some(Changed::Pins);
        }
        let (g, i) = self.spot(tile)?;
        if let Some(other) = next(i, self.groups[g].tiles.len()) {
            self.groups[g].tiles.swap(i, other);
        } else {
            let other = next(g, self.groups.len())?;
            let taken = self.groups[g].tiles.remove(i);
            let tiles = &mut self.groups[other].tiles;
            tiles.insert(if forward { 0 } else { tiles.len() }, taken);
        }
        Some(Changed::Pins)
    }

    /// Reads `box.txt`; lines it does not know, and keys pinned already, are passed over.
    pub fn parse(text: &str) -> Self {
        let mut pins = Self::default();
        for line in text.lines() {
            let Some((word, value)) = line.split_once('\t') else { continue };
            if word == "group" {
                let name = pins.free_group(&clean(value).unwrap_or_else(|| NEW_GROUP.into()));
                pins.groups.push(Group { name, tiles: Vec::new() });
                continue;
            }
            if pins.groups.is_empty() {
                pins.groups.push(Group { name: FIRST_GROUP.into(), tiles: Vec::new() });
            }
            let fresh = !value.is_empty() && !pins.contains(value);
            let folder_name = pins.free_folder(&clean(value).unwrap_or_else(|| NEW_FOLDER.into()));
            let Some(group) = pins.groups.last_mut() else { continue };
            match word {
                "pin" if fresh => group.tiles.push(Tile::Pin(value.to_string())),
                "folder" => group.tiles.push(Tile::Folder(Folder { name: folder_name, pins: Vec::new() })),
                "in" if fresh => {
                    if let Some(Tile::Folder(folder)) = group.tiles.last_mut() {
                        folder.pins.push(value.to_string());
                    }
                }
                _ => {}
            }
        }
        pins.tidy();
        pins
    }

    pub fn to_text(&self) -> String {
        let mut text = String::new();
        let mut line = |word: &str, value: &str| {
            text.push_str(word);
            text.push('\t');
            text.push_str(value);
            text.push('\n');
        };
        for group in &self.groups {
            line("group", &group.name);
            for tile in &group.tiles {
                match tile {
                    Tile::Pin(key) => line("pin", key),
                    Tile::Folder(folder) => {
                        line("folder", &folder.name);
                        folder.pins.iter().for_each(|pin| line("in", pin));
                    }
                }
            }
        }
        text
    }
}

/// `wanted`, or the first of `wanted 2`, `wanted 3` … that is not taken.
fn free_name(wanted: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(wanted) {
        return wanted.to_string();
    }
    (2..).map(|n| format!("{wanted} {n}")).find(|name| !taken(name)).expect("numbers do not run out")
}

/// A typed name without control characters and spaces around it, cut to `NAME`; None when nothing is left.
fn clean(name: &str) -> Option<String> {
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let name: String = name.trim().chars().take(NAME).collect();
    let name = name.trim_end();
    (!name.is_empty()).then(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pin(key: &str) -> TileId {
        TileId::Pin(key.into())
    }

    /// `pins` in one line: groups between `|`, folders in brackets.
    fn short(pins: &Pins) -> String {
        let groups = pins.groups.iter().map(|group| {
            let tiles = group.tiles.iter().map(|tile| match tile {
                Tile::Pin(key) => key.clone(),
                Tile::Folder(folder) => format!("{}[{}]", folder.name, folder.pins.join(" ")),
            });
            format!("{}: {}", group.name, tiles.collect::<Vec<_>>().join(" "))
        });
        groups.collect::<Vec<_>>().join(" | ")
    }

    fn with(keys: &[&str]) -> Pins {
        let mut pins = Pins::default();
        for key in keys {
            assert_eq!(pins.apply(&PinEdit::Pin(key.to_string())), Some(Changed::Pins));
        }
        pins
    }

    #[test]
    fn pins_once_and_forgets_empty_groups() {
        let mut pins = with(&["a", "b"]);
        assert_eq!(short(&pins), "Pinned: a b");
        assert_eq!(pins.apply(&PinEdit::Pin("a".into())), None);
        assert_eq!(pins.apply(&PinEdit::Pin("a\tb".into())), None, "would break the file");
        assert_eq!(pins.apply(&PinEdit::Unpin("c".into())), None);
        pins.apply(&PinEdit::Unpin("a".into())).unwrap();
        pins.apply(&PinEdit::Unpin("b".into())).unwrap();
        assert!(pins.is_empty());
    }

    #[test]
    fn folders_are_made_filled_and_emptied() {
        let mut pins = with(&["a", "b", "c", "d"]);
        let made = pins.apply(&PinEdit::Together { pin: "a".into(), with: "c".into() });
        assert_eq!(made, Some(Changed::Folder("Folder".into())));
        assert_eq!(short(&pins), "Pinned: b Folder[c a] d");
        assert_eq!(pins.apply(&PinEdit::Together { pin: "b".into(), with: "c".into() }), None, "already in a folder");
        assert!(pins.contains("b"), "a refused change loses nothing");
        assert_eq!(pins.apply(&PinEdit::NewFolder("d".into())), Some(Changed::Folder("Folder 2".into())));
        let into = |tile| PinEdit::Move { tile, to: Place::Folder("Folder".into()), before: Some(pin("a")) };
        pins.apply(&into(pin("d"))).unwrap();
        assert_eq!(short(&pins), "Pinned: b Folder[c d a]", "the emptied folder is gone");
        assert_eq!(pins.apply(&into(TileId::Folder("Folder".into()))), None, "no folders in folders");
        pins.apply(&PinEdit::TakeOut("d".into())).unwrap();
        assert_eq!(short(&pins), "Pinned: b Folder[c a] d");
        assert_eq!(pins.apply(&PinEdit::TakeOut("d".into())), None);
        pins.apply(&PinEdit::Unfold("Folder".into())).unwrap();
        assert_eq!(short(&pins), "Pinned: b c a d");
    }

    #[test]
    fn tiles_move_between_groups() {
        let mut pins = with(&["a", "b", "c"]);
        assert_eq!(pins.apply(&PinEdit::NewGroup(pin("a"))), Some(Changed::Group("Group".into())));
        assert_eq!(short(&pins), "Pinned: b c | Group: a");
        let to = |tile, group: &str, before| PinEdit::Move { tile, to: Place::Group(group.into()), before };
        pins.apply(&to(pin("c"), "Group", Some(pin("a")))).unwrap();
        assert_eq!(short(&pins), "Pinned: b | Group: c a");
        assert_eq!(pins.apply(&to(pin("c"), "Group", Some(pin("a")))), None, "it is there already");
        assert_eq!(pins.apply(&to(pin("c"), "Gone", None)), None);
        assert_eq!(pins.apply(&to(pin("gone"), "Group", None)), None);
        pins.apply(&to(pin("b"), "Group", None)).unwrap();
        assert_eq!(short(&pins), "Group: c a b");
        pins.apply(&PinEdit::NewFolder("a".into())).unwrap();
        pins.apply(&to(pin("a"), "Group", None)).unwrap();
        assert_eq!(short(&pins), "Group: c b a", "out of its folder");
    }

    #[test]
    fn nudges_go_on_into_the_next_group() {
        let mut pins = with(&["a", "b", "c"]);
        pins.apply(&PinEdit::NewGroup(pin("c"))).unwrap();
        let nudge = |forward| PinEdit::Nudge { tile: pin("a"), forward };
        assert_eq!(pins.apply(&nudge(false)), None);
        pins.apply(&nudge(true)).unwrap();
        assert_eq!(short(&pins), "Pinned: b a | Group: c");
        pins.apply(&nudge(true)).unwrap();
        assert_eq!(short(&pins), "Pinned: b | Group: a c");
        pins.apply(&nudge(false)).unwrap();
        assert_eq!(short(&pins), "Pinned: b a | Group: c");
        pins.apply(&PinEdit::Together { pin: "a".into(), with: "b".into() }).unwrap();
        pins.apply(&nudge(false)).unwrap();
        assert_eq!(short(&pins), "Pinned: Folder[a b] | Group: c");
        assert_eq!(pins.apply(&nudge(false)), None, "stays in its folder");
    }

    #[test]
    fn names_stay_unique_and_clean() {
        let mut pins = with(&["a", "b"]);
        pins.apply(&PinEdit::NewGroup(pin("b"))).unwrap();
        let rename = |from: &str, to: &str| PinEdit::RenameGroup { from: from.into(), to: to.into() };
        assert_eq!(pins.apply(&rename("Group", " Pinned\t")), Some(Changed::Group("Pinned 2".into())));
        assert_eq!(pins.apply(&rename("Pinned 2", "  ")), None);
        assert_eq!(pins.apply(&rename("Pinned 2", "Pinned 2")), None);
        assert_eq!(pins.apply(&rename("Pinned 2", &"x".repeat(90))), Some(Changed::Group("x".repeat(NAME))));
        pins.apply(&PinEdit::MoveGroup { name: "Pinned".into(), down: true }).unwrap();
        assert_eq!(pins.groups[1].name, "Pinned");
        assert_eq!(pins.apply(&PinEdit::MoveGroup { name: "Pinned".into(), down: true }), None);
    }

    #[test]
    fn text_round_trips_and_damage_is_passed_over() {
        let mut pins = with(&["Microsoft.X!App", r"C:\My files\a b.txt", "c"]);
        pins.apply(&PinEdit::Together { pin: "c".into(), with: "Microsoft.X!App".into() }).unwrap();
        pins.apply(&PinEdit::NewGroup(pin(r"C:\My files\a b.txt"))).unwrap();
        assert_eq!(Pins::parse(&pins.to_text()), pins);
        let damaged = "pin\ta\nnonsense\ngroup\tWork\nin\tb\npin\ta\npin\tc\nfolder\tEmpty\ngroup\tWork\npin\td\n";
        assert_eq!(short(&Pins::parse(damaged)), "Pinned: a | Work: c | Work 2: d");
        assert!(Pins::parse("").is_empty());
    }
}
