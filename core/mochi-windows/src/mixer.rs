//! Per-app volume: the audio sessions on the default output, grouped by process, with names, levels and changes.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Arc;

use mochi_core::events::{AppVolume, VolumeLevel};
use windows::Win32::Foundation::{E_INVALIDARG, HANDLE, INVALID_HANDLE_VALUE, S_OK, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AudioSessionDisconnectReason, AudioSessionState, AudioSessionStateExpired, IAudioSessionControl,
    IAudioSessionControl2, IAudioSessionEvents, IAudioSessionEvents_Impl, IAudioSessionManager2,
    IAudioSessionNotification, IAudioSessionNotification_Impl, IMMDeviceEnumerator, ISimpleAudioVolume,
    MMDeviceEnumerator,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::Threading::{
    INFINITE, RegisterWaitForSingleObject, UnregisterWaitEx, WT_EXECUTEONLYONCE, WaitForSingleObject,
};
use windows::Win32::UI::Shell::SHLoadIndirectString;
use windows::core::{BOOL, GUID, HSTRING, Interface, PCWSTR, PWSTR};
use windows_core::implement;

use crate::com::Com;
use crate::process::Process;
use crate::tasks::{AppIdentity, app_name};
use crate::toplevel::exe_path;

type Notify = Arc<dyn Fn() + Send + Sync>;

/// `AppVolume::id` of the system sounds session, which belongs to no app.
const SYSTEM_ID: &str = "system";
/// What Windows' volume mixer calls the system sounds session when its own name cannot be read.
const SYSTEM_NAME: &str = "System sounds";

/// Follows the apps playing on one output device. Create and use it on one thread. `on_change` runs on Windows'
/// audio threads (or a thread-pool thread when an app ends) whenever a session starts, ends, is renamed or changes
/// volume, and must not block or call back in here: post a note to the owning thread, which then calls `apps`.
pub struct Mixer {
    enumerator: IMMDeviceEnumerator,
    on_change: Notify,
    created: IAudioSessionNotification,
    /// Registered on every tracked session.
    events: IAudioSessionEvents,
    bound: Option<Bound>,
    /// Last, so COM ends only after the objects above are released.
    _com: Com,
}

/// The sessions of one device, with `Mixer::created` registered on its manager.
struct Bound {
    device: String,
    manager: IAudioSessionManager2,
    /// In the session enumerator's order.
    sessions: Vec<Tracked>,
    /// The processes the sessions belong to, by id.
    processes: HashMap<u32, Known>,
}

/// A session with `Mixer::events` registered on it.
struct Tracked {
    /// The session instance identifier, unique per session.
    instance: String,
    control: IAudioSessionControl2,
    volume: ISimpleAudioVolume,
    pid: u32,
    system: bool,
    /// The session identifier, which names the executable.
    identifier: String,
}

/// A process with sessions: its name, and a wait that reports its end (a session outlives its app while anyone,
/// such as this mixer, holds it). Holding the process also keeps its id from being reused.
struct Known {
    name: Option<String>,
    exit: Option<ExitWatch>,
}

impl Mixer {
    pub fn start(on_change: impl Fn() + Send + Sync + 'static) -> crate::Result<Self> {
        let com = Com::init();
        let enumerator: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
        let on_change: Notify = Arc::new(on_change);
        let created: IAudioSessionNotification = Created(on_change.clone()).into();
        let events: IAudioSessionEvents = SessionNotifier(on_change.clone()).into();
        Ok(Self { enumerator, on_change, created, events, bound: None, _com: com })
    }

    /// The apps with a session on the output device `device` (the default one; None for none), grouped by process,
    /// with the system sounds first and the rest in Windows' order. Moves to `device` when it differs from the last
    /// call's.
    pub fn apps(&mut self, device: Option<&str>) -> crate::Result<Vec<AppVolume>> {
        if self.bound.as_ref().map(|bound| bound.device.as_str()) != device {
            if let Some(old) = self.bound.take() {
                old.unbind(&self.created, &self.events);
            }
            let Some(device) = device else { return Ok(Vec::new()) };
            self.bound = Some(self.bind(device)?);
        }
        let Some(bound) = self.bound.as_mut() else { return Ok(Vec::new()) };
        bound.refresh(&self.events, &self.on_change)?;
        let seen: Vec<Seen> = bound
            .sessions
            .iter()
            .filter_map(|session| {
                let level = unsafe { session.volume.GetMasterVolume() }.ok()?;
                let muted = unsafe { session.volume.GetMute() }.ok()?.as_bool();
                let display = unsafe { session.control.GetDisplayName() }.ok().and_then(take).and_then(resolve);
                Some(Seen {
                    pid: session.pid,
                    system: session.system,
                    display,
                    exe: executable(&session.identifier).map(str::to_string),
                    volume: VolumeLevel { level: level.clamp(0.0, 1.0), muted },
                })
            })
            .collect();
        Ok(group(&seen)
            .into_iter()
            .map(|app| {
                let process = (!app.system).then(|| bound.process_name(app.pid)).flatten();
                AppVolume { name: name(&app, process), id: app.id, volume: app.volume }
            })
            .collect())
    }

    /// Sets the level (0 to 1) of every session of the app `id`. False when no such app plays.
    pub fn set_volume(&self, id: &str, level: f32) -> crate::Result<bool> {
        let sessions = self.sessions_of(id);
        for session in &sessions {
            unsafe { session.volume.SetMasterVolume(level.clamp(0.0, 1.0), std::ptr::null())? };
        }
        Ok(!sessions.is_empty())
    }

    /// Mutes or unmutes every session of the app `id`; None toggles what `AppVolume::volume` shows (muted only when
    /// every session is). False when no such app plays.
    pub fn set_mute(&self, id: &str, muted: Option<bool>) -> crate::Result<bool> {
        let sessions = self.sessions_of(id);
        let muted = match muted {
            Some(muted) => muted,
            None => {
                let mut all = true;
                for session in &sessions {
                    all &= unsafe { session.volume.GetMute()? }.as_bool();
                }
                !all
            }
        };
        for session in &sessions {
            unsafe { session.volume.SetMute(muted, std::ptr::null())? };
        }
        Ok(!sessions.is_empty())
    }

    fn sessions_of(&self, id: &str) -> Vec<&Tracked> {
        let Some(bound) = &self.bound else { return Vec::new() };
        bound.sessions.iter().filter(|session| app_id(session.pid, session.system) == id).collect()
    }

    fn bind(&self, device: &str) -> crate::Result<Bound> {
        let endpoint = unsafe { self.enumerator.GetDevice(&HSTRING::from(device))? };
        let manager: IAudioSessionManager2 = unsafe { endpoint.Activate(CLSCTX_ALL, None)? };
        unsafe { manager.RegisterSessionNotification(&self.created)? };
        Ok(Bound { device: device.to_string(), manager, sessions: Vec::new(), processes: HashMap::new() })
    }
}

impl Drop for Mixer {
    fn drop(&mut self) {
        if let Some(bound) = self.bound.take() {
            bound.unbind(&self.created, &self.events);
        }
    }
}

impl Bound {
    /// Lists the sessions again (which also makes Windows start sending `created` notices), tracking new ones and
    /// letting go of expired ones and those whose app has ended.
    fn refresh(&mut self, events: &IAudioSessionEvents, on_change: &Notify) -> crate::Result<()> {
        let list = unsafe { self.manager.GetSessionEnumerator()? };
        let count = unsafe { list.GetCount()? };
        let mut old = std::mem::take(&mut self.sessions);
        for index in 0..count {
            // A session that ends while being read is left out; its end brings a fresh read anyway.
            let Ok(session) = (unsafe { list.GetSession(index) }) else { continue };
            let Ok(control) = session.cast::<IAudioSessionControl2>() else { continue };
            if unsafe { control.GetState() }.is_ok_and(|state| state == AudioSessionStateExpired) {
                continue;
            }
            let Some(instance) = unsafe { control.GetSessionInstanceIdentifier() }.ok().and_then(take) else {
                continue;
            };
            if self.sessions.iter().any(|session| session.instance == instance) {
                continue;
            }
            let tracked = match old.iter().position(|session| session.instance == instance) {
                Some(at) => old.swap_remove(at),
                None => match track(session, control, instance, events) {
                    Some(tracked) => tracked,
                    None => continue,
                },
            };
            if !tracked.system && !self.running(tracked.pid, on_change) {
                old.push(tracked);
                continue;
            }
            self.sessions.push(tracked);
        }
        for gone in old {
            gone.untrack(events);
        }
        self.processes.retain(|pid, _| self.sessions.iter().any(|session| !session.system && session.pid == *pid));
        Ok(())
    }

    /// False once the process `pid` has ended. A process this one may not look at counts as running.
    fn running(&mut self, pid: u32, on_change: &Notify) -> bool {
        if let Some(known) = self.processes.get(&pid) {
            return known.exit.as_ref().is_none_or(ExitWatch::running);
        }
        let exit = match Process::open(pid) {
            Ok(process) => match ExitWatch::start(process, on_change.clone()) {
                Some(exit) if !exit.running() => return false,
                exit => exit,
            },
            // No such process.
            Err(error) if error.code() == E_INVALIDARG => return false,
            Err(_) => None,
        };
        self.processes.insert(pid, Known { name: None, exit });
        true
    }

    /// The process's file description, else its executable's name; read once per process.
    fn process_name(&mut self, pid: u32) -> Option<String> {
        let known = self.processes.get_mut(&pid)?;
        if known.name.is_none() {
            let exe = exe_path(pid).unwrap_or_default();
            known.name = Some(app_name(&AppIdentity::new(None, exe, true)));
        }
        known.name.clone().filter(|name| !name.is_empty())
    }

    fn unbind(self, created: &IAudioSessionNotification, events: &IAudioSessionEvents) {
        for session in self.sessions {
            session.untrack(events);
        }
        // Fails only for a device that is gone, which keeps no notices anyway.
        let _ = unsafe { self.manager.UnregisterSessionNotification(created) };
    }
}

/// Starts following a session; None when it cannot be read.
fn track(
    session: IAudioSessionControl,
    control: IAudioSessionControl2,
    instance: String,
    events: &IAudioSessionEvents,
) -> Option<Tracked> {
    let volume = session.cast::<ISimpleAudioVolume>().ok()?;
    let system = unsafe { control.IsSystemSoundsSession() } == S_OK;
    // Sessions of several processes report the first one (AUDCLNT_S_NO_SINGLE_PROCESS, a success).
    let pid = unsafe { control.GetProcessId() }.unwrap_or_default();
    let identifier = unsafe { control.GetSessionIdentifier() }.ok().and_then(take).unwrap_or_default();
    unsafe { control.RegisterAudioSessionNotification(events) }.ok()?;
    Some(Tracked { instance, control, volume, pid, system, identifier })
}

impl Tracked {
    fn untrack(self, events: &IAudioSessionEvents) {
        // Fails only for a session that is gone, which keeps no notices anyway.
        let _ = unsafe { self.control.UnregisterAudioSessionNotification(events) };
    }
}

/// A thread-pool wait that runs `on_change` once when a process ends.
struct ExitWatch {
    wait: HANDLE,
    process: Process,
    /// The `Notify` the wait's callback reads; freed only after the wait is gone.
    context: *mut Notify,
}

impl ExitWatch {
    fn start(process: Process, on_change: Notify) -> Option<Self> {
        let context = Box::into_raw(Box::new(on_change));
        let mut wait = HANDLE::default();
        let registered = unsafe {
            RegisterWaitForSingleObject(
                &mut wait,
                process.handle(),
                Some(exited),
                Some(context as *const c_void),
                INFINITE,
                WT_EXECUTEONLYONCE,
            )
        };
        if registered.is_err() {
            // SAFETY: the wait was not registered, so nothing else holds `context`.
            drop(unsafe { Box::from_raw(context) });
            return None;
        }
        Some(Self { wait, process, context })
    }

    fn running(&self) -> bool {
        let state = unsafe { WaitForSingleObject(self.process.handle(), 0) };
        state != WAIT_OBJECT_0
    }
}

impl Drop for ExitWatch {
    fn drop(&mut self) {
        // INVALID_HANDLE_VALUE: returns only once a running callback has finished, so `context` is free to go.
        let _ = unsafe { UnregisterWaitEx(self.wait, Some(INVALID_HANDLE_VALUE)) };
        // SAFETY: `context` came from Box::into_raw in `start`, and the wait that read it is gone.
        drop(unsafe { Box::from_raw(self.context) });
    }
}

unsafe extern "system" fn exited(context: *mut c_void, _timed_out: bool) {
    // SAFETY: `context` is the `Notify` an `ExitWatch` keeps alive until this wait is unregistered.
    let on_change = unsafe { &*(context as *const Notify) };
    on_change();
}

/// A string Windows allocated for the caller, freed here.
fn take(raw: PWSTR) -> Option<String> {
    // SAFETY: the session methods return a NUL-terminated string (or null) that the caller frees with CoTaskMemFree.
    let text = (!raw.is_null()).then(|| unsafe { raw.to_string() }).and_then(Result::ok);
    unsafe { CoTaskMemFree(Some(raw.0 as *const c_void)) };
    text
}

/// A session's display name as people read it: `@file,-id` resource names are looked up; empty means none.
fn resolve(name: String) -> Option<String> {
    let name = name.trim();
    if !name.starts_with('@') {
        return Some(name.to_string()).filter(|name| !name.is_empty());
    }
    let mut buffer = [0u16; 512];
    unsafe { SHLoadIndirectString(&HSTRING::from(name), &mut buffer, None) }.ok()?;
    let end = buffer.iter().position(|&unit| unit == 0).unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..end]).trim().to_string()).filter(|name| !name.is_empty())
}

/// Passes on new sessions.
#[implement(IAudioSessionNotification)]
struct Created(Notify);

impl IAudioSessionNotification_Impl for Created_Impl {
    fn OnSessionCreated(&self, _session: windows_core::Ref<IAudioSessionControl>) -> windows::core::Result<()> {
        (self.0)();
        Ok(())
    }
}

/// Passes on a session's changes that `AppVolume` shows (name, level, mute) or that may end it.
#[implement(IAudioSessionEvents)]
struct SessionNotifier(Notify);

impl IAudioSessionEvents_Impl for SessionNotifier_Impl {
    fn OnDisplayNameChanged(&self, _name: &PCWSTR, _context: *const GUID) -> windows::core::Result<()> {
        (self.0)();
        Ok(())
    }

    fn OnIconPathChanged(&self, _path: &PCWSTR, _context: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnSimpleVolumeChanged(&self, _level: f32, _muted: BOOL, _context: *const GUID) -> windows::core::Result<()> {
        (self.0)();
        Ok(())
    }

    fn OnChannelVolumeChanged(
        &self,
        _count: u32,
        _levels: *const f32,
        _changed: u32,
        _context: *const GUID,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnGroupingParamChanged(&self, _group: *const GUID, _context: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnStateChanged(&self, _state: AudioSessionState) -> windows::core::Result<()> {
        (self.0)();
        Ok(())
    }

    fn OnSessionDisconnected(&self, _reason: AudioSessionDisconnectReason) -> windows::core::Result<()> {
        (self.0)();
        Ok(())
    }
}

/// One session as read.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    pid: u32,
    system: bool,
    /// The session's own name, resolved; None when it has none.
    display: Option<String>,
    /// The executable's name its session identifier gives.
    exe: Option<String>,
    volume: VolumeLevel,
}

/// The sessions of one app.
#[derive(Clone, Debug, PartialEq)]
struct Group {
    id: String,
    pid: u32,
    system: bool,
    /// The first session's own name that has one.
    display: Option<String>,
    exe: Option<String>,
    /// The loudest session's level; muted only when every session is.
    volume: VolumeLevel,
}

/// `AppVolume::id`: one word without spaces, so the last word of a command stays the value.
fn app_id(pid: u32, system: bool) -> String {
    if system { SYSTEM_ID.to_string() } else { format!("pid:{pid}") }
}

/// Sessions grouped by process (the system sounds apart), the system sounds first and the rest in the order their
/// first session came.
fn group(seen: &[Seen]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for session in seen {
        let id = app_id(session.pid, session.system);
        match groups.iter_mut().find(|group| group.id == id) {
            Some(group) => {
                group.display = group.display.take().or_else(|| session.display.clone());
                group.exe = group.exe.take().or_else(|| session.exe.clone());
                group.volume.level = group.volume.level.max(session.volume.level);
                group.volume.muted &= session.volume.muted;
            }
            None => groups.push(Group {
                id,
                pid: session.pid,
                system: session.system,
                display: session.display.clone(),
                exe: session.exe.clone(),
                volume: session.volume,
            }),
        }
    }
    // Stable: the apps keep their order.
    groups.sort_by_key(|group| !group.system);
    groups
}

/// What the mixer calls an app: its session's own name, else its process's name (`process`), else its executable's
/// name, else, for system sounds, Windows' words for them, else its id.
fn name(group: &Group, process: Option<String>) -> String {
    group
        .display
        .clone()
        .or(process)
        .or_else(|| group.exe.clone())
        .unwrap_or_else(|| if group.system { SYSTEM_NAME.to_string() } else { group.id.clone() })
}

/// The executable's name without extension in a session identifier, which reads
/// `{device}|\Device\HarddiskVolume3\…\app.exe%b{grouping}` (`#` instead of a path for the system sounds).
fn executable(identifier: &str) -> Option<&str> {
    let (_, process) = identifier.split_once('|')?;
    let path = process.split_once("%b").map_or(process, |(path, _)| path);
    let file = path.rsplit('\\').next()?;
    let stem =
        file.len().checked_sub(4).filter(|&at| file.is_char_boundary(at) && file[at..].eq_ignore_ascii_case(".exe"));
    Some(stem.map_or(file, |at| &file[..at])).filter(|stem| !stem.is_empty() && !stem.starts_with('#'))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn seen(pid: u32, display: Option<&str>, level: f32, muted: bool) -> Seen {
        let volume = VolumeLevel { level, muted };
        Seen { pid, system: false, display: display.map(str::to_string), exe: None, volume }
    }

    #[test]
    fn groups_sessions_of_one_process_with_system_sounds_first() {
        let system = Seen { system: true, ..seen(0, Some("System Sounds"), 1.0, false) };
        let groups = group(&[
            seen(7, None, 0.2, true),
            seen(9, Some("Game"), 0.5, false),
            system,
            seen(7, Some("Browser tab"), 0.8, true),
            seen(7, None, 0.4, false),
        ]);
        let ids: Vec<&str> = groups.iter().map(|group| group.id.as_str()).collect();
        assert_eq!(ids, ["system", "pid:7", "pid:9"]);
        // The loudest session's level, muted only when all are, and the first name given.
        assert_eq!(groups[1].volume, VolumeLevel { level: 0.8, muted: false });
        assert_eq!(groups[1].display.as_deref(), Some("Browser tab"));
        let all_muted = group(&[seen(7, None, 0.2, true), seen(7, None, 0.3, true)]);
        assert_eq!(all_muted[0].volume, VolumeLevel { level: 0.3, muted: true });
    }

    #[test]
    fn ids_are_one_word() {
        assert_eq!(app_id(0, true), "system");
        assert_eq!(app_id(1234, false), "pid:1234");
        assert!(!app_id(u32::MAX, false).contains(char::is_whitespace));
    }

    #[test]
    fn names_prefer_the_session_then_the_process() {
        let named = &group(&[seen(3, Some("Spotify"), 1.0, false)])[0];
        assert_eq!(name(named, Some("Spotify Music".into())), "Spotify");
        let unnamed = &group(&[seen(3, None, 1.0, false)])[0];
        assert_eq!(name(unnamed, Some("Google Chrome".into())), "Google Chrome");
        assert_eq!(name(unnamed, None), "pid:3");
        let exe =
            &group(&[seen(3, None, 1.0, false), Seen { exe: Some("chrome".into()), ..seen(3, None, 1.0, false) }])[0];
        assert_eq!(name(exe, Some("Google Chrome".into())), "Google Chrome");
        assert_eq!(name(exe, None), "chrome");
        let system = &group(&[Seen { system: true, ..seen(0, None, 1.0, false) }])[0];
        assert_eq!(name(system, None), "System sounds");
    }

    #[test]
    fn reads_the_executable_from_session_identifiers() {
        let device = "{0.0.0.00000000}.{6f4b5d8a-0000-4b3c-9a7e-1d2c3b4a5f60}";
        let chrome = format!(
            r"{device}|\Device\HarddiskVolume3\Program Files\Google\Chrome\Application\chrome.EXE%b{{00000000-0000-0000-0000-000000000000}}"
        );
        assert_eq!(executable(&chrome), Some("chrome"));
        assert_eq!(executable(&format!(r"{device}|\Device\HarddiskVolume3\Tools\player%b{{0}}")), Some("player"));
        assert_eq!(executable(&format!("{device}|#%b{{A9EF3FD9-4240-455E-A4D5-F2B3301887B2}}")), None);
        assert_eq!(executable(device), None);
    }

    #[test]
    fn resolves_resource_names() {
        assert_eq!(resolve("  Game  ".into()).as_deref(), Some("Game"));
        assert_eq!(resolve(" ".into()), None);
        // The system sounds' name lives in the audio service's resources on every Windows.
        let system = resolve(r"@%SystemRoot%\System32\AudioSrv.Dll,-202".into());
        assert!(system.is_some_and(|name| !name.starts_with('@')));
    }

    #[test]
    fn lists_apps_on_the_default_output_without_changing_them() {
        let Ok(mut mixer) = Mixer::start(|| {}) else { return };
        let Ok(watcher) = crate::audio::AudioWatcher::start(|| {}) else { return };
        let Ok(state) = watcher.state() else { return };
        let Ok(apps) = mixer.apps(state.default.as_deref()) else { return };
        for app in &apps {
            assert!(!app.id.contains(char::is_whitespace) && !app.name.is_empty(), "{app:?}");
            assert!((0.0..=1.0).contains(&app.volume.level), "{app:?}");
        }
        // A second read keeps the binding and agrees; no device means no apps.
        assert_eq!(mixer.apps(state.default.as_deref()).ok().map(|again| again.len()), Some(apps.len()));
        assert!(!mixer.set_volume("pid:not-an-app", 0.5).unwrap_or(true));
        assert_eq!(mixer.apps(None).ok(), Some(Vec::new()));
        let started = Instant::now();
        drop(mixer);
        assert!(started.elapsed() < Duration::from_secs(2), "took {:?} to stop", started.elapsed());
    }
}
