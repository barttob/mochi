//! What Box shows and what keys, clicks, typing and dragging do to it, decided without a window so it can be tested.

use std::collections::HashMap;
use std::sync::Arc;

use mochi_core::command::{Action, Invocation};
use mochi_core::events::{BoxApp, BoxNews, IconRef};
use mochi_core::pins::{Changed, PinEdit, Pins, Place, Tile, TileId};
use mochi_ui::edit::{Change, Clipboard, Edit, Editor};
use mochi_ui::{RectF, glyph};
use mochi_windows::window::Modifiers;

use crate::layout::{Area, Dir, Layout, Placed};

/// The power buttons, as in the Power Bit's menu: glyph, label and command.
pub const POWER: [(char, &str, &str); 5] = [
    (glyph::LOCK, "Lock", "power.lock"),
    (glyph::SLEEP, "Sleep", "power.sleep"),
    (glyph::SIGN_OUT, "Sign out", "power.signout"),
    (glyph::RESTART, "Restart", "power.restart"),
    (glyph::POWER, "Shut down", "power.shutdown"),
];
const ACCOUNT_SETTINGS: &str = "ms-settings:yourinfo";
/// The pointer moves this far before a press becomes a drag, DIPs.
const DRAG_AFTER: f32 = 6.0;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Page {
    #[default]
    Pinned,
    All,
    /// An open folder, by name.
    Folder(String),
}

impl Page {
    pub fn title(&self) -> &str {
        match self {
            Self::Pinned => "Pinned",
            Self::All => "All apps",
            Self::Folder(name) => name,
        }
    }
}

/// Something in Box that can be clicked and focused.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Id {
    Page(Page),
    /// Out of a folder.
    Back,
    /// A group's heading.
    Group(String),
    /// An app, or a file or folder that is pinned, by key.
    Pin(String),
    Folder(String),
    /// A recent file, by path.
    Recent(String),
    Account,
    /// By its place in `POWER`.
    Power(usize),
}

impl Id {
    fn tile(&self) -> Option<TileId> {
        match self {
            Self::Pin(key) => Some(TileId::Pin(key.clone())),
            Self::Folder(name) => Some(TileId::Folder(name.clone())),
            _ => None,
        }
    }
}

/// A key Box answers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Move(Dir),
    /// Ctrl+Left and Ctrl+Right: moves the focused tile.
    Nudge {
        forward: bool,
    },
    Tab {
        back: bool,
    },
    /// Ctrl+Tab.
    OtherPage,
    PageUp,
    PageDown,
    First,
    Last,
    Activate,
    Menu,
    /// F2: names the focused group or folder.
    Rename,
    /// Unpins the focused tile.
    Delete,
    Backspace,
    Escape,
}

/// The Box key a key press is, if any.
pub fn key(vk: u16, modifiers: Modifiers) -> Option<Key> {
    let Modifiers { shift, ctrl, alt } = modifiers;
    if alt {
        return None;
    }
    Some(match vk {
        0x25 if ctrl => Key::Nudge { forward: false },
        0x27 if ctrl => Key::Nudge { forward: true },
        0x25 => Key::Move(Dir::Left),
        0x26 => Key::Move(Dir::Up),
        0x27 => Key::Move(Dir::Right),
        0x28 => Key::Move(Dir::Down),
        0x09 if ctrl => Key::OtherPage,
        0x09 => Key::Tab { back: shift },
        0x21 => Key::PageUp,
        0x22 => Key::PageDown,
        0x24 => Key::First,
        0x23 => Key::Last,
        0x0D | 0x20 => Key::Activate,
        0x5D => Key::Menu,
        0x79 if shift => Key::Menu,
        0x71 => Key::Rename,
        0x2E => Key::Delete,
        0x08 => Key::Backspace,
        0x1B => Key::Escape,
        _ => return None,
    })
}

/// What the window does after a change of state.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    None,
    Redraw,
    /// Do this and close.
    Run(Action),
    /// The pins shown have changed so: have the service change and keep its own.
    Edit(PinEdit),
    /// Hand over to Pop with this text, everything typed so far.
    Type(String),
    /// Close, giving the keyboard back.
    Close,
}

/// What an entry of a menu does.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Run(Action),
    Edit(PinEdit),
    Open(Page),
    /// Type a new name for this group or folder.
    Name(Place),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    pub items: Vec<(String, Do)>,
    pub selected: usize,
    /// Its top left corner, where there is room, DIPs.
    pub anchor: (f32, f32),
}

/// A name being typed.
#[derive(Clone, Debug, PartialEq)]
pub struct Naming {
    pub what: Place,
    pub text: Editor,
}

/// A tile being dragged.
#[derive(Clone, Debug, PartialEq)]
pub struct Drag {
    pub tile: Id,
    /// The pointer, DIPs.
    pub at: (f32, f32),
    /// What letting go here does, and where to show that.
    pub drop: Option<(PinEdit, Mark)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    /// A line where the tile goes in.
    Line(RectF),
    /// Something that takes the tile.
    Around(RectF),
}

/// How something with an icon looks: its name and what `shell.launch` starts it by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named<'a> {
    pub name: &'a str,
    pub target: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub apps: Arc<[BoxApp]>,
    /// The apps have been read.
    pub loaded: bool,
    pub pins: Pins,
    /// Box has a column for recent files; without one the account and power are a line at the bottom.
    pub recent_column: bool,
    pub recent: Vec<String>,
    pub account: String,
    /// By target; None while asked for, and when there is none.
    pub icons: HashMap<String, Option<IconRef>>,
    /// Typing opens Pop.
    pub pop: bool,
    pub page: Page,
    /// The first row on show.
    pub scroll: usize,
    pub focus: Option<Id>,
    pub hover: Option<Id>,
    pub menu: Option<Menu>,
    pub naming: Option<Naming>,
    pub drag: Option<Drag>,
    /// Pressed, and may become a drag: what and where.
    pub(crate) pressed: Option<(Id, f32, f32)>,
    /// Typed since Box opened, until Pop takes over.
    pub(crate) typed: String,
}

/// What follows the last `\` of a path.
pub fn file_name(path: &str) -> &str {
    path.trim_end_matches('\\').rsplit('\\').next().filter(|name| !name.is_empty()).unwrap_or(path)
}

fn is_path(key: &str) -> bool {
    key.starts_with(r"\\") || key.get(1..3) == Some(r":\")
}

fn command(name: &str, arg: &str) -> Action {
    Action::Command(Invocation::with_arg(name, arg))
}

impl State {
    /// Takes the service's news; true when what is on show may have changed.
    pub fn news(&mut self, news: BoxNews) -> bool {
        match news {
            BoxNews::Apps(apps) => {
                self.apps = apps;
                self.loaded = true;
            }
            BoxNews::Pins(pins) => {
                if self.pins == pins {
                    return false;
                }
                self.pins = pins;
                self.settle();
            }
            BoxNews::Recent(recent) => self.recent = recent,
            BoxNews::Account(account) => self.account = account,
            BoxNews::Icons(icons) => self.icons.extend(icons),
        }
        true
    }

    /// Starts again as Box opens: at the pins, or at all apps while nothing is pinned.
    pub fn open(&mut self) {
        self.close();
        self.page = if self.pins.is_empty() { Page::All } else { Page::Pinned };
    }

    /// Forgets where the user was.
    pub fn close(&mut self) {
        self.focus = None;
        self.hover = None;
        self.menu = None;
        self.naming = None;
        self.drag = None;
        self.pressed = None;
        self.scroll = 0;
        self.typed.clear();
    }

    /// The service has stopped, and its icons with it.
    pub fn forget_service(&mut self) {
        self.apps = Arc::default();
        self.loaded = false;
        self.icons.clear();
        self.recent.clear();
    }

    fn app(&self, key: &str) -> Option<&BoxApp> {
        self.apps.iter().find(|app| app.id == key)
    }

    /// How the app, file or folder `key` looks; None for an app that is not installed (any more).
    pub fn look_of<'a>(&'a self, key: &'a str) -> Option<Named<'a>> {
        match self.app(key) {
            Some(app) => Some(Named { name: &app.name, target: format!(r"shell:AppsFolder\{}", app.id) }),
            None if is_path(key) => Some(Named { name: file_name(key), target: key.to_string() }),
            None => None,
        }
    }

    pub fn is_shown(&self, tile: &Tile) -> bool {
        match tile {
            Tile::Pin(key) => self.look_of(key).is_some(),
            Tile::Folder(folder) => folder.pins.iter().any(|key| self.look_of(key).is_some()),
        }
    }

    /// Leaves a folder that is gone.
    fn settle(&mut self) {
        if let Page::Folder(name) = &self.page
            && self.pins.folder(name).is_none()
        {
            self.go(Page::Pinned);
        }
    }

    fn go(&mut self, page: Page) {
        self.page = page;
        self.scroll = 0;
        self.focus = None;
        self.hover = None;
    }

    fn focus_on(&mut self, placed: Option<Placed>, layout: &Layout) -> Effect {
        let Some(placed) = placed else { return Effect::None };
        self.focus = Some(placed.id.clone());
        self.scroll = placed.row.map_or(layout.scroll, |row| layout.reveal(row));
        Effect::Redraw
    }

    pub(crate) fn focus_id(&mut self, id: &Id, layout: &Layout) -> Effect {
        self.focus_on(layout.find(id), layout)
    }

    pub fn key(&mut self, key: Key, layout: &Layout) -> Effect {
        self.pressed = None;
        if self.drag.take().is_some() {
            return Effect::Redraw;
        }
        if self.naming.is_some() {
            return self.naming_key(key);
        }
        if self.menu.is_some() {
            return self.menu_key(key);
        }
        let focus = self.focus.clone();
        match key {
            Key::Move(dir) => self.focus_on(layout.step(focus.as_ref(), dir), layout),
            Key::Tab { back } => self.focus_on(layout.tab(focus.as_ref(), back), layout),
            Key::PageUp => self.focus_on(layout.page(focus.as_ref(), -(layout.shown as i64)), layout),
            Key::PageDown => self.focus_on(layout.page(focus.as_ref(), layout.shown as i64), layout),
            Key::First => self.focus_on(layout.page(focus.as_ref(), -(layout.rows.len() as i64)), layout),
            Key::Last => self.focus_on(layout.page(focus.as_ref(), layout.rows.len() as i64), layout),
            Key::OtherPage => {
                self.go(if self.page == Page::All { Page::Pinned } else { Page::All });
                Effect::Redraw
            }
            Key::Activate => focus.map_or(Effect::None, |id| self.activate(&id, layout)),
            Key::Menu => {
                let Some(placed) = focus.as_ref().and_then(|id| layout.find(id)) else { return Effect::None };
                self.open_menu(placed.id, (placed.rect.x + 16.0, placed.rect.bottom() - 4.0))
            }
            Key::Rename => match focus {
                Some(Id::Group(name)) => self.name(Place::Group(name)),
                Some(Id::Folder(name)) => self.name(Place::Folder(name)),
                _ => Effect::None,
            },
            Key::Nudge { forward } if self.page != Page::All => match focus.as_ref().and_then(Id::tile) {
                Some(tile) => self.edit(PinEdit::Nudge { tile, forward }),
                None => Effect::None,
            },
            Key::Delete if self.page != Page::All => match focus {
                Some(Id::Pin(key)) => self.edit(PinEdit::Unpin(key)),
                _ => Effect::None,
            },
            Key::Nudge { .. } | Key::Delete => Effect::None,
            Key::Backspace | Key::Escape => match (&self.page, key) {
                (Page::Folder(_), _) => self.leave_folder(),
                (_, Key::Escape) => Effect::Close,
                _ => Effect::None,
            },
        }
    }

    fn leave_folder(&mut self) -> Effect {
        if let Page::Folder(name) = std::mem::take(&mut self.page) {
            self.go(Page::Pinned);
            self.focus = Some(Id::Folder(name));
        }
        Effect::Redraw
    }

    fn naming_key(&mut self, key: Key) -> Effect {
        match key {
            Key::Escape => {
                self.naming = None;
                Effect::Redraw
            }
            _ => Effect::None,
        }
    }

    /// An editing key in the name being typed.
    pub fn edit_name(&mut self, edit: Edit, clipboard: &dyn Clipboard) -> Effect {
        match self.naming.as_mut().map(|naming| naming.text.apply(edit, clipboard)) {
            None | Some(Change::None) => Effect::None,
            Some(_) => Effect::Redraw,
        }
    }

    /// Enter in a name being typed. The Space key types, so it is not `Key::Activate` here.
    pub fn enter(&mut self) -> Option<Effect> {
        let Naming { what, text } = self.naming.take()?;
        let text = text.to_string();
        Some(self.edit(match what {
            Place::Group(from) => PinEdit::RenameGroup { from, to: text },
            Place::Folder(from) => PinEdit::RenameFolder { from, to: text },
        }))
    }

    fn menu_key(&mut self, key: Key) -> Effect {
        let Some(menu) = &mut self.menu else { return Effect::None };
        let count = menu.items.len();
        match key {
            Key::Move(Dir::Down) | Key::Tab { back: false } => menu.selected = (menu.selected + 1) % count,
            Key::Move(Dir::Up) | Key::Tab { back: true } => menu.selected = (menu.selected + count - 1) % count,
            Key::First => menu.selected = 0,
            Key::Last => menu.selected = count - 1,
            Key::Activate => {
                let selected = menu.selected;
                return self.choose(selected);
            }
            Key::Escape | Key::Menu => self.menu = None,
            _ => return Effect::None,
        }
        Effect::Redraw
    }

    /// Runs entry `index` of the open menu.
    pub fn choose(&mut self, index: usize) -> Effect {
        let Some(menu) = self.menu.take() else { return Effect::None };
        match menu.items.into_iter().nth(index).map(|(_, item)| item) {
            Some(Do::Run(action)) => Effect::Run(action),
            Some(Do::Edit(edit)) => self.edit(edit),
            Some(Do::Open(page)) => {
                self.go(page);
                Effect::Redraw
            }
            Some(Do::Name(what)) => self.name(what),
            None => Effect::Redraw,
        }
    }

    fn name(&mut self, what: Place) -> Effect {
        let (Place::Group(text) | Place::Folder(text)) = &what;
        self.naming = Some(Naming { text: Editor::selected(text), what });
        Effect::Redraw
    }

    /// Changes the pins shown at once, ahead of the service, and asks for a name where one was made.
    fn edit(&mut self, edit: PinEdit) -> Effect {
        let Some(changed) = self.pins.apply(&edit) else { return Effect::Redraw };
        let new = matches!(edit, PinEdit::NewFolder(_) | PinEdit::Together { .. } | PinEdit::NewGroup(_));
        match (&edit, changed) {
            (_, Changed::Group(name)) if new => {
                self.name(Place::Group(name));
            }
            (_, Changed::Folder(name)) if new => {
                self.focus = Some(Id::Folder(name.clone()));
                self.name(Place::Folder(name));
            }
            (PinEdit::RenameFolder { from, .. }, Changed::Folder(name)) => {
                if self.page == Page::Folder(from.clone()) {
                    self.page = Page::Folder(name.clone());
                }
                if self.focus == Some(Id::Folder(from.clone())) {
                    self.focus = Some(Id::Folder(name));
                }
            }
            (PinEdit::RenameGroup { from, .. }, Changed::Group(name))
                if self.focus == Some(Id::Group(from.clone())) =>
            {
                self.focus = Some(Id::Group(name));
            }
            _ => {}
        }
        self.settle();
        Effect::Edit(edit)
    }

    /// What clicking `id`, or Enter on it, does.
    pub fn activate(&mut self, id: &Id, layout: &Layout) -> Effect {
        match id {
            Id::Page(page) => {
                let keyboard = self.focus.is_some();
                self.go(page.clone());
                // Only the keyboard shows where it is.
                self.focus = keyboard.then(|| id.clone());
            }
            Id::Back => return self.leave_folder(),
            Id::Folder(name) => self.go(Page::Folder(name.clone())),
            Id::Group(_) => {
                let anchor = layout.find(id).map_or((0.0, 0.0), |placed| (placed.rect.x + 16.0, placed.rect.bottom()));
                return self.open_menu(id, anchor);
            }
            Id::Pin(key) => match self.look_of(key) {
                Some(look) => return Effect::Run(command("shell.launch", &look.target)),
                None => return Effect::None,
            },
            Id::Recent(path) => return Effect::Run(command("shell.launch", path)),
            Id::Account => return Effect::Run(Action::Open(ACCOUNT_SETTINGS.into())),
            Id::Power(index) => return Effect::Run(Action::command(POWER[*index].2)),
        }
        Effect::Redraw
    }

    /// Opens the menu of `id`, when it has one.
    pub fn open_menu(&mut self, id: &Id, anchor: (f32, f32)) -> Effect {
        let items = self.menu_of(id);
        if items.is_empty() {
            return Effect::None;
        }
        self.focus = Some(id.clone());
        self.menu = Some(Menu { items, selected: 0, anchor });
        Effect::Redraw
    }

    fn menu_of(&self, id: &Id) -> Vec<(String, Do)> {
        let mut items: Vec<(String, Do)> = Vec::new();
        let mut add = |label: &str, item: Do| items.push((label.to_string(), item));
        match id {
            Id::Pin(key) => {
                let Some(look) = self.look_of(key) else { return items };
                add("Open", Do::Run(command("shell.launch", &look.target)));
                let app = self.app(key);
                if app.is_some_and(|app| app.admin) {
                    add("Run as administrator", Do::Run(command("shell.admin", &look.target)));
                }
                if let Some(path) = app.map_or(Some(key), |app| app.path.as_ref()) {
                    add("Open file location", Do::Run(command("shell.reveal", path)));
                }
                if !self.pins.contains(key) {
                    add("Pin to Box", Do::Edit(PinEdit::Pin(key.clone())));
                    return items;
                }
                if self.page != Page::All {
                    let tile = TileId::Pin(key.clone());
                    let folder = self.pins.folder_of(key);
                    if folder.is_some() {
                        add("Take out of the folder", Do::Edit(PinEdit::TakeOut(key.clone())));
                    } else {
                        add("New folder", Do::Edit(PinEdit::NewFolder(key.clone())));
                    }
                    for other in self.pins.folders().filter(|other| Some(other.name.as_str()) != folder) {
                        let to = Place::Folder(other.name.clone());
                        let edit = PinEdit::Move { tile: tile.clone(), to, before: None };
                        add(&format!("Move to folder {}", other.name), Do::Edit(edit));
                    }
                    self.groups_menu(&tile, &mut add);
                }
                add("Unpin from Box", Do::Edit(PinEdit::Unpin(key.clone())));
            }
            Id::Folder(name) => {
                add("Open", Do::Open(Page::Folder(name.clone())));
                add("Rename", Do::Name(Place::Folder(name.clone())));
                self.groups_menu(&TileId::Folder(name.clone()), &mut add);
                add("Take everything out", Do::Edit(PinEdit::Unfold(name.clone())));
            }
            Id::Group(name) => {
                add("Rename", Do::Name(Place::Group(name.clone())));
                let at = self.pins.groups.iter().position(|group| group.name == *name).unwrap_or(0);
                if at > 0 {
                    add("Move up", Do::Edit(PinEdit::MoveGroup { name: name.clone(), down: false }));
                }
                if at + 1 < self.pins.groups.len() {
                    add("Move down", Do::Edit(PinEdit::MoveGroup { name: name.clone(), down: true }));
                }
            }
            Id::Recent(path) => {
                add("Open", Do::Run(command("shell.launch", path)));
                add("Open file location", Do::Run(command("shell.reveal", path)));
                if self.pins.contains(path) {
                    add("Unpin from Box", Do::Edit(PinEdit::Unpin(path.clone())));
                } else {
                    add("Pin to Box", Do::Edit(PinEdit::Pin(path.clone())));
                }
            }
            Id::Page(_) | Id::Back | Id::Account | Id::Power(_) => {}
        }
        items
    }

    /// Entries that move `tile` to another group.
    fn groups_menu(&self, tile: &TileId, add: &mut impl FnMut(&str, Do)) {
        let own = self.pins.group_of(tile);
        for group in self.pins.groups.iter().filter(|group| Some(group.name.as_str()) != own) {
            let to = Place::Group(group.name.clone());
            let edit = PinEdit::Move { tile: tile.clone(), to, before: None };
            add(&format!("Move to group {}", group.name), Do::Edit(edit));
        }
        add("Move to a new group", Do::Edit(PinEdit::NewGroup(tile.clone())));
    }

    /// A character typed: part of a name, or the start of a search.
    pub fn type_char(&mut self, ch: char, layout: &Layout) -> Effect {
        if ch.is_control() || self.menu.is_some() || self.drag.is_some() {
            return Effect::None;
        }
        if let Some(naming) = &mut self.naming {
            naming.text.type_char(ch);
            return Effect::Redraw;
        }
        // Space presses what has focus; only inside a search is it text.
        if ch == ' ' && self.typed.is_empty() {
            return Effect::None;
        }
        if self.pop {
            self.typed.push(ch);
            return Effect::Type(self.typed.clone());
        }
        self.jump(ch, layout)
    }

    /// A search has begun and Pop has not taken over yet.
    pub fn is_typing(&self) -> bool {
        !self.typed.is_empty()
    }

    /// Without Pop: goes to the first app starting with `ch`, or the next one after the focused app.
    fn jump(&mut self, ch: char, layout: &Layout) -> Effect {
        let starts = |app: &&BoxApp| {
            app.name.trim_start().chars().next().is_some_and(|first| first.to_lowercase().eq(ch.to_lowercase()))
        };
        let hits: Vec<&BoxApp> = self.apps.iter().filter(starts).collect();
        let at = hits.iter().position(|app| self.focus == Some(Id::Pin(app.id.clone())) && self.page == Page::All);
        let Some(app) = hits.get(at.map_or(0, |at| (at + 1) % hits.len())) else { return Effect::None };
        let id = Id::Pin(app.id.clone());
        if self.page != Page::All {
            // Its row is known once the page is laid out; `shown_page` scrolls there.
            self.go(Page::All);
            self.focus = Some(id);
            return Effect::Redraw;
        }
        self.focus_on(layout.find(&id), layout)
    }

    /// Brings the focused thing on show after a page was laid out anew; true when that scrolled.
    pub fn shown_page(&mut self, layout: &Layout) -> bool {
        self.scroll = layout.scroll;
        let Some(Placed { visible: false, row: Some(row), .. }) = self.focus.as_ref().and_then(|id| layout.find(id))
        else {
            return false;
        };
        self.scroll = layout.reveal(row);
        self.scroll != layout.scroll
    }

    /// Scrolls the main area, or moves in an open menu.
    pub fn wheel(&mut self, notches: i32, layout: &Layout) -> Effect {
        if let Some(menu) = &mut self.menu {
            let last = menu.items.len() as i32 - 1;
            menu.selected = (menu.selected as i32 + notches).clamp(0, last) as usize;
            return Effect::Redraw;
        }
        let next = (layout.scroll as i64 + i64::from(notches)).clamp(0, layout.last_scroll() as i64) as usize;
        if next == layout.scroll {
            return Effect::None;
        }
        self.scroll = next;
        // Focus must stay on something visible, or the next redraw would scroll back to it.
        self.focus = None;
        self.hover = None;
        Effect::Redraw
    }

    /// The left button went down on `id`, which may start a drag.
    pub fn press(&mut self, id: Option<&Id>, x: f32, y: f32) {
        let draggable = self.page != Page::All && self.menu.is_none() && self.naming.is_none();
        self.pressed = id.filter(|id| draggable && id.tile().is_some()).map(|id| (id.clone(), x, y));
    }

    /// The pointer moved.
    pub fn moved(&mut self, x: f32, y: f32, layout: &Layout) -> Effect {
        if self.drag.is_none()
            && let Some((id, from_x, from_y)) = &self.pressed
            && (x - from_x).hypot(y - from_y) >= DRAG_AFTER
        {
            self.drag = Some(Drag { tile: id.clone(), at: (x, y), drop: None });
            self.hover = None;
        }
        if let Some(drag) = &self.drag {
            let tile = drag.tile.clone();
            let drop = tile.tile().and_then(|tile| self.drop_at(&tile, x, y, layout));
            self.drag = Some(Drag { tile, at: (x, y), drop });
            return Effect::Redraw;
        }
        let hover = layout.hit(x, y).filter(|_| self.menu.is_none()).cloned();
        if hover == self.hover {
            return Effect::None;
        }
        self.hover = hover;
        Effect::Redraw
    }

    /// Ends a drag without doing anything.
    pub fn cancel_drag(&mut self) -> Effect {
        self.pressed = None;
        if self.drag.take().is_some() { Effect::Redraw } else { Effect::None }
    }

    /// Lets go of a dragged tile; None when nothing was dragged and this is a click.
    pub fn release(&mut self) -> Option<Effect> {
        self.pressed = None;
        let drag = self.drag.take()?;
        Some(drag.drop.map_or(Effect::Redraw, |(edit, _)| self.edit(edit)))
    }

    /// What letting go of `tile` at a point does.
    fn drop_at(&self, tile: &TileId, x: f32, y: f32, layout: &Layout) -> Option<(PinEdit, Mark)> {
        let under = layout.placed().find(|placed| placed.visible && placed.rect.contains(x, y));
        let into = |to: Place, before: Option<TileId>| PinEdit::Move { tile: tile.clone(), to, before };
        if let Page::Folder(name) = &self.page {
            let TileId::Pin(key) = tile else { return None };
            let pins = &self.pins.folder(name)?.pins;
            return match under {
                Some(placed) if *placed.id == Id::Back => {
                    Some((PinEdit::TakeOut(key.clone()), Mark::Around(placed.rect)))
                }
                Some(Placed { id: Id::Pin(over), rect, .. }) => {
                    let tiles: Vec<TileId> = pins.iter().cloned().map(TileId::Pin).collect();
                    let (before, mark) = beside(&tiles, &TileId::Pin(over.clone()), tile, x, rect);
                    Some((into(Place::Folder(name.clone()), before), mark))
                }
                _ => None,
            };
        }
        if let Some(Placed { id, rect, area: Area::Main, .. }) = under {
            if let Id::Group(name) = id {
                let group = self.pins.groups.iter().find(|group| group.name == *name)?;
                let first = group.tiles.iter().map(Tile::id).find(|first| first != tile);
                let line = RectF::new(rect.x, rect.bottom() - 3.0, rect.w, 3.0);
                return Some((into(Place::Group(name.clone()), first), Mark::Line(line)));
            }
            let over = id.tile()?;
            if over == *tile {
                return None;
            }
            // The middle of a tile takes what is dropped on it; its sides are the places beside it.
            if let TileId::Pin(pin) = tile
                && (0.25..0.75).contains(&((x - rect.x) / rect.w))
            {
                let edit = match &over {
                    TileId::Pin(with) => PinEdit::Together { pin: pin.clone(), with: with.clone() },
                    TileId::Folder(name) => into(Place::Folder(name.clone()), None),
                };
                return Some((edit, Mark::Around(rect)));
            }
            let group = self.pins.groups.iter().find(|group| Some(group.name.as_str()) == self.pins.group_of(&over))?;
            let tiles: Vec<TileId> = group.tiles.iter().map(Tile::id).collect();
            let (before, mark) = beside(&tiles, &over, tile, x, rect);
            return Some((into(Place::Group(group.name.clone()), before), mark));
        }
        // Beside or below the tiles: the end of the group above.
        if !layout.main.contains(x, y) {
            return None;
        }
        let last = layout.placed().filter(|p| p.visible && p.area == Area::Main && p.rect.y <= y).last()?;
        let group = match last.id {
            Id::Group(name) => name.clone(),
            id => self.pins.group_of(&id.tile()?)?.to_string(),
        };
        let line = RectF::new(last.rect.right() - 3.0, last.rect.y, 3.0, last.rect.h);
        Some((into(Place::Group(group), None), Mark::Line(line)))
    }
}

/// The place left or right of `over` (whichever half `x` is in) among `tiles`, as the tile to go in front of.
fn beside(tiles: &[TileId], over: &TileId, moving: &TileId, x: f32, rect: RectF) -> (Option<TileId>, Mark) {
    let left = x < rect.x + rect.w / 2.0;
    let line = RectF::new(if left { rect.x } else { rect.right() - 3.0 }, rect.y, 3.0, rect.h);
    let at = tiles.iter().position(|tile| tile == over).unwrap_or(tiles.len());
    let after = tiles.iter().skip(if left { at } else { at + 1 });
    (after.into_iter().find(|tile| *tile != moving).cloned(), Mark::Line(line))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::layout::tests::lay;

    pub(crate) fn pin(key: &str) -> Id {
        Id::Pin(key.into())
    }

    pub(crate) fn app(name: &str) -> BoxApp {
        BoxApp { id: name.into(), name: name.into(), path: Some(format!(r"C:\Apps\{name}.exe")), admin: true }
    }

    /// `count` apps named `app 00`, `app 01` …, two recent files, nothing pinned.
    pub(crate) fn state(count: usize) -> State {
        State {
            apps: (0..count).map(|i| app(&format!("app {i:02}"))).collect(),
            loaded: true,
            recent_column: true,
            recent: vec![r"C:\Docs\plan.docx".into(), r"C:\Docs\sum.xlsx".into()],
            pop: true,
            ..State::default()
        }
    }

    fn pinned(keys: &[&str]) -> State {
        let mut state = state(12);
        for key in keys {
            state.pins.apply(&PinEdit::Pin(key.to_string())).unwrap();
        }
        state
    }

    fn press(state: &mut State, key: Key) -> Effect {
        let layout = lay(state);
        state.key(key, &layout)
    }

    fn launch(target: &str) -> Effect {
        Effect::Run(command("shell.launch", target))
    }

    /// Picks the entry called `label` from the menu of `id`.
    fn pick(state: &mut State, id: &Id, label: &str) -> Effect {
        assert_eq!(state.open_menu(id, (0.0, 0.0)), Effect::Redraw);
        let items = &state.menu.as_ref().unwrap().items;
        let labels: Vec<&String> = items.iter().map(|(label, _)| label).collect();
        let index = items.iter().position(|(l, _)| l == label).unwrap_or_else(|| panic!("{label} not in {labels:?}"));
        state.choose(index)
    }

    #[test]
    fn opens_at_the_pins_when_there_are_any() {
        let mut s = state(3);
        s.open();
        assert_eq!(s.page, Page::All);
        s.pins.apply(&PinEdit::Pin("app 01".into()));
        s.open();
        assert_eq!(s.page, Page::Pinned);
    }

    #[test]
    fn enter_starts_what_the_arrows_reach() {
        let mut s = pinned(&["app 01", r"C:\Docs\plan.docx", "gone"]);
        assert_eq!(press(&mut s, Key::Activate), Effect::None, "nothing has focus yet");
        press(&mut s, Key::Move(Dir::Down));
        assert_eq!(press(&mut s, Key::Activate), launch(r"shell:AppsFolder\app 01"));
        press(&mut s, Key::Move(Dir::Right));
        assert_eq!(press(&mut s, Key::Activate), launch(r"C:\Docs\plan.docx"));
        press(&mut s, Key::Move(Dir::Right));
        assert!(matches!(s.focus, Some(Id::Recent(_))), "an app that is not installed takes no place: {:?}", s.focus);
        let layout = lay(&s);
        assert_eq!(s.activate(&Id::Power(0), &layout), Effect::Run(Action::command("power.lock")));
        assert_eq!(s.activate(&Id::Account, &layout), Effect::Run(Action::Open(ACCOUNT_SETTINGS.into())));
    }

    #[test]
    fn typing_goes_to_pop_whole() {
        let mut s = state(3);
        let layout = lay(&s);
        assert_eq!(s.type_char(' ', &layout), Effect::None);
        assert_eq!(s.type_char('\r', &layout), Effect::None);
        assert_eq!(s.type_char('v', &layout), Effect::Type("v".into()));
        assert_eq!(s.type_char(' ', &layout), Effect::Type("v ".into()), "typed before Pop took over");
        s.open();
        assert_eq!(s.type_char('n', &layout), Effect::Type("n".into()));
    }

    #[test]
    fn without_pop_a_letter_jumps_to_its_apps() {
        let mut s = state(0);
        s.apps = ["Alpha", "Beta", "bravo"].map(app).into();
        s.pop = false;
        for expected in ["Beta", "bravo", "Beta"] {
            let layout = lay(&s);
            assert_eq!(s.type_char('b', &layout), Effect::Redraw);
            assert_eq!((s.page.clone(), s.focus.clone()), (Page::All, Some(pin(expected))));
        }
        let layout = lay(&s);
        assert_eq!(s.type_char('z', &layout), Effect::None);
    }

    #[test]
    fn escape_leaves_menu_then_folder_then_box() {
        let mut s = pinned(&["app 01", "app 02"]);
        s.pins.apply(&PinEdit::NewFolder("app 01".into()));
        s.focus = Some(Id::Folder("Folder".into()));
        press(&mut s, Key::Activate);
        assert_eq!(s.page, Page::Folder("Folder".into()));
        press(&mut s, Key::Move(Dir::Down));
        press(&mut s, Key::Menu);
        assert!(s.menu.is_some());
        assert_eq!(press(&mut s, Key::Escape), Effect::Redraw);
        assert!(s.menu.is_none() && s.page != Page::Pinned);
        assert_eq!(press(&mut s, Key::Escape), Effect::Redraw);
        assert_eq!((s.page.clone(), s.focus.clone()), (Page::Pinned, Some(Id::Folder("Folder".into()))));
        assert_eq!(press(&mut s, Key::Escape), Effect::Close);
    }

    #[test]
    fn menus_pin_group_and_fold() {
        let mut s = state(4);
        s.page = Page::All;
        assert_eq!(pick(&mut s, &pin("app 00"), "Pin to Box"), Effect::Edit(PinEdit::Pin("app 00".into())));
        pick(&mut s, &pin("app 01"), "Pin to Box");
        let recent = r"C:\Docs\sum.xlsx";
        pick(&mut s, &Id::Recent(recent.into()), "Pin to Box");
        assert!(s.pins.contains(recent));

        s.page = Page::Pinned;
        pick(&mut s, &pin("app 01"), "New folder");
        // A new folder asks for its name; characters go there, not to Pop.
        let layout = lay(&s);
        s.edit_name(Edit::SelectAll, &std::cell::RefCell::default());
        for ch in "My apps".chars() {
            assert_eq!(s.type_char(ch, &layout), Effect::Redraw);
        }
        let renamed = PinEdit::RenameFolder { from: "Folder".into(), to: "My apps".into() };
        assert_eq!(s.enter(), Some(Effect::Edit(renamed)));
        assert_eq!(s.focus, Some(Id::Folder("My apps".into())));
        assert_eq!(s.enter(), None, "Enter is the window's again");

        pick(&mut s, &pin("app 00"), "Move to folder My apps");
        assert_eq!(s.pins.folder("My apps").unwrap().pins, ["app 01", "app 00"]);
        pick(&mut s, &Id::Folder("My apps".into()), "Move to a new group");
        press(&mut s, Key::Escape);
        assert_eq!(s.pins.groups.len(), 2);
        assert!(s.naming.is_none());
        s.page = Page::Folder("My apps".into());
        pick(&mut s, &pin("app 00"), "Take out of the folder");
        pick(&mut s, &pin("app 01"), "Unpin from Box");
        assert_eq!(s.page, Page::Pinned, "the emptied folder is gone");
    }

    #[test]
    fn keys_move_name_and_unpin_tiles() {
        let mut s = pinned(&["app 01", "app 02"]);
        s.focus = Some(pin("app 01"));
        press(&mut s, Key::Nudge { forward: true });
        assert_eq!(s.pins.groups[0].tiles[1], Tile::Pin("app 01".into()));
        assert_eq!(press(&mut s, Key::Delete), Effect::Edit(PinEdit::Unpin("app 01".into())));
        s.focus = Some(Id::Group("Pinned".into()));
        press(&mut s, Key::Rename);
        let end = Edit::Move { to: mochi_ui::edit::To::End, select: false };
        s.edit_name(end, &std::cell::RefCell::default());
        s.edit_name(Edit::Erase(mochi_ui::edit::To::Left), &std::cell::RefCell::default());
        assert_eq!(s.naming.as_ref().unwrap().text, "Pinne");
        s.page = Page::All;
        s.naming = None;
        s.focus = Some(pin("app 02"));
        assert_eq!(press(&mut s, Key::Delete), Effect::None, "All apps is not the place to unpin by key");
    }

    #[test]
    fn dragging_reorders_and_makes_folders() {
        let mut s = pinned(&["app 01", "app 02", "app 03"]);
        let drag = |s: &mut State, from: &str, to: &Id, at: f32| {
            let layout = lay(s);
            let (a, b) = (layout.find(&pin(from)).unwrap().rect, layout.find(to).unwrap().rect);
            s.press(Some(&pin(from)), a.x + 30.0, a.y + 30.0);
            s.moved(a.x + 32.0, a.y + 30.0, &layout);
            assert!(s.drag.is_none(), "a twitch is still a click");
            s.moved(b.x + b.w * at, b.y + b.h / 2.0, &layout);
            s.release()
        };
        let keys = |s: &State| -> Vec<TileId> { s.pins.groups[0].tiles.iter().map(Tile::id).collect() };
        let ids = |keys: &[&str]| -> Vec<TileId> { keys.iter().map(|key| TileId::Pin(key.to_string())).collect() };
        assert!(matches!(drag(&mut s, "app 01", &pin("app 03"), 0.9), Some(Effect::Edit(_))));
        assert_eq!(keys(&s), ids(&["app 02", "app 03", "app 01"]));
        drag(&mut s, "app 01", &pin("app 02"), 0.1);
        assert_eq!(keys(&s), ids(&["app 01", "app 02", "app 03"]));
        assert_eq!(drag(&mut s, "app 01", &pin("app 02"), 0.1), Some(Effect::Redraw), "it is there already");
        drag(&mut s, "app 01", &pin("app 02"), 0.5);
        assert_eq!(s.pins.folder("Folder").unwrap().pins, ["app 02", "app 01"]);
        s.naming = None;
        drag(&mut s, "app 03", &Id::Folder("Folder".into()), 0.5);
        assert_eq!(s.pins.folder("Folder").unwrap().pins.len(), 3);
        s.page = Page::Folder("Folder".into());
        drag(&mut s, "app 03", &Id::Back, 0.5);
        assert_eq!(s.pins.folder_of("app 03"), None);

        // Let go outside, or Escape: nothing happens.
        s.page = Page::Pinned;
        let before = s.pins.clone();
        let layout = lay(&s);
        let from = layout.find(&pin("app 03")).unwrap().rect;
        s.press(Some(&pin("app 03")), from.x + 9.0, from.y + 9.0);
        s.moved(-50.0, -50.0, &layout);
        assert_eq!(s.release(), Some(Effect::Redraw));
        s.press(Some(&pin("app 03")), from.x + 9.0, from.y + 9.0);
        s.moved(from.x + 90.0, from.y + 9.0, &layout);
        assert_eq!(s.key(Key::Escape, &layout), Effect::Redraw);
        assert_eq!(s.release(), None);
        assert_eq!(s.pins, before);
    }

    #[test]
    fn news_from_the_service_replaces_what_is_shown() {
        let mut s = pinned(&["app 01"]);
        s.pins.apply(&PinEdit::NewFolder("app 01".into()));
        s.page = Page::Folder("Folder".into());
        assert!(!s.news(BoxNews::Pins(s.pins.clone())), "the service agreeing changes nothing");
        assert!(s.news(BoxNews::Pins(Pins::default())));
        assert_eq!(s.page, Page::Pinned);
    }

    #[test]
    fn the_wheel_scrolls_whole_rows() {
        let mut s = state(90);
        s.page = Page::All;
        s.focus = Some(pin("app 00"));
        let layout = lay(&s);
        assert_eq!(s.wheel(-1, &layout), Effect::None);
        assert_eq!(s.wheel(2, &layout), Effect::Redraw);
        let layout = lay(&s);
        assert_eq!(layout.scroll, 2);
        assert!(!s.shown_page(&layout), "nothing pulls the page back");
        s.focus = Some(pin("app 89"));
        assert!(s.shown_page(&layout));
        assert!(lay(&s).find(&pin("app 89")).unwrap().visible);
    }
}
