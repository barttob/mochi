//! Independent sign-in, opt-in and polling lifetimes for each subscription while the AI Bit is active.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use mochi_core::events::{AiConnection, Subscription};

use super::provider::{Check, Login};
use crate::store;

const INTERVAL: Duration = Duration::from_secs(300);

pub(super) struct Connection {
    pub state: AiConnection,
    login: Option<Login>,
    start_check: fn() -> Result<Check, AiConnection>,
    check: Option<Check>,
    next: Option<Instant>,
    snapshot: Option<(SystemTime, Subscription)>,
    marker: Option<PathBuf>,
}

impl Connection {
    pub fn codex(dir: Option<&Path>) -> Self {
        Self::new(dir, "codex-connected.txt", Check::codex)
    }

    pub fn claude(dir: Option<&Path>) -> Self {
        Self::new(dir, "claude-connected.txt", Check::claude)
    }

    fn new(dir: Option<&Path>, file: &str, start_check: fn() -> Result<Check, AiConnection>) -> Self {
        let marker = dir.map(|dir| dir.join(file));
        let enabled = marker.as_ref().is_some_and(|path| fs::read(path).is_ok_and(|bytes| bytes == b"on"));
        Self {
            state: AiConnection::Local,
            marker,
            next: enabled.then(Instant::now),
            start_check,
            login: None,
            check: None,
            snapshot: None,
        }
    }

    pub fn online(&self) -> bool {
        self.next.is_some()
    }

    pub fn usage(&self) -> Option<Subscription> {
        self.snapshot.map(|(_, usage)| usage)
    }

    pub fn newer_local(&self, modified: SystemTime) -> bool {
        self.snapshot.is_none_or(|(checked, _)| modified > checked)
    }

    pub fn wake_at(&self, scan: Instant) -> Instant {
        if self.check.is_some() || self.login.is_some() {
            scan.min(Instant::now() + Duration::from_millis(500))
        } else {
            self.next.map_or(scan, |next| next.min(scan))
        }
    }

    pub fn sign_in(&mut self, start: fn() -> Result<Login, AiConnection>) {
        if self.login.is_some() || self.online() || self.check.is_some() {
            return;
        }
        self.state = match start() {
            Ok(login) => {
                self.login = Some(login);
                AiConnection::SigningIn
            }
            Err(problem) => problem,
        };
    }

    pub fn disconnect(&mut self) {
        self.check = None;
        self.login = None;
        self.snapshot = None;
        self.state = if self.online() && !self.save(false) { AiConnection::StorageFailed } else { AiConnection::Local };
        self.next = None;
    }

    fn save(&self, enabled: bool) -> bool {
        self.marker
            .as_ref()
            .is_some_and(|path| store::write_atomically(path, if enabled { b"on" } else { b"off" }).is_ok())
    }

    pub fn refresh(&mut self) {
        if self.login.is_some() || self.check.is_some() {
            return;
        }
        if self.online() {
            self.next = Some(Instant::now() + INTERVAL);
        }
        match (self.start_check)() {
            Ok(check) => {
                self.check = Some(check);
                self.state = AiConnection::Refreshing;
            }
            Err(problem) => self.state = problem,
        }
    }

    fn finish(&mut self, result: Option<Subscription>) {
        self.state = match result {
            None => AiConnection::RefreshFailed,
            Some(usage) => {
                self.snapshot = Some((SystemTime::now(), usage));
                if self.online() || self.save(true) {
                    self.next = Some(Instant::now() + INTERVAL);
                    AiConnection::SignedIn
                } else {
                    AiConnection::StorageFailed
                }
            }
        };
    }

    pub fn poll(&mut self) -> bool {
        if let Some(result) = self.login.as_mut().and_then(Login::poll) {
            self.login = None;
            self.state = result;
            if result == AiConnection::SignedIn {
                // A previous account's local reading must not be shown for the new sign-in.
                self.snapshot = Some((SystemTime::now(), Subscription::default()));
                self.refresh();
            }
            return true;
        }
        if self.check.as_ref().is_some_and(Check::finished) {
            let result = self.check.take().unwrap().result();
            self.finish(result);
            return true;
        }
        if self.check.is_none() && self.next.is_some_and(|next| Instant::now() >= next) {
            self.refresh();
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mochi_core::events::UsageWindow;

    #[test]
    fn each_provider_remembers_only_its_own_successful_checks_until_paused() {
        let dir = std::env::temp_dir().join(format!("mochi-connect-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let load = || Connection::claude(Some(&dir));
        let mut state = load();
        assert!(!state.online());
        state.finish(None);
        assert!(!load().online());
        let usage = Subscription { five_hour: Some(UsageWindow { percent: 40, resets_at: 2000000000 }), weekly: None };
        let before = Instant::now();
        state.finish(Some(usage));
        assert!(state.wake_at(before + INTERVAL * 2) >= before + INTERVAL);
        assert!(load().online());
        assert!(!Connection::codex(Some(&dir)).online());
        assert!(!state.newer_local(SystemTime::UNIX_EPOCH));
        assert!(state.newer_local(SystemTime::now() + INTERVAL));
        state.finish(None);
        assert_eq!(state.usage(), Some(usage));
        assert_eq!(state.state, AiConnection::RefreshFailed);
        let mut codex = Connection::codex(Some(&dir));
        codex.finish(Some(usage));
        state.disconnect();
        assert_eq!(state.usage(), None);
        assert!(!load().online());
        assert!(Connection::codex(Some(&dir)).online());
        fs::remove_dir_all(dir).unwrap();
    }
}
