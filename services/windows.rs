//! What Flip and Spread know about open windows: each window's app name and icon, looked up once and kept.

use std::collections::HashMap;

use mochi_core::events::{FlipWindow, IconRef};
use mochi_windows::icons;
use mochi_windows::tasks::{self, SwitchCandidate};
use mochi_windows::toplevel::WindowId;

/// A window's app, looked up once.
struct Dressed {
    app: String,
    icon: Option<IconRef>,
    /// False for a Store app's frame that does not hold its app yet: looked up again next time.
    settled: bool,
}

/// An app's name, and the icon Mochi made for it once one of its windows had none (None until then).
struct App {
    name: String,
    icon: Option<Option<IconRef>>,
}

/// Names and icons of windows. The icons it made are destroyed with it.
#[derive(Default)]
pub(crate) struct Wardrobe {
    /// By window handle; None for the shell's own windows (Start, Search), which are never shown.
    dressed: HashMap<isize, Option<Dressed>>,
    /// By app key.
    apps: HashMap<String, App>,
}

impl Wardrobe {
    /// Forgets windows that are not among `candidates` any more.
    pub(crate) fn keep(&mut self, candidates: &[SwitchCandidate]) {
        self.dressed.retain(|id, _| candidates.iter().any(|candidate| candidate.id.raw() == *id));
    }

    /// The window as Flip and Spread show it; None for the shell's own.
    pub(crate) fn describe(&mut self, candidate: SwitchCandidate) -> Option<FlipWindow> {
        let dressed = self.dress(candidate.id)?;
        Some(FlipWindow {
            id: candidate.id.raw(),
            title: candidate.title,
            app: dressed.app.clone(),
            icon: dressed.icon,
            minimised: candidate.minimised,
            topmost: candidate.topmost,
            elsewhere: candidate.elsewhere,
            workspace: candidate.workspace,
        })
    }

    /// Forgets windows that are not among `ids` any more.
    pub(crate) fn keep_only(&mut self, ids: &[isize]) {
        self.dressed.retain(|id, _| ids.contains(id));
    }

    pub(crate) fn icon(&mut self, id: WindowId) -> Option<IconRef> {
        self.dress(id)?.icon
    }

    /// Looks a window's app name and icon up now, so that `describe` is quick later.
    pub(crate) fn prepare(&mut self, id: WindowId) {
        self.dress(id);
    }

    fn dress(&mut self, id: WindowId) -> Option<&Dressed> {
        let raw = id.raw();
        let look = match self.dressed.get(&raw) {
            Some(Some(known)) => !known.settled,
            Some(None) => false,
            None => true,
        };
        if look {
            let dressed = tasks::identity(id).map(|identity| {
                let app = self
                    .apps
                    .entry(identity.key.clone())
                    .or_insert_with(|| App { name: tasks::app_name(&identity), icon: None });
                let icon = match tasks::window_icon(id) {
                    Some(icon) => Some(icon),
                    None if identity.settled => {
                        *app.icon.get_or_insert_with(|| tasks::app_icon(&tasks::launch_target(&identity)))
                    }
                    None => None,
                };
                Dressed { app: app.name.clone(), icon, settled: identity.settled }
            });
            self.dressed.insert(raw, dressed);
        }
        self.dressed.get(&raw).and_then(Option::as_ref)
    }
}

impl Drop for Wardrobe {
    fn drop(&mut self) {
        for icon in self.apps.values().filter_map(|app| app.icon.flatten()) {
            icons::destroy(icon);
        }
    }
}
