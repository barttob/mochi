//! The icons apps have added now: applying their `Shell_NotifyIcon` messages, naming them with keys that last
//! between runs, and the state the Bar shows, in the saved order.

use std::time::{Duration, Instant};

use mochi_core::events::{IconRef, TrayIcon, TrayState};
use mochi_windows::icons;
use mochi_windows::tray::{self, Callback, IconAction, IconMessage};

use super::saved::Saved;

/// An icon counts as recent this long after its picture or tooltip changes.
pub(crate) const RECENT: Duration = Duration::from_secs(60);
/// Replaced icon copies live this long, so a frame painted before the change reaches the Bar still has them.
const GRACE: Duration = Duration::from_secs(5);

/// Finds an icon's app from its window: the executable's full path and a name.
pub(crate) type Resolve = dyn Fn(isize) -> Option<(String, String)>;

struct Live {
    key: String,
    owner: isize,
    id: u32,
    guid: Option<String>,
    callback: u32,
    version: u32,
    show_tip: bool,
    hidden: bool,
    /// Mochi's copy, and the app's handle it was copied from.
    icon: Option<IconRef>,
    source: isize,
    tip: String,
    app: String,
    changed: Option<Instant>,
}

impl Live {
    fn callback(&self) -> Callback {
        Callback { owner: self.owner, id: self.id, message: self.callback, version: self.version }
    }
}

/// The key of an icon: its GUID, else its app's executable path (lower case) and its id.
pub(crate) fn key(guid: Option<&str>, exe: Option<&str>, id: u32) -> String {
    match (guid, exe) {
        (Some(guid), _) => guid.to_owned(),
        (None, Some(exe)) => format!("{}|{id}", exe.to_lowercase()),
        (None, None) => format!("unknown|{id}"),
    }
}

#[derive(Default)]
pub(crate) struct Icons {
    live: Vec<Live>,
    /// Replaced copies and when to destroy them.
    retired: Vec<(Instant, IconRef)>,
}

impl Icons {
    /// Applies one message; true when what the Bar shows changed. Learns new keys into `saved` (true in the second
    /// value when it must be written).
    pub(crate) fn receive(
        &mut self,
        mut message: IconMessage,
        saved: &mut Saved,
        now: Instant,
        resolve: &Resolve,
    ) -> (bool, bool) {
        let found = match &message.guid {
            Some(guid) => self.live.iter().position(|live| live.guid.as_ref() == Some(guid)),
            None => self.live.iter().position(|live| live.owner == message.owner && live.id == message.id),
        };
        match (message.action, found) {
            (IconAction::Delete, Some(at)) => {
                let live = self.live.remove(at);
                self.retire(live.icon, now);
                (!live.hidden, false)
            }
            (IconAction::SetVersion, Some(at)) => {
                self.live[at].version = message.version.unwrap_or_default();
                (false, false)
            }
            // Apps add their icons again when asked to; that is no change of theirs.
            (IconAction::Add | IconAction::Modify, Some(at)) => {
                let again = message.action == IconAction::Add;
                (self.apply(at, &mut message, now, again), false)
            }
            // A change to an icon added while Explorer's taskbar was first is as good as adding it.
            (IconAction::Add | IconAction::Modify, None)
                if message.action == IconAction::Add || message.icon_source.is_some() =>
            {
                let (exe, app) = resolve(message.owner).unzip();
                let mut key = key(message.guid.as_deref(), exe.as_deref(), message.id);
                // Two copies of one app give the same key; the later gets a number.
                let base = key.clone();
                let mut n = 2;
                while self.live.iter().any(|live| live.key == key) {
                    key = format!("{base}|{n}");
                    n += 1;
                }
                // Only version 4 has `NIF_SHOWTIP`. An icon first met in a change set its version before Mochi came.
                let version = if message.action == IconAction::Modify && message.show_tip { 4 } else { 0 };
                let learned = saved.remember(&key, |key| self.live.iter().any(|live| live.key == key));
                self.live.push(Live {
                    key,
                    owner: message.owner,
                    id: message.id,
                    guid: message.guid.clone(),
                    callback: 0,
                    version,
                    show_tip: false,
                    hidden: false,
                    icon: None,
                    source: 0,
                    tip: String::new(),
                    app: app.unwrap_or_default(),
                    changed: None,
                });
                let at = self.live.len() - 1;
                self.apply(at, &mut message, now, true);
                (!self.live[at].hidden, learned)
            }
            _ => (false, false),
        }
    }

    /// Applies an add or modify to a known icon; true when what the Bar shows changed. One that is `added` does not
    /// count as recent.
    fn apply(&mut self, at: usize, message: &mut IconMessage, now: Instant, added: bool) -> bool {
        let live = &mut self.live[at];
        let was_hidden = live.hidden;
        let mut shown = false;
        let mut changed = false;
        // Icons named by GUID may change window; a message naming none keeps the one known.
        if message.owner != 0 {
            live.owner = message.owner;
        }
        if let Some(callback) = message.callback {
            live.callback = callback;
        }
        if message.version.is_some() {
            live.version = message.version.unwrap_or_default();
        }
        if live.show_tip != message.show_tip {
            live.show_tip = message.show_tip;
            shown = true;
        }
        if let Some(hidden) = message.hidden {
            live.hidden = hidden;
        }
        if let Some(icon) = message.take_icon() {
            let source = message.icon_source.unwrap_or_default();
            changed |= source != live.source;
            live.source = source;
            let old = std::mem::replace(&mut live.icon, icon);
            shown = true;
            self.retire(old, now);
        }
        let live = &mut self.live[at];
        if let Some(tip) = message.tip.take()
            && tip != live.tip
        {
            live.tip = tip;
            changed = true;
        }
        if changed && !added {
            live.changed = Some(now);
        }
        shown |= changed;
        // A hidden icon's changes are not seen; showing or hiding one is.
        (shown && !live.hidden) || was_hidden != live.hidden
    }

    fn retire(&mut self, icon: Option<IconRef>, now: Instant) {
        if let Some(icon) = icon {
            self.retired.push((now + GRACE, icon));
        }
    }

    /// Destroys retired copies whose time has come; returns when the next one is due.
    pub(crate) fn bury(&mut self, now: Instant) -> Option<Instant> {
        self.retired.retain(|&(due, icon)| {
            let keep = due > now;
            if !keep {
                icons::destroy(icon);
            }
            keep
        });
        self.retired.iter().map(|&(due, _)| due).min()
    }

    /// Forgets icons whose window has gone; true when any was shown.
    pub(crate) fn prune(&mut self, now: Instant) -> bool {
        self.remove_where(now, |live| !tray::alive(live.owner))
    }

    /// Forgets every icon (the tray went back to Windows); true when any was shown.
    pub(crate) fn clear(&mut self, now: Instant) -> bool {
        self.remove_where(now, |_| true)
    }

    fn remove_where(&mut self, now: Instant, gone: impl Fn(&Live) -> bool) -> bool {
        let mut shown = false;
        let mut kept = Vec::with_capacity(self.live.len());
        for live in std::mem::take(&mut self.live) {
            if gone(&live) {
                shown |= !live.hidden;
                self.retire(live.icon, now);
            } else {
                kept.push(live);
            }
        }
        self.live = kept;
        shown
    }

    /// Where clicks on the icon go, and whether its app shows its own pop-up.
    pub(crate) fn target(&self, key: &str) -> Option<(Callback, bool)> {
        let live = self.live.iter().find(|live| live.key == key)?;
        Some((live.callback(), tray::own_popup(live.version, live.show_tip)))
    }

    /// Forgets one icon (its app has gone).
    pub(crate) fn remove(&mut self, key: &str, now: Instant) -> bool {
        self.remove_where(now, |live| live.key == key)
    }

    /// True when an icon with this key is shown.
    pub(crate) fn shown(&self, key: &str) -> bool {
        self.live.iter().any(|live| live.key == key && !live.hidden)
    }

    /// What the Bar shows, in the saved order; and when the next icon stops being recent.
    pub(crate) fn state(&self, saved: &Saved, now: Instant) -> (TrayState, Option<Instant>) {
        let mut next = None::<Instant>;
        let icons = saved
            .order
            .iter()
            .filter_map(|(key, rule)| {
                let live = self.live.iter().find(|live| &live.key == key && !live.hidden)?;
                let until = live.changed.map(|changed| changed + RECENT).filter(|&until| until > now);
                if let Some(until) = until {
                    next = Some(next.map_or(until, |next| next.min(until)));
                }
                Some(TrayIcon {
                    key: key.clone(),
                    icon: live.icon,
                    tip: live.tip.clone(),
                    app: live.app.clone(),
                    own_popup: tray::own_popup(live.version, live.show_tip),
                    rule: *rule,
                    recent: until.is_some(),
                })
            })
            .collect();
        (TrayState { icons, windows_tray: saved.windows_tray }, next)
    }
}

impl Drop for Icons {
    fn drop(&mut self) {
        for live in &self.live {
            if let Some(icon) = live.icon {
                icons::destroy(icon);
            }
        }
        for &(_, icon) in &self.retired {
            icons::destroy(icon);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mochi_core::events::TrayRule;

    fn resolve(owner: isize) -> Option<(String, String)> {
        (owner != 0).then(|| (format!(r"C:\Apps\App{owner}.exe"), format!("App {owner}")))
    }

    fn add(owner: isize, id: u32, tip: &str) -> IconMessage {
        let mut message = IconMessage::new(IconAction::Add, owner, id);
        message.callback = Some(0x8001);
        message.tip = Some(tip.into());
        message
    }

    fn keys(state: &TrayState) -> Vec<&str> {
        state.icons.iter().map(|icon| icon.key.as_str()).collect()
    }

    #[test]
    fn keys_use_the_guid_else_the_app_and_id() {
        assert_eq!(key(Some("{AB}"), Some(r"C:\X.exe"), 1), "{AB}");
        assert_eq!(
            key(None, Some(r"C:\Program Files\Discord\Discord.exe"), 3),
            r"c:\program files\discord\discord.exe|3"
        );
        assert_eq!(key(None, None, 3), "unknown|3");
    }

    #[test]
    fn follows_adds_changes_and_deletes_in_the_saved_order() {
        let mut saved = Saved::parse("always c:\\apps\\app2.exe|1\n");
        let mut icons = Icons::default();
        let now = Instant::now();
        assert_eq!(icons.receive(add(1, 1, "One"), &mut saved, now, &resolve), (true, true));
        assert_eq!(icons.receive(add(2, 1, "Two"), &mut saved, now, &resolve), (true, false), "already known");
        let (state, next) = icons.state(&saved, now);
        assert_eq!(keys(&state), [r"c:\apps\app2.exe|1", r"c:\apps\app1.exe|1"]);
        assert_eq!(state.icons[0].rule, TrayRule::Always);
        assert_eq!((state.icons[1].app.as_str(), state.icons[1].tip.as_str()), ("App 1", "One"));
        assert!(!state.icons[1].recent && next.is_none(), "a new icon is not a change");

        let mut tip = IconMessage::new(IconAction::Modify, 1, 1);
        tip.tip = Some("One, busy".into());
        let later = now + Duration::from_secs(1);
        assert_eq!(icons.receive(tip, &mut saved, later, &resolve), (true, false));
        let (state, next) = icons.state(&saved, later);
        assert!(state.icons[1].recent);
        assert_eq!(next, Some(later + RECENT));
        assert!(!icons.state(&saved, later + RECENT).0.icons[1].recent);
        icons.receive(add(2, 1, "Two again"), &mut saved, later, &resolve);
        assert!(!icons.state(&saved, later).0.icons[0].recent, "added again is not a change");

        assert_eq!(
            icons.receive(IconMessage::new(IconAction::Delete, 2, 1), &mut saved, later, &resolve),
            (true, false)
        );
        assert_eq!(keys(&icons.state(&saved, later).0), [r"c:\apps\app1.exe|1"]);
        assert_eq!(saved.order.len(), 2, "a gone icon keeps its place");
    }

    #[test]
    fn an_icon_first_met_in_a_change_gets_its_menu_message() {
        let mut saved = Saved::default();
        let mut icons = Icons::default();
        let now = Instant::now();
        for (id, show_tip) in [(1, true), (2, false)] {
            let mut change = add(1, id, "Network");
            change.action = IconAction::Modify;
            change.icon_source = Some(0);
            change.show_tip = show_tip;
            icons.receive(change, &mut saved, now, &resolve);
        }
        assert_eq!(icons.target(r"c:\apps\app1.exe|1").unwrap().0.version, 4);
        assert_eq!(icons.target(r"c:\apps\app1.exe|2").unwrap().0.version, 0);
        // Its app adds it again after the refused change.
        icons.receive(add(1, 2, "Network"), &mut saved, now, &resolve);
        let mut version = IconMessage::new(IconAction::SetVersion, 1, 2);
        version.version = Some(4);
        icons.receive(version, &mut saved, now, &resolve);
        assert_eq!(icons.target(r"c:\apps\app1.exe|2").unwrap().0.version, 4);
    }

    #[test]
    fn hidden_icons_are_not_shown() {
        let mut saved = Saved::default();
        let mut icons = Icons::default();
        let now = Instant::now();
        let mut hidden = add(1, 1, "Hidden");
        hidden.hidden = Some(true);
        assert_eq!(icons.receive(hidden, &mut saved, now, &resolve), (false, true));
        assert!(icons.state(&saved, now).0.icons.is_empty());
        let mut show = IconMessage::new(IconAction::Modify, 1, 1);
        show.hidden = Some(false);
        assert!(icons.receive(show, &mut saved, now, &resolve).0);
        assert_eq!(icons.state(&saved, now).0.icons.len(), 1);
    }

    #[test]
    fn guids_name_icons_and_versions_decide_pop_ups() {
        let mut saved = Saved::default();
        let mut icons = Icons::default();
        let now = Instant::now();
        let mut message = add(1, 1, "Guid");
        message.guid = Some("{AB}".into());
        icons.receive(message, &mut saved, now, &resolve);
        let mut version = IconMessage::new(IconAction::SetVersion, 1, 1);
        version.guid = Some("{AB}".into());
        version.version = Some(4);
        icons.receive(version, &mut saved, now, &resolve);
        assert_eq!(icons.target("{AB}"), Some((Callback { owner: 1, id: 1, message: 0x8001, version: 4 }, true)));
        // Unknown icons' changes without a picture are ignored; with one they add the icon.
        assert_eq!(
            icons.receive(IconMessage::new(IconAction::Modify, 5, 1), &mut saved, now, &resolve),
            (false, false)
        );
        assert!(icons.target(r"c:\apps\app5.exe|1").is_none());
    }

    #[test]
    fn copies_of_one_app_get_their_own_keys() {
        let mut saved = Saved::default();
        let mut icons = Icons::default();
        let now = Instant::now();
        let same = |_: isize| Some((r"C:\Apps\Same.exe".to_owned(), "Same".to_owned()));
        icons.receive(add(1, 1, "First"), &mut saved, now, &same);
        icons.receive(add(2, 1, "Second"), &mut saved, now, &same);
        assert_eq!(keys(&icons.state(&saved, now).0), [r"c:\apps\same.exe|1", r"c:\apps\same.exe|1|2"]);
        assert!(icons.clear(now));
        assert!(icons.state(&saved, now).0.icons.is_empty());
    }
}
