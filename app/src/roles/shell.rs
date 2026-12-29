//! The shell role: the Bars, the Blob and their Bits, kept in step with mochi.toml, the services Bits need, and
//! Windows' colours.
//!
//! One interface thread runs everything here and never waits: services, the config watcher and the command pipe
//! report through one channel and wake a hidden controller window, which hands events to the Bar host and the Blob,
//! runs the actions they ask for, puts the Blob in the gap a Bar keeps for it, and starts or stops services as the
//! Bits on screen need them.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};

use mochi_bar::Host;
use mochi_bits::resolve::{Spec, resolve};
use mochi_blob::Blob;
use mochi_box::BoxMenu;
use mochi_core::command::{Action, Invocation, Outgoing};
use mochi_core::config::{Config, ConfigError, TEMPLATE, UpdateCheck, line_of};
use mochi_core::drag::{Carried, Effect};
use mochi_core::events::{ConfigFile, Event, Need, PuffKind, PuffNews, ServiceCommand, SnapMove, TrayClick, TrayRule};
use mochi_core::geometry::{Rect, Slot};
use mochi_core::hotkey::Hotkey;
use mochi_core::layouts::{Layout, Layouts, parse_id};
use mochi_core::pins::PinEdit;
use mochi_core::poke::{self, Reply, Request};
use mochi_core::profile::{self, Profile, Situation};
use mochi_core::snap::Dir;
use mochi_core::time::LocaleNames;
use mochi_flip::Flip;
use mochi_glaze::{Rgba, Theme, dominants};
use mochi_pick::Pick;
use mochi_pop::Pop;
use mochi_puff::Puff;
use mochi_services::Services;
use mochi_snap::Snap;
use mochi_spread::Spread;
use mochi_windows::composition::{self, Compositor};
use mochi_windows::fullscreen::FullscreenWatch;
use mochi_windows::paint::Painter;
use mochi_windows::registry::KeyWatch;
use mochi_windows::toplevel::{self, WindowId};
use mochi_windows::window::{self, Waker, Window, WindowEvent, WindowKind, WindowSpec};
use mochi_windows::{
    capture, clipboard, colours, desktops, hotkey, keyboard, layouts, locale, monitors, ocr, power, process, shell,
    system, taskbar, tasks, tiles, wallpaper,
};

use crate::args::ShellOptions;
use crate::paths;
use crate::taskbar_guard::TaskbarGuard;
use crate::theme::SystemColours;

const EXIT_TIMER: usize = 1;
/// Screens settle for a moment after a change; place the Bars once they have.
const SCREENS_TIMER: usize = 2;
const RETHEME_TIMER: usize = 3;
/// Looks again whether a daily update check is due.
const FRESH_TIMER: usize = 4;
const FRESH_EVERY_MS: u32 = 3 * 60 * 60 * 1000;
/// Fires when a profile's time starts or ends.
const PROFILE_TIMER: usize = 5;
/// Checks a few times that Windows still keeps the Bars' space, after a start, a change of settings (the work area is
/// one) and a new taskbar: a restarted Explorer knows no Bars and needs a while.
const SPACE_TIMER: usize = 6;
/// Fires right after the clock was set or the PC woke.
const CLOCK_TIMER: usize = 7;
/// Puts a profile's windows in place.
const WINDOWS_TIMER: usize = 8;
/// After a screen came or went Windows moves windows itself for a moment.
const WINDOWS_MS: u32 = 1500;
const SPACE_EVERY_MS: u32 = 2000;
const SPACE_CHECKS: u32 = 15;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

struct Controller {
    window: Window,
    /// Hides Windows' taskbar while it lives (`--hide-taskbar`); dropped by `tray.windows`, which shows it again.
    taskbar: Option<TaskbarGuard>,
    host: Host,
    blob: Blob,
    puff: Puff,
    pop: Pop,
    flip: Flip,
    box_menu: BoxMenu,
    spread: Spread,
    snap: Snap,
    pick: Pick,
    fullscreen: FullscreenWatch,
    /// Where the Blob was last put.
    slot: Option<Slot>,
    services: Services,
    /// Hands results of background work (update checks) back to this thread as events.
    sink: mochi_services::Sink,
    events: Receiver<Event>,
    wallpaper_tx: Sender<Option<[Rgba; 2]>>,
    wallpaper_rx: Receiver<Option<[Rgba; 2]>>,
    /// Hears of a new wallpaper while its colours are used.
    wallpaper_watch: Option<KeyWatch>,
    config_path: PathBuf,
    config: Option<Config>,
    /// The mochi.toml text last applied, to skip saves that change nothing.
    applied_text: Option<String>,
    /// The last working settings without profiles; profiles are laid over them.
    everyday: Option<Everyday>,
    /// The profiles that applied when last looked, in file order; shown unless `profile_problem` says why not.
    active: Vec<String>,
    /// The profile `profile.use` holds on in place of those that apply; forgotten when Mochi quits.
    held: Option<String>,
    /// The profile whose saved windows `WINDOWS_TIMER` puts in place, and their name.
    arrange: Option<(String, String)>,
    /// The app in front, for profiles with `apps`; Mochi's own windows leave it as it was.
    app: Option<String>,
    locale: LocaleNames,
    system: SystemColours,
    theme: Theme,
    hotkeys: Vec<(i32, Invocation)>,
    needs: HashSet<Need>,
    /// What `Event::Focus` last told the Bits: a focus session is in its focus phase.
    focusing: bool,
    /// Puff news of these kinds is not shown until then: the Panel's own sliders and switches made the change,
    /// as Windows' quick settings show no pop-up for theirs.
    puff_quiet: Vec<(PuffKind, std::time::Instant)>,
    config_problem: Option<String>,
    /// The active profiles together do not work; the settings shown are older.
    profile_problem: Option<String>,
    shortcut_problem: Option<String>,
    /// How many times `SPACE_TIMER` still looks; 0 while it is off.
    space_checks: u32,
    /// The broadcast that says Explorer has a new taskbar.
    taskbar_created: u32,
    ready: bool,
}

/// mochi.toml's everyday settings: as written (for the places of its tables), and in effect with the chosen flavour
/// laid under, before any profile.
struct Everyday {
    text: String,
    written: Config,
    config: Config,
    specs: BTreeMap<String, Spec>,
    profiles: Vec<Profile>,
}

pub fn run(options: ShellOptions) -> crate::Result {
    mochi_fresh::crash::install("shell");
    system::quit_on_console_close(window::current_thread_id());
    let config_path = match options.config {
        Some(path) => PathBuf::from(path),
        None => paths::config()?,
    };
    let compositor = Rc::new(Compositor::for_current_thread()?);
    let painter = Rc::new(Painter::new(&compositor)?);
    let slot: Rc<RefCell<Option<Controller>>> = Rc::default();
    let handler_slot = slot.clone();
    let spec = WindowSpec { title: "Mochi Shell", kind: WindowKind::Hidden, rect: Rect::default() };
    let window = Window::create(&spec, move |window, event| {
        // Windows sends these in the middle of whatever a surface is asking it, such as a Bar for its space, when
        // that surface cannot be changed. Timers wait for the message loop.
        match event {
            WindowEvent::SettingChanged => return window.set_timer(RETHEME_TIMER, 100),
            WindowEvent::DisplayChanged => return window.set_timer(SCREENS_TIMER, 500),
            WindowEvent::TimeChanged => return window.set_timer(CLOCK_TIMER, 10),
            _ => {}
        }
        let Ok(mut slot) = handler_slot.try_borrow_mut() else {
            // Busy further up this thread's stack: try again from the queue.
            if matches!(event, WindowEvent::Wake | WindowEvent::Hotkey(_)) {
                window.waker().wake();
            }
            return;
        };
        let Some(controller) = slot.as_mut() else { return };
        controller.window_event(window, event);
    })?;

    let (tx, events) = mpsc::channel();
    let sink = mochi_services::Sink::new(tx, window.waker());
    let commands = mochi_services::serve_commands(sink.clone())
        .map_err(|error| format!("cannot start the command pipe; is Mochi already running? ({error})"))?;
    let watch = mochi_services::watch_config(config_path.clone(), sink.clone())?;
    // Claim the command pipe before changing Explorer, so a second launch cannot disturb the running shell.
    let taskbar = options.hide_taskbar.then(TaskbarGuard::hide).transpose()?;
    let (wallpaper_tx, wallpaper_rx) = mpsc::channel();
    let system = SystemColours { dark: colours::dark_mode(), accent: colours::accent(), wallpaper: None };
    let controller = Controller {
        window,
        taskbar,
        host: Host::new(compositor.clone(), painter.clone(), window.waker()),
        blob: Blob::new(compositor.clone(), painter.clone(), window.waker()),
        puff: Puff::new(compositor.clone(), painter.clone()),
        pop: Pop::new(compositor.clone(), painter.clone(), window.waker()),
        flip: Flip::new(compositor.clone(), painter.clone(), window.waker()),
        box_menu: BoxMenu::new(compositor.clone(), painter.clone(), window.waker()),
        spread: Spread::new(compositor.clone(), painter.clone(), window.waker()),
        snap: Snap::new(compositor.clone(), painter.clone()),
        pick: Pick::new(compositor.clone(), painter.clone(), window.waker()),
        slot: None,
        fullscreen: {
            let waker = window.waker();
            FullscreenWatch::start(move || waker.wake())
        },
        services: Services::new(sink.clone()),
        sink,
        events,
        wallpaper_tx,
        wallpaper_rx,
        wallpaper_watch: None,
        config_path,
        config: None,
        applied_text: None,
        everyday: None,
        active: Vec::new(),
        held: None,
        arrange: None,
        app: None,
        locale: locale::names(),
        system,
        theme: Theme::default(),
        hotkeys: Vec::new(),
        needs: HashSet::new(),
        focusing: false,
        puff_quiet: Vec::new(),
        config_problem: None,
        profile_problem: None,
        shortcut_problem: None,
        space_checks: 0,
        taskbar_created: taskbar::created_message(),
        ready: false,
    };
    *slot.borrow_mut() = Some(controller);
    if let Some(ms) = options.exit_after_ms {
        window.set_timer(EXIT_TIMER, ms);
    }

    window::run_message_loop();
    if let Some(mut controller) = slot.borrow_mut().take() {
        controller.pick.close();
        controller.spread.close();
        controller.box_menu.close();
        controller.flip.close();
        controller.pop.close();
        controller.puff.close();
        controller.blob.close();
        controller.host.close();
        controller.services.reconcile([]);
        // The taskbar comes back last, after Mochi's tray has gone.
        drop(controller);
    }
    drop(watch);
    drop(commands);
    // Mods get a moment to save; everything of Mochi's own is gone from the screen already.
    mochi_services::mods::settle();
    Ok(ExitCode::SUCCESS)
}

impl Controller {
    fn window_event(&mut self, window: Window, event: WindowEvent) {
        match event {
            WindowEvent::Wake => self.wake(),
            WindowEvent::Hotkey(id) => {
                if let Some((_, invocation)) = self.hotkeys.iter().find(|(i, _)| *i == id) {
                    self.command(invocation.clone());
                }
                self.wake();
            }
            WindowEvent::Timer(RETHEME_TIMER) => {
                window.kill_timer(RETHEME_TIMER);
                self.retheme(true);
                self.watch_space();
            }
            WindowEvent::Broadcast(message) if message == self.taskbar_created => self.watch_space(),
            WindowEvent::Timer(SPACE_TIMER) => {
                self.space_checks = self.space_checks.saturating_sub(1);
                if self.space_checks == 0 {
                    window.kill_timer(SPACE_TIMER);
                }
                self.host.keep_space();
                self.wake();
            }
            WindowEvent::Timer(CLOCK_TIMER) => {
                window.kill_timer(CLOCK_TIMER);
                // After sleep or a clock change the clock service's wait is stale.
                for seconds in [false, true] {
                    self.services.command(&Need::Clock { seconds }, ServiceCommand::Refresh);
                }
                let zones: Vec<Need> =
                    self.services.running().filter(|need| matches!(need, Need::Zones(_))).cloned().collect();
                for need in zones {
                    self.services.command(&need, ServiceCommand::Refresh);
                }
                self.profiles_changed();
                self.set_profile_timer();
                self.wake();
            }
            WindowEvent::Timer(SCREENS_TIMER) => {
                window.kill_timer(SCREENS_TIMER);
                self.fullscreen.check();
                self.host.set_covered(self.fullscreen.covered());
                self.host.screens_changed();
                self.place_blob(true);
                self.profiles_changed();
                self.wake();
            }
            WindowEvent::Timer(PROFILE_TIMER) => {
                self.profiles_changed();
                self.set_profile_timer();
                self.wake();
            }
            WindowEvent::Timer(WINDOWS_TIMER) => {
                window.kill_timer(WINDOWS_TIMER);
                if let Some((profile, set)) = self.arrange.take()
                    && self.active.contains(&profile)
                    && let Err(error) =
                        self.to_service(|n| matches!(n, Need::Snap(_)), ServiceCommand::SnapArrange(set))
                {
                    eprintln!("mochi: profile \"{profile}\": its windows stay where they are: {error}");
                }
            }
            WindowEvent::Timer(EXIT_TIMER) => window::quit(),
            WindowEvent::Timer(FRESH_TIMER) => self.check_updates(false),
            _ => {}
        }
    }

    fn watch_space(&mut self) {
        self.space_checks = SPACE_CHECKS;
        self.window.set_timer(SPACE_TIMER, SPACE_EVERY_MS);
    }

    /// Handles everything that has come in, then starts or stops services to match what is on screen.
    fn wake(&mut self) {
        // The Bar once stayed on top of a fullscreen app as if no event had come. This mends that at the next news.
        self.fullscreen.check();
        self.host.set_covered(self.fullscreen.covered());
        loop {
            let mut busy = false;
            while let Ok(event) = self.events.try_recv() {
                busy = true;
                match event {
                    Event::Config(file) => self.apply_config(file),
                    Event::Command(invocation) => self.command(invocation),
                    Event::Poke(request, answer) => answer.send(self.poke(request)),
                    Event::Puff(news) => self.show_puff(&news),
                    Event::Pop(results) => self.pop.results(results),
                    Event::Flip(news) => self.flip.news(news),
                    Event::Box(news) => self.box_menu.news(news),
                    Event::Spread(news) => self.spread.news(news),
                    Event::Snap(news) => self.snap.news(news),
                    other => {
                        if let Event::Foreground(summary) = &other {
                            self.foreground(summary.as_ref().map(|s| s.app.as_str()));
                        }
                        self.host.event(&other);
                        self.blob.event(&other);
                    }
                }
            }
            while let Ok(colours) = self.wallpaper_rx.try_recv() {
                self.system.wallpaper = colours;
                self.retheme(false);
            }
            if let Some(part) = self.pick.take() {
                self.copy_text_of(part);
            }
            let mut outgoing = self.host.take_outgoing();
            outgoing.extend(self.blob.take_outgoing());
            for item in &outgoing {
                if let Outgoing::Action(Action::Command(invocation)) = item {
                    self.quiet_puff(invocation);
                }
            }
            outgoing.extend(self.pop.take_outgoing());
            outgoing.extend(self.flip.take_outgoing());
            outgoing.extend(self.box_menu.take_outgoing());
            outgoing.extend(self.spread.take_outgoing());
            for item in outgoing {
                busy = true;
                let sent = match item {
                    Outgoing::Action(action) => {
                        self.act(action);
                        Ok(())
                    }
                    Outgoing::Dropped(items) => {
                        self.to_service(|n| *n == Need::Pocket, ServiceCommand::PocketAdd(items))
                    }
                    Outgoing::Rearranged => {
                        self.place_blob(false);
                        Ok(())
                    }
                    Outgoing::Request(
                        command @ (ServiceCommand::FlipList | ServiceCommand::FlipAck | ServiceCommand::FlipHandOver),
                    ) => self.to_service(|n| matches!(n, Need::Flip(_)), command),
                    Outgoing::Request(
                        command @ (ServiceCommand::BoxOpened
                        | ServiceCommand::BoxIcons(_)
                        | ServiceCommand::BoxEdit(_)
                        | ServiceCommand::BoxHandOver),
                    ) => self.to_service(|n| matches!(n, Need::Box(_)), command),
                    Outgoing::Request(command @ (ServiceCommand::SpreadList | ServiceCommand::SpreadMove { .. })) => {
                        self.to_service(|n| matches!(n, Need::Spread(_)), command)
                    }
                    Outgoing::Request(command) => self.to_service(|n| matches!(n, Need::Pop(_)), command),
                };
                if let Err(error) = sent {
                    eprintln!("mochi: {error}");
                }
            }
            // A focus session started or ended: tell every Bit (Pings keeps quiet during one).
            let focusing = self.host.focusing() || self.blob.focusing();
            if focusing != self.focusing {
                busy = true;
                self.focusing = focusing;
                self.host.event(&Event::Focus(focusing));
                self.blob.event(&Event::Focus(focusing));
            }
            if !busy {
                break;
            }
        }
        let needs: HashSet<Need> = self
            .host
            .needs()
            .into_iter()
            .chain(self.blob.needs())
            .chain(self.puff.needs())
            .chain(self.pop.needs())
            .chain(self.flip.needs())
            .chain(self.box_menu.needs())
            .chain(self.spread.needs())
            .chain(self.snap.needs())
            .chain(self.profiles().iter().any(|p| !p.apps.is_empty()).then_some(Need::Foreground))
            .collect();
        if needs != self.needs {
            self.services.reconcile(needs.iter().cloned());
            self.needs = needs;
        }
    }

    fn apply_config(&mut self, file: ConfigFile) {
        let text = match file {
            ConfigFile::Missing => String::new(),
            ConfigFile::Text(text) => text,
            ConfigFile::Unreadable(error) => {
                self.config_problem = Some(format!("mochi.toml could not be read: {error}"));
                self.update_notice();
                return;
            }
        };
        if self.applied_text.as_deref() == Some(text.as_str()) {
            return;
        }
        let checked = Config::parse(&text).and_then(|written| {
            // As written first, so mistakes in the user's own Bits name their lines.
            resolve(&written, &text, &self.locale)?;
            let (config, config_text) = Config::with_profiles(&text, &[])?;
            let specs = resolve(&config, &config_text, &self.locale).map_err(|error| {
                let name = written.flavour_name();
                let place =
                    written.flavours.get(name).map(|table| table.span()).or(written.flavour.as_ref().map(|f| f.span()));
                ConfigError {
                    line: place.map_or(0, |span| line_of(&text, span.start)),
                    message: format!("flavour \"{name}\": {}", error.message),
                }
            })?;
            let profiles = written.profiles();
            // Each profile on its own has to work; together they are tried when they apply.
            for profile in &profiles {
                let (merged, merged_text) = Config::with_profiles(&text, &[&profile.name])?;
                resolve(&merged, &merged_text, &self.locale).map_err(|error| ConfigError {
                    line: written.profile.get(&profile.name).map_or(0, |table| line_of(&text, table.span().start)),
                    message: format!("profile \"{}\": {}", profile.name, error.message),
                })?;
            }
            Ok(Everyday { text: text.clone(), written, config, specs, profiles })
        });
        match checked {
            Ok(everyday) => {
                self.applied_text = Some(text);
                self.config_problem = None;
                self.held.take_if(|held| !everyday.profiles.iter().any(|p| p.name == *held));
                self.everyday = Some(everyday);
                self.set_profile_timer();
                let active = self.situation_profiles();
                self.log_profiles(&active);
                self.active = active;
                self.show_profiles(true);
            }
            Err(error) => {
                eprintln!("mochi: {error}; keeping the last working settings");
                self.config_problem = Some(error.to_string());
                if self.config.is_none() {
                    // Nothing has worked yet: show the defaults rather than nothing.
                    let config = Config::default();
                    if let Ok(specs) = resolve(&config, "", &self.locale) {
                        self.show(config, specs);
                    }
                }
            }
        }
        self.update_notice();
        if !self.ready {
            self.ready = true;
            self.watch_space();
            let _ = composition::wait_for_frame();
            println!("ready startup_ms={}", process::uptime_ms());
            self.tell_about_crashes();
            self.window.set_timer(FRESH_TIMER, FRESH_EVERY_MS);
            self.check_updates(false);
        }
    }

    fn profiles(&self) -> &[Profile] {
        self.everyday.as_ref().map_or(&[], |everyday| &everyday.profiles)
    }

    /// Names of the profiles that apply now: the one held on, else by the screens, the time and the app in front.
    fn situation_profiles(&self) -> Vec<String> {
        if let Some(held) = &self.held {
            return vec![held.clone()];
        }
        let profiles = self.profiles();
        if profiles.is_empty() {
            return Vec::new();
        }
        let time = locale::now();
        let now =
            Situation { screens: monitors::all().len(), hour: time.hour, minute: time.minute, app: self.app.clone() };
        profile::active(profiles, &now).into_iter().map(str::to_string).collect()
    }

    fn log_profiles(&self, active: &[String]) {
        if *active != self.active {
            let names = if active.is_empty() { "none".to_string() } else { active.join(", ") };
            eprintln!("mochi: profiles now: {names}");
        }
    }

    /// Looks again which profiles apply, and shows the settings again when that changed.
    fn profiles_changed(&mut self) {
        let active = self.situation_profiles();
        if active == self.active {
            return;
        }
        self.log_profiles(&active);
        // One held on puts its windows in place itself (`profile.use`).
        let place = profile::windows_to_place(self.profiles(), &self.active, &active).filter(|_| self.held.is_none());
        if let Some((name, set)) = place {
            self.arrange = Some((name.to_string(), set.to_string()));
            self.window.set_timer(WINDOWS_TIMER, WINDOWS_MS);
        }
        self.active = active;
        self.show_profiles(false);
    }

    /// Shows the everyday settings with the active profiles laid over. When those do not work together, says why
    /// and keeps the settings shown, or shows the everyday settings of a `new_file`.
    fn show_profiles(&mut self, new_file: bool) {
        let Some(everyday) = &self.everyday else { return };
        let built = if self.active.is_empty() {
            Ok((everyday.config.clone(), everyday.specs.clone()))
        } else {
            let names: Vec<&str> = self.active.iter().map(String::as_str).collect();
            Config::with_profiles(&everyday.text, &names).and_then(|(config, text)| {
                let specs = resolve(&config, &text, &self.locale).map_err(|error| {
                    let last = names.last().and_then(|name| everyday.written.profile.get(*name));
                    let message = match names[..] {
                        [name] => format!("profile \"{name}\": {}", error.message),
                        _ => format!("profiles {} together: {}", names.join(", "), error.message),
                    };
                    ConfigError { line: last.map_or(0, |table| line_of(&everyday.text, table.span().start)), message }
                })?;
                Ok((config, specs))
            })
        };
        match built {
            Ok((config, specs)) => {
                self.profile_problem = None;
                self.show(config, specs);
            }
            Err(error) => {
                eprintln!("mochi: {error}; keeping the settings shown");
                self.profile_problem = Some(error.to_string());
                if new_file || self.config.is_none() {
                    let (config, specs) = (everyday.config.clone(), everyday.specs.clone());
                    self.show(config, specs);
                }
            }
        }
        self.update_notice();
    }

    /// The app in front changed; profiles with `apps` may apply now.
    fn foreground(&mut self, app: Option<&str>) {
        if app.is_some_and(|app| app.eq_ignore_ascii_case("mochi")) || app == self.app.as_deref() {
            return;
        }
        self.app = app.map(str::to_string);
        if self.profiles().iter().any(|p| !p.apps.is_empty()) {
            self.profiles_changed();
        }
    }

    /// Wakes when the next profile's time starts or ends; off while no profile has a time.
    fn set_profile_timer(&self) {
        self.window.kill_timer(PROFILE_TIMER);
        let time = locale::now();
        if let Some(minutes) = profile::next_change(self.profiles(), time.hour, time.minute) {
            // A moment past the minute, so the new minute has begun.
            let ms = minutes * 60_000 - u32::from(time.second) * 1000 + 500;
            self.window.set_timer(PROFILE_TIMER, ms);
        }
    }

    fn show(&mut self, config: Config, specs: BTreeMap<String, Spec>) {
        self.follow_wallpaper(config.glaze.colour.get_ref() == "wallpaper");
        self.theme = crate::theme::current(&config.glaze, &self.system);
        self.register_hotkeys(&config);
        self.blob.apply(&config, &specs, crate::theme::blob(&self.theme, &config), self.locale.clone());
        self.puff.apply(&config, self.theme.with_effects(&config.glaze.puff));
        self.pop.apply(&config, self.theme.with_effects(&config.glaze.pop));
        self.flip.apply(&config, self.theme.clone());
        self.box_menu.apply(&config, self.theme.clone());
        self.spread.apply(&config, self.theme.clone());
        self.snap.apply(&config, self.theme.clone());
        self.pick.set_theme(self.theme.clone());
        self.host.apply(config.clone(), specs, self.theme.clone(), self.locale.clone());
        self.config = Some(config);
        self.place_blob(true);
    }

    /// The Panel ran `invocation`, whose slider or switch shows the change already: no pop-up for it. Shortcuts and
    /// scripts show nothing themselves, so theirs pop up.
    fn quiet_puff(&mut self, invocation: &Invocation) {
        let command = mochi_core::panel::service_command(&invocation.name, invocation.arg.as_deref());
        let kind = match command {
            Some(Ok((_, ServiceCommand::SetVolume { input, .. } | ServiceCommand::SetMute { input, .. }))) => {
                if input {
                    PuffKind::Microphone
                } else {
                    PuffKind::Volume
                }
            }
            Some(Ok((_, ServiceCommand::SetBrightness(..)))) => PuffKind::Brightness,
            _ => return,
        };
        let until = std::time::Instant::now() + std::time::Duration::from_millis(1500);
        self.puff_quiet.retain(|(k, _)| *k != kind);
        self.puff_quiet.push((kind, until));
    }

    /// Shows Puff's news in the Blob when it goes there and the Blob can take it, else in Puff's own bubble.
    fn show_puff(&self, news: &PuffNews) {
        let now = std::time::Instant::now();
        if self.puff_quiet.iter().any(|(kind, until)| *kind == news.kind && now < *until) {
            return;
        }
        let in_blob = self.puff.in_blob() && self.blob.puff(mochi_puff::view::look(news), self.puff.stay_ms());
        if !in_blob {
            self.puff.show(news);
        }
    }

    /// Puts the Blob in the gap a Bar keeps for it; `always` also when the gap has not moved (new Bars cover it).
    fn place_blob(&mut self, always: bool) {
        let slot = self.host.blob_slot();
        if always || slot != self.slot {
            self.slot = slot;
            self.blob.place(slot);
        }
        // Also when the gap is where it was: the Bar may be a new one.
        self.host.keep_below(self.blob.window());
    }

    fn update_notice(&self) {
        let problem = self.config_problem.as_ref().or(self.profile_problem.as_ref()).or(self.shortcut_problem.as_ref());
        self.host.set_notice(problem.cloned());
    }

    fn register_hotkeys(&mut self, config: &Config) {
        for (id, _) in self.hotkeys.drain(..) {
            hotkey::unregister(&self.window, id);
        }
        self.shortcut_problem = None;
        for (index, (command, shortcut)) in config.keys.iter().enumerate() {
            if !config.shortcut_active(command) {
                continue;
            }
            let Ok(key) = Hotkey::parse(shortcut.get_ref()) else { continue };
            let id = index as i32 + 1;
            match hotkey::register(&self.window, id, key) {
                Ok(()) => self.hotkeys.push((id, Invocation::parse(command))),
                Err(_) => {
                    let problem = format!("{key} for {command} is already used by another program");
                    eprintln!("mochi: {problem}");
                    self.shortcut_problem = Some(problem);
                }
            }
        }
    }

    /// Reads Windows' colours again and repaints if the theme changed; the wallpaper is read off this thread.
    fn retheme(&mut self, reread: bool) {
        let Some(config) = &self.config else { return };
        if reread {
            self.system.dark = colours::dark_mode();
            self.system.accent = colours::accent();
            if config.glaze.colour.get_ref() == "wallpaper" {
                self.read_wallpaper();
            }
        }
        let theme = crate::theme::current(&config.glaze, &self.system);
        if theme != self.theme {
            self.theme = theme;
            self.host.set_theme(self.theme.clone());
            self.blob.set_theme(crate::theme::blob(&self.theme, config));
            self.puff.set_theme(self.theme.with_effects(&config.glaze.puff));
            self.pop.set_theme(self.theme.with_effects(&config.glaze.pop));
            self.flip.set_theme(self.theme.clone());
            self.box_menu.set_theme(self.theme.clone());
            self.spread.set_theme(self.theme.clone());
            self.snap.set_theme(self.theme.clone());
            self.pick.set_theme(self.theme.clone());
            self.place_blob(true);
        }
    }

    /// Reads the wallpaper's colours now and after every change while they are used.
    fn follow_wallpaper(&mut self, used: bool) {
        if !used {
            self.wallpaper_watch = None;
            return;
        }
        if self.wallpaper_watch.is_some() {
            return;
        }
        let (tx, waker) = (self.wallpaper_tx.clone(), self.window.waker());
        match wallpaper::watch(move || read_wallpaper(tx.clone(), waker)) {
            Ok(watch) => self.wallpaper_watch = Some(watch),
            Err(error) => eprintln!("mochi: cannot follow the wallpaper: {error}"),
        }
        self.read_wallpaper();
    }

    fn read_wallpaper(&self) {
        read_wallpaper(self.wallpaper_tx.clone(), self.window.waker());
    }

    fn act(&mut self, action: Action) {
        match action {
            Action::Command(invocation) => self.command(invocation),
            Action::Open(target) => {
                if let Err(error) = shell::open(&target) {
                    eprintln!("mochi: cannot open {target}: {error}");
                }
            }
            Action::Run(line) => {
                let spawned =
                    Command::new("cmd").raw_arg(format!("/d /c {line}")).creation_flags(CREATE_NO_WINDOW).spawn();
                if let Err(error) = spawned {
                    eprintln!("mochi: cannot run {line}: {error}");
                }
            }
        }
    }

    /// Answers another process (Poke).
    fn poke(&mut self, request: Request) -> Reply {
        match request {
            Request::Run(invocation) => self.run_command(&invocation).map(|()| Vec::new()),
            Request::Flavours => Ok(match &self.everyday {
                Some(Everyday { written, .. }) => poke::flavours(&written.flavours(), written.flavour_name()),
                None => poke::flavours(&Config::default().flavours(), "mochi"),
            }),
            Request::Profiles => Ok(poke::profiles(self.profiles(), &self.active, self.held.as_deref())),
        }
    }

    fn command(&mut self, invocation: Invocation) {
        if let Err(error) = self.run_command(&invocation) {
            eprintln!("mochi: {invocation}: {error}");
        }
    }

    /// Runs a command, or says why it could not be. A service does its part on its own thread later, so what fails
    /// there is not known here.
    fn run_command(&mut self, invocation: &Invocation) -> Result<(), String> {
        let name = invocation.name.as_str();
        let arg = invocation.arg.as_deref();
        let text = arg.map(str::trim).filter(|a| !a.is_empty());
        let plain = |result: mochi_windows::Result<()>| result.map_err(|error| error.to_string());
        let media = |command| {
            let sent = self.services.command(&Need::Media, command);
            sent.then_some(()).ok_or_else(|| "no media Bit is on screen".to_string())
        };
        match name {
            "mochi.quit" => window::quit(),
            "config.open" => return self.open_config(),
            "tune.open" => return open_tune(),
            "fresh.check" => self.check_updates(true),
            "config.reload" => {
                self.applied_text = None;
                let file = match std::fs::read_to_string(&self.config_path) {
                    Ok(text) => ConfigFile::Text(text),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => ConfigFile::Missing,
                    Err(error) => ConfigFile::Unreadable(error.to_string()),
                };
                self.apply_config(file);
                return self.config_problem.clone().map_or(Ok(()), Err);
            }
            "flavour.use" => return self.use_flavour(text.ok_or("needs a flavour's name")?),
            "profile.use" => {
                let name = text.ok_or("needs a profile's name")?;
                let profile = self.profiles().iter().find(|p| p.name == name);
                let set = profile.ok_or_else(|| format!("mochi.toml has no profile \"{name}\""))?.windows.clone();
                self.held = Some(name.to_string());
                self.profiles_changed();
                if let Some(problem) = self.profile_problem.clone() {
                    return Err(problem);
                }
                if let Some(set) = set {
                    // The profile's own settings may have started Snap only now.
                    self.wake();
                    // Asked for, so what is missing starts too, as Open does.
                    return self
                        .to_service(|n| matches!(n, Need::Snap(_)), ServiceCommand::SnapOpen(set))
                        .map_err(|_| "the profile is on, but Snap is off ([snap] enabled = false)".into());
                }
            }
            "profile.auto" => {
                self.held = None;
                self.profiles_changed();
            }
            "pop.forget" => {
                let key = text.ok_or("needs a result's key")?;
                return self.to_service(|n| matches!(n, Need::Pop(_)), ServiceCommand::PopForget(key.into()));
            }
            "pop.open" | "pop.close" => {
                // Pop, Box and Spread take over from each other; what was in front of the first gets the keyboard back.
                let before = self.box_menu.previous().or_else(|| self.spread.previous());
                if !self.pop.command(invocation) {
                    return Err("Pop is off ([pop] enabled = false)".into());
                }
                if let Some(window) = before {
                    self.pop.returns_to(window);
                }
            }
            "box.open" | "box.close" => {
                let before = self.pop.previous().or_else(|| self.spread.previous());
                if !self.box_menu.command(invocation) {
                    return Err("Box is off ([box] enabled = false)".into());
                }
                if let Some(window) = before {
                    self.box_menu.returns_to(window);
                }
            }
            "box.pin" | "box.unpin" => {
                let key = text.ok_or("needs an app's id or a full path")?;
                let edit = if name == "box.pin" { PinEdit::Pin } else { PinEdit::Unpin };
                return self.to_service(|n| matches!(n, Need::Box(_)), ServiceCommand::BoxEdit(edit(key.into())));
            }
            "spread.open" | "spread.close" => {
                let before = self.pop.previous().or_else(|| self.box_menu.previous());
                if !self.spread.command(invocation) {
                    return Err("Spread is off ([spread] enabled = false)".into());
                }
                if let Some(window) = before {
                    self.spread.returns_to(window);
                }
            }
            "desktops.switch" => {
                let steps = text.and_then(|a| a.parse().ok()).and_then(|number| desktops::read().steps_to(number));
                desktops::step(steps.ok_or("needs the number of a desktop there is")?);
            }
            "desktops.next" => desktops::step(1),
            "desktops.previous" => desktops::step(-1),
            "desktops.new" => desktops::add(),
            "desktops.close" => desktops::close(),
            "tiles.run" => tiles::run(text.ok_or("needs a command of Mochi Tiles")?),
            "keyboard.next" | "keyboard.previous" | "keyboard.use" => {
                let id = if name == "keyboard.use" {
                    text.and_then(parse_id).ok_or("needs a keyboard layout's handle, such as 04090409")?
                } else {
                    let list = layouts::list().into_iter().map(|id| Layout { id, ..Layout::default() }).collect();
                    let state = Layouts { list, current: layouts::current().unwrap_or_default() };
                    let other = state.neighbour(name == "keyboard.previous");
                    other.ok_or("there is no other keyboard layout; Windows' language settings add one")?.id
                };
                layouts::switch(id).map_err(|error| error.message())?;
                // The Bit need not wait for the next look.
                self.services.command(&Need::Layouts, ServiceCommand::Refresh);
            }
            _ if name.starts_with("snap.") => {
                let command = snap_command(name, arg).ok_or("needs a name")?;
                return self.to_service(|n| matches!(n, Need::Snap(_)), command);
            }
            "flip.open" | "flip.close" => {
                if !self.flip.command(invocation) {
                    return Err("Flip is off ([flip] enabled = false)".into());
                }
            }
            "shell.launch" | "shell.admin" | "shell.reveal" => {
                let target = text.ok_or("needs a path, shortcut or app")?;
                match name {
                    "shell.launch" => return plain(tasks::launch(target)),
                    "shell.admin" => {
                        // Waits until the user answers Windows' administrator prompt.
                        let target = target.to_string();
                        std::thread::spawn(move || {
                            if let Err(error) = shell::run_as_admin(&target) {
                                eprintln!("mochi: shell.admin {target}: {error}");
                            }
                        });
                    }
                    _ => return plain(shell::reveal(target)),
                }
            }
            "text.copy" | "text.paste" => {
                plain(clipboard::put_text(&self.window, arg.ok_or("needs text")?))?;
                if name == "text.paste" {
                    keyboard::paste_soon();
                }
            }
            "process.end" => {
                let pid = text.and_then(|a| a.parse::<u32>().ok()).ok_or("needs a process id")?;
                return plain(process::end(pid));
            }
            "window.focus" => {
                tiles::switch_to(window_id(text).ok_or("needs a window id")?);
            }
            "power.lock" => return plain(power::lock()),
            "power.sleep" => return plain(power::sleep()),
            "power.hibernate" => return plain(power::hibernate()),
            "power.restart" => return plain(power::restart()),
            "power.shutdown" => return plain(power::shutdown()),
            "power.signout" => return plain(power::sign_out()),
            "media.play_pause" => return media(ServiceCommand::MediaPlayPause),
            "media.next" => return media(ServiceCommand::MediaNext),
            "media.previous" => return media(ServiceCommand::MediaPrevious),
            "media.seek" => {
                let fraction = text.and_then(|a| a.parse::<f32>().ok()).filter(|fraction| fraction.is_finite());
                let fraction = fraction.ok_or("needs a position from 0 to 1")?;
                media(ServiceCommand::MediaSeek(fraction.clamp(0.0, 1.0)))?;
                // Windows can keep reporting the pre-seek timeline for several seconds.
                let seek = Event::Command(invocation.clone());
                self.host.event(&seek);
                self.blob.event(&seek);
            }
            "media.output" => {
                let id = arg.ok_or("needs a device id")?;
                return self.to_service(|n| *n == Need::Audio, ServiceCommand::SetOutput(id.to_string()));
            }
            "clipboard.copy" | "clipboard.pin" | "clipboard.unpin" | "clipboard.remove" | "clipboard.clear" => {
                let id = || text.and_then(|a| a.parse::<u64>().ok()).ok_or("needs an entry id");
                let command = match name {
                    "clipboard.clear" => ServiceCommand::ClipClear,
                    "clipboard.copy" => ServiceCommand::ClipCopy(id()?),
                    "clipboard.pin" => ServiceCommand::ClipPin(id()?, true),
                    "clipboard.unpin" => ServiceCommand::ClipPin(id()?, false),
                    _ => ServiceCommand::ClipRemove(id()?),
                };
                return self.to_service(|n| matches!(n, Need::Clipboard { .. }), command);
            }
            "reminders.add" => {
                let words = text.ok_or("needs the reminder in plain words")?;
                return self.to_service(|n| *n == Need::Reminders, ServiceCommand::ReminderAdd(words.to_string()));
            }
            "reminders.remove" => {
                let id = text.and_then(|id| id.parse().ok()).ok_or("needs a reminder's id")?;
                return self.to_service(|n| *n == Need::Reminders, ServiceCommand::ReminderRemove(id));
            }
            _ if let Some(parsed) = mochi_core::todo::service_command(name, arg) => {
                return self.to_service(|n| *n == Need::Todos, parsed?);
            }
            _ if let Some(parsed) = mochi_core::notes::service_command(name, arg) => {
                let command = parsed?;
                if matches!(command, ServiceCommand::NoteWrite { .. }) {
                    // The Bit shows what is typed at once, not when it has been saved.
                    let typed = Event::Command(invocation.clone());
                    self.host.event(&typed);
                    self.blob.event(&typed);
                }
                return self.to_service(|n| matches!(n, Need::Notes { .. }), command);
            }
            "capture.text" => {
                let wait = mochi_core::pictures::wait(arg)?;
                if wait == 0 {
                    return self.pick.start("Drag over text to copy it").map_err(|error| error.message());
                }
                let sink = self.sink.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(wait.into()));
                    sink.send(Event::Command(Invocation::new("capture.text")));
                });
            }
            _ if let Some(parsed) = mochi_core::pictures::capture_command(name, arg) => {
                return self.to_service(|n| matches!(n, Need::Captures { .. }), parsed?);
            }
            _ if let Some(parsed) = mochi_core::pictures::wallpaper_command(name, arg) => {
                return self.to_service(|n| matches!(n, Need::Wallpapers { .. }), parsed?);
            }
            _ if name.starts_with("pocket.") => {
                return self.to_service(|n| *n == Need::Pocket, pocket_command(name, arg)?);
            }
            "tasks.activate" => {
                let id = window_id(text).ok_or("needs a window id")?;
                if toplevel::foreground() == Some(id) {
                    toplevel::minimise(id);
                } else if !tiles::show(id) {
                    toplevel::bring_to_front(id);
                }
            }
            _ if name.starts_with("ai.") => {
                let command = match name {
                    "ai.claude.setup" => ServiceCommand::ClaudeStatusLine(true),
                    "ai.claude.remove" => ServiceCommand::ClaudeStatusLine(false),
                    "ai.codex.login" => ServiceCommand::CodexLogin,
                    "ai.codex.connect" => ServiceCommand::CodexConnect,
                    "ai.codex.disconnect" => ServiceCommand::CodexDisconnect,
                    "ai.claude.connect" => ServiceCommand::ClaudeConnect,
                    "ai.claude.disconnect" => ServiceCommand::ClaudeDisconnect,
                    "ai.claude.login" => ServiceCommand::ClaudeLogin,
                    _ => return Err("is not a command".into()),
                };
                return self.to_service(|n| *n == Need::Ai, command);
            }
            _ if let Some(parsed) = mochi_core::panel::service_command(name, arg) => {
                let (need, command) = parsed?;
                return self.to_service(|n| *n == need, command);
            }
            _ if let Some(parsed) = mochi_core::pings::service_command(name, arg) => {
                return self.to_service(|n| matches!(n, Need::Pings { .. }), parsed?);
            }
            _ if name.starts_with("tasks.") => {
                return self.to_service(|n| matches!(n, Need::Tasks { .. }), tasks_command(name, arg)?);
            }
            _ if name.starts_with("tray.") => {
                let command = tray_command(name, arg)?;
                if command == ServiceCommand::TrayMochi(false) {
                    // The way back: Windows' tray lives on its taskbar, so show that too.
                    self.taskbar = None;
                }
                return self.to_service(|n| *n == Need::Tray, command);
            }
            "window.minimise" | "window.maximise" | "window.pin" | "window.close" => {
                let id = window_id(text).or_else(toplevel::foreground).ok_or("there is no window in front")?;
                match name {
                    "window.minimise" => toplevel::minimise(id),
                    "window.maximise" => toplevel::toggle_maximise(id),
                    "window.pin" => {
                        let pinned = toplevel::set_topmost(id, !toplevel::summary(id).topmost);
                        // Topmost changes raise no window event; ask for the Window Bit's state again.
                        self.services.command(&Need::Foreground, ServiceCommand::Refresh);
                        return plain(pinned);
                    }
                    _ => toplevel::close(id),
                }
            }
            "bar.focus" => {
                self.host.command(invocation);
            }
            _ if name.starts_with("blob.") => {
                self.blob.command(invocation)?;
            }
            _ => {
                let Some((id, command)) = name.strip_prefix("bit.").and_then(|rest| rest.rsplit_once('.')) else {
                    return Err("is not a command".into());
                };
                if !self.host.has(id) && !self.blob.has(id) {
                    return Err(format!("no Bit \"{id}\" is on a Bar or in the Blob"));
                }
                match command {
                    "refresh" => {
                        for need in self.host.needs_of(id).into_iter().chain(self.blob.needs_of(id)) {
                            self.services.command(&need, ServiceCommand::Refresh);
                        }
                    }
                    // A popover when a Bar shows the Bit, else the Blob's tab.
                    "open" => {
                        if !self.host.command(invocation) && !self.blob.command(invocation)? {
                            return Err(format!("\"{id}\" has nothing to open"));
                        }
                    }
                    // To every copy of the Bit. One that changes nothing is no failure.
                    _ => {
                        self.host.command(invocation);
                        self.blob.command(invocation)?;
                        let mut needs = self.host.needs_of(id).into_iter().chain(self.blob.needs_of(id));
                        if let Some(need) = needs.find(|need| matches!(need, Need::Mod { .. })) {
                            let input = mochi_core::mods::input(command, arg)?;
                            return self.to_service(|n| *n == need, ServiceCommand::Mod(input));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Writes the flavour `name` into mochi.toml, as Tune does, and shows it.
    fn use_flavour(&mut self, name: &str) -> Result<(), String> {
        let before = match std::fs::read_to_string(&self.config_path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => TEMPLATE.into(),
            Err(error) => return Err(format!("mochi.toml could not be read: {error}")),
        };
        let after = mochi_tune::choose_flavour(&before, name)?;
        if after == before {
            return Ok(());
        }
        mochi_services::store::write_atomically(&self.config_path, after.as_bytes())
            .map_err(|error| format!("cannot save mochi.toml: {error}"))?;
        // The file's watch finds it applied already.
        self.apply_config(ConfigFile::Text(after));
        self.config_problem.clone().map_or(Ok(()), Err)
    }

    /// Hands `command` to the running service whose need matches; fails when none runs (nothing on screen needs it).
    fn to_service(&self, matches: impl Fn(&Need) -> bool, command: ServiceCommand) -> Result<(), String> {
        let need = self.needs.iter().find(|need| matches(need));
        let need = need.ok_or("the part of Mochi that does this is switched off or not on screen")?;
        self.services.command(need, command);
        Ok(())
    }

    /// Looks for a newer Mochi off this thread: when `asked`, or when daily checks are on and one is due. Says what it
    /// found in the Blob; installing is only ever done from Tune, after a click.
    fn check_updates(&self, asked: bool) {
        let daily = self.config.as_ref().is_some_and(|c| c.fresh.check == UpdateCheck::Daily);
        if !asked && !(daily && mochi_fresh::update::due()) {
            return;
        }
        let sink = self.sink.clone();
        std::thread::spawn(move || {
            let result = mochi_fresh::update::check();
            mochi_fresh::update::record_check();
            let text = match result {
                Ok(Some(manifest)) => format!("Mochi {} is ready: install it from Tune, Updates", manifest.version),
                Ok(None) if asked => format!("Mochi {} is up to date", mochi_fresh::VERSION),
                Ok(None) => return,
                Err(error) => {
                    eprintln!("mochi: update check: {error}");
                    if !asked {
                        return;
                    }
                    format!("Could not check for updates: {error}")
                }
            };
            sink.send(Event::Command(Invocation::with_arg("blob.peek", text)));
        });
    }

    /// Reads the text in a part of the screen off this thread, puts it on the clipboard and says so in the Blob.
    fn copy_text_of(&self, part: Rect) {
        let sink = self.sink.clone();
        std::thread::spawn(move || {
            // The picker's windows have been hidden; they leave the screen with the next frames.
            for _ in 0..3 {
                let _ = composition::wait_for_frame();
            }
            let lines = capture::area(part).and_then(|shot| ocr::read(&shot));
            let news = match lines {
                Ok(lines) if lines.is_empty() => "No text found there".to_string(),
                Ok(lines) => {
                    let news = match &lines[..] {
                        [line] => format!("Copied: {line}"),
                        [line, rest @ ..] => format!("Copied {} lines: {line} …", rest.len() + 1),
                        [] => String::new(),
                    };
                    sink.send(Event::Command(Invocation::with_arg("text.copy", lines.join("\r\n"))));
                    news
                }
                Err(error) => {
                    eprintln!("mochi: capture.text: {error}");
                    format!("Could not read the text: {}", error.message())
                }
            };
            sink.send(Event::Command(Invocation::with_arg("blob.peek", news)));
        });
    }

    /// After a crash, says once that a report was saved; Tune shows it and offers to send it.
    fn tell_about_crashes(&self) {
        if mochi_fresh::crash::unseen().is_empty() {
            return;
        }
        mochi_fresh::crash::mark_seen();
        let text = "Mochi stopped unexpectedly last time: the report is in Tune, Crash reports";
        // Without a Blob, Tune still shows it.
        let _ = self.blob.command(&Invocation::with_arg("blob.peek", text));
    }

    fn open_config(&self) -> Result<(), String> {
        let path = &self.config_path;
        mochi_fresh::install::create_config(path)
            .map_err(|error| format!("cannot create {}: {error}", path.display()))?;
        // .toml often has no program associated with it; Notepad always opens it.
        if shell::open(&path.to_string_lossy()).is_err() {
            Command::new("notepad.exe")
                .arg(path)
                .spawn()
                .map_err(|error| format!("cannot open {}: {error}", path.display()))?;
        }
        Ok(())
    }
}

/// Sends the wallpaper's colours, None when it is a plain colour, from a thread of its own: reading a large picture
/// takes a while.
fn read_wallpaper(tx: Sender<Option<[Rgba; 2]>>, waker: Waker) {
    std::thread::spawn(move || {
        let colours = colours::wallpaper_pixels().and_then(|pixels| dominants(&pixels));
        if tx.send(colours).is_ok() {
            waker.wake();
        }
    });
}

/// Starts Tune in its own process (a second one only brings the first to the front).
fn open_tune() -> Result<(), String> {
    let started = std::env::current_exe().and_then(|exe| Command::new(exe).arg("tune").spawn());
    started.map(drop).map_err(|error| format!("cannot start Tune: {error}"))
}

fn window_id(text: Option<&str>) -> Option<WindowId> {
    text?.parse().ok().map(WindowId::from_raw)
}

/// What a `snap.*` command asks of the Snap service; None when it lacks the name it needs.
fn snap_command(name: &str, arg: Option<&str>) -> Option<ServiceCommand> {
    let named = || arg.map(str::trim).filter(|name| !name.is_empty()).map(str::to_string);
    let to = |to| Some(ServiceCommand::SnapMove(to));
    match name {
        "snap.left" => to(SnapMove::To(Dir::Left)),
        "snap.right" => to(SnapMove::To(Dir::Right)),
        "snap.up" => to(SnapMove::To(Dir::Up)),
        "snap.down" => to(SnapMove::To(Dir::Down)),
        "snap.next" => to(SnapMove::Next),
        "snap.restore" => to(SnapMove::Restore),
        "snap.zone" => named().and_then(|name| to(SnapMove::Zone(name))),
        "snap.save" => named().map(ServiceCommand::SnapSave),
        "snap.open" => named().map(ServiceCommand::SnapOpen),
        "snap.forget" => named().map(ServiceCommand::SnapForget),
        _ => None,
    }
}

/// Splits `<word> <key>` arguments: the key comes last because it may contain spaces.
fn word_and_key(arg: Option<&str>) -> Option<(&str, &str)> {
    let (word, key) = arg?.trim().split_once(char::is_whitespace)?;
    let key = key.trim();
    (!key.is_empty()).then_some((word, key))
}

/// Reads a `tasks.*` command (other than `tasks.activate`) into the request for the Tasks service.
fn tasks_command(name: &str, arg: Option<&str>) -> Result<ServiceCommand, &'static str> {
    let text = arg.map(str::trim).filter(|a| !a.is_empty());
    let key = || text.map(str::to_string).ok_or("needs an app's key");
    Ok(match name {
        "tasks.launch" => ServiceCommand::TaskLaunch(key()?),
        "tasks.pin" => ServiceCommand::TaskPin(key()?, true),
        "tasks.unpin" => ServiceCommand::TaskPin(key()?, false),
        "tasks.close" => ServiceCommand::TaskClose(key()?),
        "tasks.jumplist" => ServiceCommand::TaskJumpList(key()?),
        "tasks.move" => {
            let (position, key) = word_and_key(text).ok_or("needs a position, then an app's key")?;
            let position = position.parse::<usize>().ok().filter(|p| *p >= 1).ok_or("needs a position from 1")?;
            ServiceCommand::TaskMove(key.to_string(), position - 1)
        }
        "tasks.number" => {
            let (new, number) = match text.and_then(|t| t.strip_prefix("new")) {
                Some(rest) => (true, rest.trim()),
                None => (false, text.unwrap_or_default()),
            };
            let number = number.parse::<u8>().ok().filter(|n| (1..=10).contains(n)).ok_or("needs 1 to 10")?;
            ServiceCommand::TaskNumber { number, new }
        }
        "tasks.jump" => ServiceCommand::TaskJump(text.and_then(|t| t.parse().ok()).ok_or("needs an entry id")?),
        _ => return Err("is not a Tasks command"),
    })
}

/// Reads a `tray.*` command into the request for the Tray service.
fn tray_command(name: &str, arg: Option<&str>) -> Result<ServiceCommand, &'static str> {
    let parts = word_and_key(arg);
    Ok(match name {
        "tray.click" => {
            let (click, key) = parts.ok_or("needs left, right, middle, double or key, then the icon's key")?;
            let click = match click {
                "left" => TrayClick::Left,
                "right" => TrayClick::Right,
                "middle" => TrayClick::Middle,
                "double" => TrayClick::Double,
                "key" => TrayClick::Key,
                _ => return Err("needs left, right, middle, double or key"),
            };
            ServiceCommand::TrayClick(key.to_string(), click)
        }
        "tray.hover" => match parts.ok_or("needs on or off, then the icon's key")? {
            ("on", key) => ServiceCommand::TrayHover(key.to_string(), true),
            ("off", key) => ServiceCommand::TrayHover(key.to_string(), false),
            _ => return Err("needs on or off"),
        },
        "tray.rule" => {
            let (rule, key) = parts.ok_or("needs always, active or never, then the icon's key")?;
            let rule = match rule {
                "always" => TrayRule::Always,
                "active" => TrayRule::Active,
                "never" => TrayRule::Never,
                _ => return Err("needs always, active or never"),
            };
            ServiceCommand::TrayRule(key.to_string(), rule)
        }
        "tray.move" => {
            let (position, key) = parts.ok_or("needs a position, then the icon's key")?;
            let position = position.parse::<usize>().ok().filter(|p| *p >= 1).ok_or("needs a position from 1")?;
            ServiceCommand::TrayMove(key.to_string(), position - 1)
        }
        "tray.windows" => ServiceCommand::TrayMochi(false),
        "tray.mochi" => ServiceCommand::TrayMochi(true),
        _ => return Err("is not a Tray command"),
    })
}

/// Reads a `pocket.*` command into the request for the Pocket service, or says what its argument lacks.
fn pocket_command(name: &str, arg: Option<&str>) -> Result<ServiceCommand, &'static str> {
    let text = arg.map(str::trim).filter(|a| !a.is_empty());
    let id = || text.and_then(|a| a.parse::<u64>().ok()).ok_or("needs an item id");
    let name_arg = || text.map(str::to_string).ok_or("needs a pocket name");
    Ok(match name {
        "pocket.add" => {
            ServiceCommand::PocketAdd(vec![Carried::Text(text.ok_or("needs a path, link or text")?.into())])
        }
        "pocket.paste" => ServiceCommand::PocketPaste,
        "pocket.copy" => ServiceCommand::PocketCopy(text.map(|_| id()).transpose()?),
        "pocket.remove" => ServiceCommand::PocketRemove(id()?),
        "pocket.clear" => ServiceCommand::PocketClear,
        "pocket.mode" => match text {
            Some("copy") => ServiceCommand::PocketMoves(false),
            Some("move") => ServiceCommand::PocketMoves(true),
            _ => return Err("needs copy or move"),
        },
        "pocket.new" => ServiceCommand::PocketNew(name_arg()?),
        "pocket.switch" => ServiceCommand::PocketSwitch(name_arg()?),
        "pocket.rename" => ServiceCommand::PocketRename(name_arg()?),
        "pocket.delete" => ServiceCommand::PocketDelete,
        "pocket.dragged" => {
            let (ids, effect) = text.and_then(|t| t.rsplit_once(' ')).ok_or("needs item ids and an effect")?;
            let effect = Effect::parse(effect).ok_or("needs an effect: none, copy, move or link")?;
            let ids: Result<Vec<u64>, _> = ids.split(',').map(|id| id.trim().parse::<u64>()).collect();
            ServiceCommand::PocketDragged(ids.map_err(|_| "needs item ids, comma separated")?, effect)
        }
        _ => return Err("is not a Pocket command"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_pocket_commands() {
        assert_eq!(
            pocket_command("pocket.add", Some(" C:\\a b.txt ")),
            Ok(ServiceCommand::PocketAdd(vec![Carried::Text("C:\\a b.txt".into())]))
        );
        assert_eq!(pocket_command("pocket.copy", None), Ok(ServiceCommand::PocketCopy(None)));
        assert_eq!(pocket_command("pocket.copy", Some("7")), Ok(ServiceCommand::PocketCopy(Some(7))));
        assert_eq!(pocket_command("pocket.mode", Some("move")), Ok(ServiceCommand::PocketMoves(true)));
        assert_eq!(pocket_command("pocket.new", Some(" Work ")), Ok(ServiceCommand::PocketNew("Work".into())));
        assert_eq!(
            pocket_command("pocket.dragged", Some("3,4 move")),
            Ok(ServiceCommand::PocketDragged(vec![3, 4], Effect::Move))
        );
        for (name, arg) in [
            ("pocket.add", Some("  ")),
            ("pocket.remove", Some("x")),
            ("pocket.copy", Some("x")),
            ("pocket.mode", Some("delete")),
            ("pocket.switch", None),
            ("pocket.dragged", Some("3 explode")),
            ("pocket.dragged", Some("a,b copy")),
            ("pocket.dance", None),
        ] {
            assert!(pocket_command(name, arg).is_err(), "{name} {arg:?}");
        }
    }

    #[test]
    fn tasks_and_tray_commands_take_the_key_last_with_its_spaces() {
        let code = r"c:\program files\microsoft vs code\code.exe";
        assert_eq!(tasks_command("tasks.launch", Some(code)), Ok(ServiceCommand::TaskLaunch(code.into())));
        assert_eq!(
            tasks_command("tasks.move", Some(&format!("2 {code}"))),
            Ok(ServiceCommand::TaskMove(code.into(), 1))
        );
        assert_eq!(
            tasks_command("tasks.number", Some("10")),
            Ok(ServiceCommand::TaskNumber { number: 10, new: false })
        );
        assert_eq!(
            tasks_command("tasks.number", Some("new 3")),
            Ok(ServiceCommand::TaskNumber { number: 3, new: true })
        );
        assert_eq!(tasks_command("tasks.jump", Some("7")), Ok(ServiceCommand::TaskJump(7)));
        let icon = r"c:\program files\discord\discord.exe|1";
        assert_eq!(
            tray_command("tray.click", Some(&format!("right {icon}"))),
            Ok(ServiceCommand::TrayClick(icon.into(), TrayClick::Right))
        );
        assert_eq!(
            tray_command("tray.rule", Some("always {7A5B-1}")),
            Ok(ServiceCommand::TrayRule("{7A5B-1}".into(), TrayRule::Always))
        );
        assert_eq!(tray_command("tray.hover", Some("off x")), Ok(ServiceCommand::TrayHover("x".into(), false)));
        assert_eq!(tray_command("tray.windows", None), Ok(ServiceCommand::TrayMochi(false)));
        for (name, arg) in [
            ("tasks.move", Some("0 key")),
            ("tasks.move", Some("2")),
            ("tasks.number", Some("11")),
            ("tasks.launch", None),
            ("tray.click", Some("twice key")),
            ("tray.rule", Some("always")),
            ("tray.move", Some("first key")),
        ] {
            let parsed = if name.starts_with("tasks.") { tasks_command(name, arg) } else { tray_command(name, arg) };
            assert!(parsed.is_err(), "{name} {arg:?}");
        }
    }
}
