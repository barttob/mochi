//! Start's apps, read once and kept up to date for every service that needs them (Pop and Box).
//!
//! The list is read on short-lived threads: when the first service asks, and after the Start menu or the user's
//! packages change. It goes, with its watch, when the last service does.

use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use mochi_windows::apps::{self, AppsWatch, StartApp};

use crate::worker::{Wake, Worker};

/// After the Start menu or packages change, waits before each look at Start's apps: Start lists a new or removed
/// shortcut some seconds after the file changes.
const CATCH_UP: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(6)];

pub(crate) type AppList = Arc<[StartApp]>;

type Listener = Box<dyn Fn(AppList) + Send>;

/// A service's place on the list's round. Dropping it ends it.
pub(crate) struct Apps {
    feed: Arc<Feed>,
    id: u64,
}

struct Feed {
    state: Mutex<State>,
    /// The thread the watch lives on: its COM objects must not move to another.
    _watch: Worker<()>,
}

#[derive(Default)]
struct State {
    /// None until read for the first time.
    apps: Option<AppList>,
    listeners: Vec<(u64, Listener)>,
    next_id: u64,
}

static FEED: Mutex<Weak<Feed>> = Mutex::new(Weak::new());

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Apps {
    /// Calls `listener` with the apps now, if they have been read, and again each time they are. It may be called
    /// on any thread and must return at once.
    pub(crate) fn follow(listener: impl Fn(AppList) + Send + 'static) -> Self {
        let mut current = lock(&FEED);
        let feed = current.upgrade().unwrap_or_else(|| {
            // The watch must not keep the feed: its last owner drops it, and joins its thread.
            let feed =
                Arc::new_cyclic(|feed: &Weak<Feed>| Feed { state: Mutex::default(), _watch: watch(feed.clone()) });
            *current = Arc::downgrade(&feed);
            read(current.clone(), &[Duration::ZERO]);
            feed
        });
        drop(current);
        let mut state = lock(&feed.state);
        if let Some(apps) = &state.apps {
            listener(apps.clone());
        }
        let id = state.next_id;
        state.next_id += 1;
        state.listeners.push((id, Box::new(listener)));
        drop(state);
        Self { feed, id }
    }

    /// Reads the apps again now.
    pub(crate) fn read_again(&self) {
        read(Arc::downgrade(&self.feed), &[Duration::ZERO]);
    }
}

impl Drop for Apps {
    fn drop(&mut self) {
        lock(&self.feed.state).listeners.retain(|(id, _)| *id != self.id);
    }
}

/// Reads the apps again whenever the Start menu or the packages change, until dropped.
fn watch(feed: Weak<Feed>) -> Worker<()> {
    Worker::spawn("mochi-apps-feed", move |inbox| {
        let _watch = AppsWatch::start(move || read(feed.clone(), &CATCH_UP))
            .map_err(|error| eprintln!("mochi: cannot watch the Start menu: {error}"));
        while !matches!(inbox.wait(None), Wake::Stop) {}
    })
}

/// Reads the apps after each of `waits`, on a short-lived thread, and tells the listeners.
fn read(feed: Weak<Feed>, waits: &'static [Duration]) {
    let _ = std::thread::Builder::new().name("mochi-apps".into()).spawn(move || {
        for wait in waits {
            std::thread::sleep(*wait);
            if feed.strong_count() == 0 {
                return;
            }
            let apps: AppList = apps::start_apps().into();
            let Some(feed) = feed.upgrade() else { return };
            let mut state = lock(&feed.state);
            for (_, listener) in &state.listeners {
                listener(apps.clone());
            }
            state.apps = Some(apps);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn services_share_one_list() {
        let wait = Duration::from_secs(20);
        let (tx, rx) = mpsc::channel();
        let first = Apps::follow(move |apps| drop(tx.send(apps)));
        let apps = rx.recv_timeout(wait).expect("the apps");
        assert!(!apps.is_empty());
        let (tx, rx) = mpsc::channel();
        let second = Apps::follow(move |apps| drop(tx.send(apps)));
        assert!(Arc::ptr_eq(&apps, &rx.recv_timeout(wait).unwrap()), "read once, given to both");
        drop(first);
        second.read_again();
        assert_eq!(rx.recv_timeout(wait).unwrap().len(), apps.len());
    }
}
