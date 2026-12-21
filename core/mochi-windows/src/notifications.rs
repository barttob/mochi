//! Windows' notifications, read through `UserNotificationListener` (needs package identity).

use std::sync::mpsc;
use std::time::Duration;

use mochi_core::events::PingsAccess;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus as Status,
};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationBinding, NotificationKinds, UserNotification};
use windows::Win32::UI::Shell::{
    QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
};

use crate::com::Com;

/// How long to wait for Windows to list the notifications; a stuck listener must not stall its thread for long.
const READ_TIMEOUT: Duration = Duration::from_secs(2);

/// Seconds from 1601-01-01 (where Windows counts from) to 1970-01-01.
const SECONDS_TO_1970: i64 = 11_644_473_600;

/// One toast in Windows' notification centre.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    /// Windows' id for it, unique among the current notifications.
    pub id: u32,
    /// The sending app's AppUserModelID; empty when Windows cannot say.
    pub app: String,
    /// The app's display name, or a readable name made from its AppUserModelID.
    pub app_name: String,
    /// The first text line.
    pub title: String,
    /// The other text lines, joined by line breaks.
    pub body: String,
    /// When it arrived, in seconds since 1970-01-01 UTC.
    pub created: i64,
}

/// Windows' notification listener for this user. Create and use it on one thread that runs a message loop: it
/// puts the thread in a single-threaded apartment, which `request_access` wants (Microsoft asks for a UI thread).
pub struct Listener {
    listener: UserNotificationListener,
    /// The `NotificationChanged` handler's token while one is registered.
    watch: Option<i64>,
    // Dropped last, after the listener and its handler.
    _com: Com,
}

impl Listener {
    /// Fails when Windows has no listener for this process, as without package identity.
    pub fn new() -> crate::Result<Self> {
        let com = Com::init_single_threaded();
        Ok(Self { listener: UserNotificationListener::Current()?, watch: None, _com: com })
    }

    /// Whether this app may read notifications; None while the user has not been asked.
    pub fn access(&self) -> Option<PingsAccess> {
        match self.listener.GetAccessStatus() {
            Ok(Status::Allowed) => Some(PingsAccess::Allowed),
            Ok(Status::Denied) => Some(PingsAccess::Denied),
            Ok(_) => None,
            Err(_) => Some(PingsAccess::Unavailable),
        }
    }

    /// Asks Windows for access without waiting; `answered` runs later on a Windows thread-pool thread and must not
    /// block. An answer that is still undecided counts as `Denied`. False when the request could not be made.
    pub fn request_access(&self, answered: impl FnOnce(PingsAccess) + Send + 'static) -> bool {
        let Ok(request) = self.listener.RequestAccessAsync() else { return false };
        request
            .when(move |status| {
                answered(match status {
                    Ok(Status::Allowed) => PingsAccess::Allowed,
                    Ok(_) => PingsAccess::Denied,
                    Err(_) => PingsAccess::Unavailable,
                })
            })
            .is_ok()
    }

    /// The toasts in the notification centre, in Windows' order. Waits at most `READ_TIMEOUT`.
    pub fn toasts(&self) -> crate::Result<Vec<Toast>> {
        let request = self.listener.GetNotificationsAsync(NotificationKinds::Toast)?;
        // The list itself cannot cross threads; the handler only says the request finished.
        let (tx, rx) = mpsc::channel();
        request.when(move |result| {
            let _ = tx.send(result.err());
        })?;
        match rx.recv_timeout(READ_TIMEOUT) {
            Ok(None) => {}
            Ok(Some(error)) => return Err(error),
            Err(_) => {
                let _ = request.Cancel();
                return Err(windows::Win32::Foundation::ERROR_TIMEOUT.into());
            }
        }
        // A notification that vanished while being read is skipped.
        Ok(request.GetResults()?.into_iter().filter_map(|notification| toast(&notification).ok()).collect())
    }

    /// Removes one notification from the notification centre.
    pub fn remove(&self, id: u32) -> crate::Result<()> {
        self.listener.RemoveNotification(id)
    }

    /// Removes every notification from the notification centre.
    pub fn clear(&self) -> crate::Result<()> {
        self.listener.ClearNotifications()
    }

    /// Calls `on_change` (on a Windows thread-pool thread; it must not block) whenever a notification arrives or
    /// goes. Returns whether Windows took the handler: for some desktop apps it fails with "Element not found",
    /// and the caller must then read the list now and then instead.
    pub fn watch(&mut self, on_change: impl Fn() + Send + Sync + 'static) -> bool {
        if self.watch.is_some() {
            return true;
        }
        let handler = TypedEventHandler::new(move |_, _| {
            on_change();
            Ok(())
        });
        self.watch = self.listener.NotificationChanged(&handler).ok();
        self.watch.is_some()
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        if let Some(token) = self.watch.take() {
            let _ = self.listener.RemoveNotificationChanged(token);
        }
    }
}

/// Whether a fullscreen app, a game or a presentation is in front, so a new notification should not pop up.
pub fn busy() -> bool {
    // SAFETY: no arguments; the result comes back by value.
    let state = unsafe { SHQueryUserNotificationState() };
    matches!(state, Ok(QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE))
}

/// Whether a game or other program runs fullscreen with Direct3D's exclusive mode in front.
pub fn exclusive_fullscreen() -> bool {
    // SAFETY: no arguments; the result comes back by value.
    let state = unsafe { SHQueryUserNotificationState() };
    matches!(state, Ok(QUNS_RUNNING_D3D_FULL_SCREEN))
}

fn toast(notification: &UserNotification) -> crate::Result<Toast> {
    let id = notification.Id()?;
    let created = notification.CreationTime().map_or(0, |t| t.UniversalTime.div_euclid(10_000_000) - SECONDS_TO_1970);
    let info = notification.AppInfo().ok();
    let app = info.as_ref().and_then(|info| info.AppUserModelId().ok()).map(|id| id.to_string_lossy());
    let app = app.unwrap_or_default();
    // Unpackaged apps often have no display information; their AppUserModelID still names them.
    let app_name = info
        .and_then(|info| info.DisplayInfo().ok())
        .and_then(|display| display.DisplayName().ok())
        .map(|name| name.to_string_lossy())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| crate::media::app_name(&app));
    let visual = notification.Notification()?.Visual()?;
    // Windows gives every toast a ToastGeneric binding; the first binding stands in for one that has none.
    let binding = KnownNotificationBindings::ToastGeneric()
        .and_then(|name| visual.GetBinding(&name))
        .or_else(|_| visual.Bindings()?.GetAt(0));
    let lines = binding.map(|binding| lines(&binding)).unwrap_or_default();
    let mut lines = lines.into_iter();
    let title = lines.next().unwrap_or_default();
    let body = lines.collect::<Vec<_>>().join("\n");
    Ok(Toast { id, app, app_name, title, body, created })
}

/// A binding's text elements, blank ones left out.
fn lines(binding: &NotificationBinding) -> Vec<String> {
    let Ok(elements) = binding.GetTextElements() else { return Vec::new() };
    elements
        .into_iter()
        .filter_map(|element| element.Text().ok())
        .map(|text| text.to_string_lossy())
        .filter(|text| !text.trim().is_empty())
        .collect()
}
