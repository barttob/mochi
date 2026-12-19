//! The system media session: what is playing, and play, pause, next, previous and seek.

use std::sync::{Arc, mpsc};
use std::time::Duration;

use mochi_core::events::MediaState;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;

/// How long to wait for an app to describe what it plays; a hung app must not stall the media service.
const PROPERTIES_TIMEOUT: Duration = Duration::from_secs(2);

type Signal = Arc<dyn Fn() + Send + Sync>;

/// Follows the current media session. Create and use it on one thread; `on_change` runs on Windows thread-pool
/// threads whenever the session, its track, its playback state or its timeline changes, and must not block.
pub struct MediaWatcher {
    manager: Manager,
    manager_token: i64,
    watched: Option<Watched>,
    on_change: Signal,
}

/// The session whose changes are being followed, with its handler tokens.
struct Watched {
    session: Session,
    tokens: [i64; 3],
}

impl MediaWatcher {
    pub fn start(on_change: impl Fn() + Send + Sync + 'static) -> crate::Result<Self> {
        let manager = Manager::RequestAsync()?.join()?;
        let on_change: Signal = Arc::new(on_change);
        let signal = on_change.clone();
        let manager_token = manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
            signal();
            Ok(())
        }))?;
        Ok(Self { manager, manager_token, watched: None, on_change })
    }

    /// What the current session plays, or None when nothing has a session.
    pub fn current(&mut self) -> Option<MediaState> {
        let session = self.session()?;
        read(&session).ok()
    }

    pub fn play_pause(&mut self) -> crate::Result<()> {
        if let Some(session) = self.session() {
            session.TryTogglePlayPauseAsync()?;
        }
        Ok(())
    }

    pub fn skip_next(&mut self) -> crate::Result<()> {
        if let Some(session) = self.session() {
            session.TrySkipNextAsync()?;
        }
        Ok(())
    }

    pub fn skip_previous(&mut self) -> crate::Result<()> {
        if let Some(session) = self.session() {
            session.TrySkipPreviousAsync()?;
        }
        Ok(())
    }

    /// Jumps to `fraction` (0 to 1) of the track, when the app allows seeking.
    pub fn seek(&mut self, fraction: f32) -> crate::Result<()> {
        if let Some(session) = self.session() {
            let timeline = session.GetTimelineProperties()?;
            let (start, end) = (timeline.StartTime()?.Duration, timeline.EndTime()?.Duration);
            if end > start {
                let target = start + ((end - start) as f64 * f64::from(fraction.clamp(0.0, 1.0))) as i64;
                session.TryChangePlaybackPositionAsync(target)?;
            }
        }
        Ok(())
    }

    /// The current session, following its changes; stops following a session that is no longer current.
    fn session(&mut self) -> Option<Session> {
        let current = self.manager.GetCurrentSession().ok();
        if self.watched.as_ref().map(|w| &w.session) != current.as_ref() {
            self.unwatch();
            self.watched = current.as_ref().and_then(|session| watch(session, &self.on_change).ok());
        }
        current
    }

    fn unwatch(&mut self) {
        if let Some(Watched { session, tokens: [timeline, playback, properties] }) = self.watched.take() {
            // Fails only when the session has already closed, taking its handlers with it.
            let _ = session.RemoveTimelinePropertiesChanged(timeline);
            let _ = session.RemovePlaybackInfoChanged(playback);
            let _ = session.RemoveMediaPropertiesChanged(properties);
        }
    }
}

impl Drop for MediaWatcher {
    fn drop(&mut self) {
        self.unwatch();
        let _ = self.manager.RemoveCurrentSessionChanged(self.manager_token);
    }
}

fn watch(session: &Session, on_change: &Signal) -> crate::Result<Watched> {
    let a = on_change.clone();
    let timeline = session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
        a();
        Ok(())
    }))?;
    let b = on_change.clone();
    let playback = session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
        b();
        Ok(())
    }))?;
    let c = on_change.clone();
    let properties = session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
        c();
        Ok(())
    }))?;
    Ok(Watched { session: session.clone(), tokens: [timeline, playback, properties] })
}

fn read(session: &Session) -> crate::Result<MediaState> {
    let mut state =
        MediaState { app: app_name(&session.SourceAppUserModelId()?.to_string_lossy()), ..Default::default() };
    let (tx, rx) = mpsc::channel();
    let request = session.TryGetMediaPropertiesAsync()?;
    request.when(move |result| {
        let _ = tx.send(result);
    })?;
    match rx.recv_timeout(PROPERTIES_TIMEOUT) {
        Ok(Ok(properties)) => {
            state.title = properties.Title()?.to_string_lossy();
            state.artist = properties.Artist()?.to_string_lossy();
            state.album = properties.AlbumTitle()?.to_string_lossy();
        }
        Ok(Err(_)) => {}
        Err(_) => {
            let _ = request.Cancel();
        }
    }
    let info = session.GetPlaybackInfo()?;
    let controls = info.Controls()?;
    state.playing = info.PlaybackStatus()? == PlaybackStatus::Playing;
    state.can_previous = controls.IsPreviousEnabled()?;
    state.can_next = controls.IsNextEnabled()?;
    state.can_play_pause =
        controls.IsPlayPauseToggleEnabled()? || controls.IsPlayEnabled()? || controls.IsPauseEnabled()?;
    state.can_seek = controls.IsPlaybackPositionEnabled()?;
    let timeline = session.GetTimelineProperties()?;
    let (start, end) = (timeline.StartTime()?.Duration, timeline.EndTime()?.Duration);
    if end > start {
        let mut position = timeline.Position()?.Duration;
        let updated = timeline.LastUpdatedTime()?.UniversalTime;
        if state.playing && updated > 0 {
            // Apps report the position as of their last update; playback has moved on since.
            let now = unsafe { GetSystemTimePreciseAsFileTime() };
            let now = ((i64::from(now.dwHighDateTime)) << 32) | i64::from(now.dwLowDateTime);
            position += (now - updated).max(0);
        }
        let position = position.clamp(start, end) - start;
        state.position_ms = Some(position as u64 / 10_000);
        state.duration_ms = Some((end - start) as u64 / 10_000);
    }
    Ok(state)
}

/// A readable app name from an app id: `Spotify.exe` is `Spotify`, `SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify`
/// is `Spotify`, `Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic` is `ZuneMusic`.
pub(crate) fn app_name(id: &str) -> String {
    let (family, app) = match id.split_once('!') {
        Some((family, app)) => (Some(family), app),
        None => (None, id),
    };
    // Packaged apps often call their entry point just `App`; their package name says more.
    let name = match family {
        Some(family) if app.eq_ignore_ascii_case("app") => family.split('_').next().unwrap_or(family),
        _ => app,
    };
    let file = name.rsplit(['\\', '/']).next().unwrap_or(name);
    let stem = match file.len().checked_sub(4) {
        Some(cut) if file.is_char_boundary(cut) && file[cut..].eq_ignore_ascii_case(".exe") => &file[..cut],
        _ => file,
    };
    let name = stem.rsplit('.').find(|part| !part.is_empty()).unwrap_or(stem);
    // Firefox-family browsers register a hash of their install folder; that names nothing a person would know.
    if name.len() >= 12 && name.chars().all(|c| c.is_ascii_hexdigit()) {
        return String::new();
    }
    name.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_apps_readably() {
        assert_eq!(app_name("Spotify.exe"), "Spotify");
        assert_eq!(app_name("C:\\Program Files\\VideoLAN\\VLC\\vlc.EXE"), "vlc");
        assert_eq!(app_name("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), "Spotify");
        assert_eq!(app_name("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"), "ZuneMusic");
        assert_eq!(app_name("Contoso.Player_abc123!App"), "Player");
        assert_eq!(app_name("MSEdge"), "MSEdge");
        assert_eq!(app_name("308046B0AF4A39CB"), "");
        assert_eq!(app_name("Deadbeef"), "Deadbeef");
        assert_eq!(app_name(""), "");
    }
}
