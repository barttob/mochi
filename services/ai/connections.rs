//! Per-provider sign-in state and opt-in polling while the AI Bit has a visible host.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use mochi_core::events::{AiConnection, ServiceCommand, Subscription};

use super::provider::{Check, Login};
use crate::store;

const INTERVAL: Duration = Duration::from_secs(300);
const MARKER: &str = "codex-connected.txt";

#[derive(Default)]
pub(super) struct Connections {
    pub codex: AiConnection,
    pub claude: AiConnection,
    codex_login: Option<Login>,
    claude_login: Option<Login>,
    check: Option<Check>,
    next: Option<Instant>,
    snapshot: Option<Subscription>,
    marker: Option<PathBuf>,
}

impl Connections {
    pub fn new(dir: Option<&Path>) -> Self {
        let marker = dir.map(|dir| dir.join(MARKER));
        let enabled = marker.as_ref().is_some_and(|path| fs::read(path).is_ok_and(|bytes| bytes == b"on"));
        Self { marker, next: enabled.then(Instant::now), ..Self::default() }
    }

    pub fn online(&self) -> bool {
        self.next.is_some()
    }

    pub fn usage(&self) -> Option<Subscription> {
        self.snapshot
    }

    pub fn wake_at(&self, scan: Instant) -> Instant {
        if self.check.is_some() || self.codex_login.is_some() || self.claude_login.is_some() {
            scan.min(Instant::now() + Duration::from_millis(500))
        } else {
            self.next.map_or(scan, |next| next.min(scan))
        }
    }

    pub fn command(&mut self, command: ServiceCommand) {
        match command {
            ServiceCommand::ClaudeLogin if self.claude_login.is_none() => {
                self.claude = begin(Login::claude(), &mut self.claude_login);
            }
            ServiceCommand::CodexDisconnect => {
                self.check = None;
                self.codex_login = None;
                self.snapshot = None;
                self.codex =
                    if self.online() && !self.save(false) { AiConnection::StorageFailed } else { AiConnection::Local };
                self.next = None;
            }
            ServiceCommand::CodexLogin if self.codex_login.is_none() && !self.online() && self.check.is_none() => {
                self.codex = begin(Login::codex(), &mut self.codex_login);
            }
            ServiceCommand::CodexConnect if self.codex_login.is_none() && self.check.is_none() => self.refresh(),
            _ => {}
        }
    }

    fn save(&self, enabled: bool) -> bool {
        self.marker
            .as_ref()
            .is_some_and(|path| store::write_atomically(path, if enabled { b"on" } else { b"off" }).is_ok())
    }

    fn refresh(&mut self) {
        if self.online() {
            self.next = Some(Instant::now() + INTERVAL);
        }
        match Check::start() {
            Ok(check) => {
                self.check = Some(check);
                self.codex = AiConnection::Refreshing;
            }
            Err(problem) => self.codex = problem,
        }
    }

    fn finish(&mut self, result: Option<Subscription>) {
        self.codex = match result {
            None => AiConnection::RefreshFailed,
            Some(usage) => {
                self.snapshot = Some(usage);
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
        let mut changed = false;
        if let Some(result) = self.claude_login.as_mut().and_then(Login::poll) {
            self.claude_login = None;
            self.claude = result;
            changed = true;
        }
        if let Some(result) = self.codex_login.as_mut().and_then(Login::poll) {
            self.codex_login = None;
            self.codex = result;
            if result == AiConnection::SignedIn {
                // A previous account's rollout must not be shown for the new sign-in.
                self.snapshot = Some(Subscription::default());
                self.refresh();
            }
            changed = true;
        }
        if self.check.as_ref().is_some_and(Check::finished) {
            let result = self.check.take().unwrap().result();
            self.finish(result);
            changed = true;
        }
        if self.check.is_none() && self.next.is_some_and(|next| Instant::now() >= next) {
            self.refresh();
            changed = true;
        }
        changed
    }
}

fn begin(result: Result<Login, AiConnection>, slot: &mut Option<Login>) -> AiConnection {
    match result {
        Ok(login) => {
            *slot = Some(login);
            AiConnection::SigningIn
        }
        Err(problem) => problem,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mochi_core::events::UsageWindow;

    #[test]
    fn only_a_successful_connection_enables_future_checks_until_disconnected() {
        let dir = std::env::temp_dir().join(format!("mochi-connect-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let load = || Connections::new(Some(&dir));
        let mut state = load();
        assert!(!state.online());
        state.finish(None);
        assert!(!load().online());
        let usage = Subscription { five_hour: Some(UsageWindow { percent: 40, resets_at: 2000000000 }), weekly: None };
        state.finish(Some(usage));
        assert!(load().online());
        state.finish(None);
        assert_eq!(state.usage(), Some(usage));
        assert_eq!(state.codex, AiConnection::RefreshFailed);
        state.command(ServiceCommand::CodexDisconnect);
        assert_eq!(state.usage(), None);
        assert!(!load().online());
        fs::remove_dir_all(dir).unwrap();
    }
}
