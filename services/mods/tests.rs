//! Runs real programs inside the fence (this test program, in the part of a Mod) and checks what the shell sees of them.

use std::io::{BufRead, Write};
use std::sync::mpsc::{self, RecvTimeoutError};

use mochi_core::json::{self, Json};
use mochi_core::mods::{Approvals, Element, Value};

use super::*;

/// Not a test: what the service runs to make a Mod's window station. Does nothing in an ordinary run.
#[test]
fn helper() {
    if std::env::var_os("MOCHI_FENCE").is_some() {
        fence::host().unwrap();
    }
}

/// Not a test: a Mod, which behaves as its last argument says. Does nothing in an ordinary run.
#[test]
fn stand_in() {
    let args: Vec<String> = std::env::args().collect();
    let Some(at) = args.iter().position(|arg| arg == "as-a-mod") else { return };
    let how = args[at + 1].as_str();
    // The test harness has written half a line already.
    let say = |line: &str| {
        let mut out = std::io::stdout().lock();
        writeln!(out, "{line}").unwrap();
        out.flush().unwrap();
    };
    let look = |text: &str| say(&format!(r#"{{"type":"look","closed":{}}}"#, json::string(text)));
    say("");
    // In one piece: `eprintln!` writes several, and Mochi's own notes in the log may come between them.
    std::io::stderr().write_all(format!("a note from {how}\n").as_bytes()).unwrap();
    if how == "never ready" {
        std::thread::sleep(Duration::from_secs(60));
    }
    if how == "early" {
        look("too early");
    }
    let mut data = PathBuf::new();
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let message = json::parse(&line).unwrap();
        let of = |key: &str| message.get(key).and_then(Json::as_str).unwrap_or_default().to_string();
        match of("type").as_str() {
            "hello" => {
                data = PathBuf::from(of("data"));
                say(r#"{"type":"ready","protocol":1}"#);
                let count = std::fs::read_to_string(data.join("count")).ok().and_then(|n| n.parse().ok());
                let count: u32 = count.unwrap_or(0) + 1;
                std::fs::write(data.join("count"), count.to_string()).unwrap();
                match how {
                    "memory" => {
                        let mut kept = Vec::new();
                        loop {
                            kept.push(vec![1u8; 1 << 20]);
                        }
                    }
                    "long line" => say(&"x".repeat(300 * 1024)),
                    "ends" => std::process::exit(3),
                    "peeks" => (0..8).for_each(|n| say(&format!(r#"{{"type":"peek","look":"{n}"}}"#))),
                    "flood" => (0..5000).for_each(|n| look(&n.to_string())),
                    _ => look(&format!("start {count} {}", message.get("options").unwrap())),
                }
                say(concat!(
                    r#"{"type":"look","open":{"type":"row","children":[{"type":"button","id":"a.b","content":"B"},"#,
                    r#"{"type":"input","id":"i","width":90,"label":"I","value":""}]}}"#
                ));
            }
            "ping" if how != "hangs" => {
                say(&format!(r#"{{"type":"pong","n":{}}}"#, message.get("n").unwrap()));
            }
            "ping" => {}
            "stop" => {
                std::fs::write(data.join("stopped"), "").unwrap();
                match how {
                    "will not stop" => std::thread::sleep(Duration::from_secs(60)),
                    _ => std::process::exit(0),
                }
            }
            "press" if how == "copies" => {
                say(r#"{"type":"run","command":"text.copy","argument":"x","request":9}"#);
                say(r#"{"type":"run","command":"shell.launch","argument":"cmd","request":10}"#);
            }
            // The test harness's own lines are not JSON, which Mochi says each time.
            "error" if how != "early" || line.contains("not a JSON") => {}
            _ => look(&line),
        }
    }
}

struct Stage {
    setup: Setup,
    name: String,
    folder: PathBuf,
}

impl Stage {
    /// A Mod called `name` that behaves as `how`.
    fn new(name: &str, how: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("mochi-mods-{name}-{}", std::process::id()));
        let name = format!("test-{name}-{}", std::process::id());
        let own = folder.join("mods").join(&name);
        std::fs::create_dir_all(&own).unwrap();
        std::fs::create_dir_all(folder.join("state")).unwrap();
        std::fs::copy(std::env::current_exe().unwrap(), own.join("mod.exe")).unwrap();
        let setup = Setup {
            mods: folder.join("mods"),
            state: folder.join("state"),
            helper: Helper {
                exe: std::env::current_exe().unwrap(),
                args: ["mods::tests::helper", "--exact"].map(String::from).into(),
            },
            limits: Limits {
                ready: Duration::from_secs(4),
                ping_every: Duration::from_secs(60),
                pong: Duration::from_millis(700),
                stop: Duration::from_millis(700),
                pauses: [Duration::from_millis(20); 3],
            },
        };
        let stage = Self { setup, name, folder };
        stage.write(how, "");
        stage.agree();
        stage
    }

    fn write(&self, how: &str, more: &str) {
        let text = format!(
            "protocol = 1\ntitle = \"Stand-in\"\nprogram = \"mod.exe\"\nargs = [\"mods::tests::stand_in\", \"--exact\", \
             \"--nocapture\", \"--test-threads=1\", \"as-a-mod\", \"{how}\"]\n{more}\n[permissions]\ncommands = [\"text.copy\"]\n"
        );
        std::fs::write(self.setup.mods.join(&self.name).join("mod.toml"), text).unwrap();
    }

    fn agree(&self) {
        let mut approvals = Approvals::default();
        approvals.allow(&self.name, &files::manifest(&self.setup.mods, &self.name).unwrap().terms);
        std::fs::write(files::approvals(&self.setup.state), approvals.to_text()).unwrap();
    }

    fn start(&self) -> (Mod, Seen) {
        let (tx, rx) = mpsc::channel();
        let service = start_with(
            self.setup.clone(),
            self.name.clone(),
            self.name.clone(),
            "{\"a\":1}".into(),
            Sink::detached(tx),
        );
        (service, Seen(rx))
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.setup.state.join("mods").join(format!("{}.log", self.name))).unwrap()
    }

    /// Whether a file is in the Mod's data folder.
    fn kept(&self, file: &str) -> bool {
        let packages = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Packages");
        packages.join(files::container(&self.name).to_lowercase()).join("AC").join(file).exists()
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        // The service is not joined, and has its files open until it ends.
        drop(Turn::queue(&self.name).wait());
        let _ = fence::forget(&files::container(&self.name));
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

struct Seen(mpsc::Receiver<Event>);

impl Seen {
    /// The first event `pick` takes.
    fn next<T>(&self, what: &str, mut pick: impl FnMut(Event) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            match self.0.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(event) => {
                    if let Some(found) = pick(event) {
                        return found;
                    }
                }
                Err(error) => panic!("no {what}: {error}"),
            }
        }
    }

    fn state(&self, what: &str, mut fits: impl FnMut(&State) -> bool) -> State {
        self.next(what, |event| match event {
            Event::Mod(state) if fits(&state) => Some(state),
            _ => None,
        })
    }

    /// Waits for a closed look whose text holds `text`.
    fn closed(&self, text: &str) -> State {
        self.state(text, |state| closed(state).contains(text))
    }
}

fn closed(state: &State) -> String {
    match &state.looks.closed {
        Some(Element::Text { text, .. }) => text.clone(),
        _ => String::new(),
    }
}

fn act(service: &Mod, input: Input) {
    service.command(ServiceCommand::Mod(input));
}

#[test]
fn shows_a_mod_and_passes_on_what_the_user_does() {
    let stage = Stage::new("talks", "talks");
    let (service, seen) = stage.start();
    // Looks sent close together may show as one.
    let state = seen.state("both looks", |state| state.looks.open.is_some());
    assert_eq!(closed(&state), "start 1 {\"a\":1}");
    assert_eq!((state.title.as_str(), &state.status), ("Stand-in", &Status::Running));
    assert_eq!(state.controls["i"].value, Value::Text(String::new()));

    act(&service, Input::Opened(true));
    seen.closed("opened");
    act(&service, Input::Press("a.b".into()));
    seen.closed(r#""id":"a.b""#);
    act(&service, Input::Set("i".into(), "hé".into()));
    let state = seen.closed(r#"{"type":"set","id":"i","value":"hé"}"#);
    assert_eq!(state.controls["i"].value, Value::Text("hé".into()), "the look did not undo it");
    act(&service, Input::Submit("i".into(), "hé".into()));
    // Emptying the field after Enter is Mochi's doing; the Mod hears only of the Enter.
    act(&service, Input::Set("i".into(), String::new()));
    act(&service, Input::Command("sync".into(), Some("now".into())));
    let state = seen.state("the command", |state| {
        assert!(!closed(state).contains(r#""value":"""#), "{}", closed(state));
        closed(state).contains("sync")
    });
    assert_eq!(state.controls["i"].value, Value::Text(String::new()));
    let report = files::reports_in(&stage.setup.state).remove(0);
    assert_eq!((report.status.as_str(), report.memory.is_some()), ("running", true));

    drop(service);
    drop(Turn::queue(&stage.name).wait());
    assert!(stage.kept("stopped"), "it was asked to save and end");
    assert!(stage.log().contains("a note from talks"), "{}", stage.log());
    assert!(files::reports_in(&stage.setup.state).is_empty());
    // What it kept is there the next time.
    let (_service, seen) = stage.start();
    seen.closed("start 2");
}

#[test]
fn runs_only_what_the_user_agreed_to() {
    let stage = Stage::new("agree", "talks");
    std::fs::remove_file(files::approvals(&stage.setup.state)).unwrap();
    let (_service, seen) = stage.start();
    seen.state("a wait for permission", |state| state.status == Status::Waiting);
    assert!(!stage.kept("count"), "nothing of it ran");
    stage.agree();
    seen.closed("start 1");
    // It asks for more: stopped until the user agrees again.
    stage.write("talks", "memory = 100");
    seen.state("a new question", |state| state.status == Status::Waiting);
    stage.agree();
    seen.closed("start 2");
    std::fs::write(files::approvals(&stage.setup.state), "").unwrap();
    seen.state("an end", |state| state.status == Status::Waiting && state.looks.closed.is_none());
    std::fs::remove_file(stage.setup.mods.join(&stage.name).join("mod.toml")).unwrap();
}

#[test]
fn says_what_a_mod_lacks_as_its_files_change() {
    let stage = Stage::new("comes", "talks");
    std::fs::remove_file(files::approvals(&stage.setup.state)).unwrap();
    let (own, away) = (stage.setup.mods.join(&stage.name), stage.folder.join("away"));
    std::fs::rename(&own, &away).unwrap();
    let (_service, seen) = stage.start();
    let missing =
        |why: &'static str| move |state: &State| matches!(&state.status, Status::Missing(w) if w.contains(why));
    seen.state("no Mod", missing("There is no Mod"));
    // Moved in whole, which changes no file inside it.
    std::fs::rename(&away, &own).unwrap();
    let state = seen.state("a question", |state| state.status == Status::Waiting);
    assert_eq!(state.title, "Stand-in");
    std::fs::write(own.join("mod.toml"), "protocol = 1\ntitle = \"Stand-in\"\n").unwrap();
    seen.state("what is wrong with it", missing("program"));
    std::fs::remove_file(own.join("mod.toml")).unwrap();
    seen.state("no Mod again", missing("There is no Mod"));
    stage.write("talks", "");
    seen.state("a question again", |state| state.status == Status::Waiting);
    assert!(!stage.kept("count"), "nothing of it ran");
    stage.agree();
    seen.closed("start 1");
}

/// Breaks four times, then stays off until the user starts it.
fn breaks(name: &str, how: &str, why: &str, poke: bool) {
    let stage = Stage::new(name, how);
    let (service, seen) = stage.start();
    for time in 1..=4 {
        if poke {
            seen.closed("start");
            act(&service, Input::Press("a.b".into()));
        }
        let state = seen.state(why, |state| matches!(state.status, Status::Again(_) | Status::Off(_)));
        assert!(state.status.parts().1.contains(why), "{:?}", state.status);
        assert_eq!(matches!(state.status, Status::Off(_)), time == 4, "time {time}");
        assert!(state.looks.closed.is_none());
    }
    assert_eq!(seen.0.recv_timeout(Duration::from_millis(300)), Err(RecvTimeoutError::Timeout), "it stays off");
    assert!(stage.log().contains(why), "{}", stage.log());
    act(&service, Input::Start);
    seen.state("a new start", |state| state.status == Status::Starting);
}

#[test]
fn stops_a_mod_that_hangs() {
    breaks("hangs", "hangs", "did not answer", true);
}

#[test]
fn stops_a_mod_that_needs_too_much_memory() {
    breaks("memory", "memory", "more than its 64 MB", false);
}

#[test]
fn stops_a_mod_that_never_gets_ready_or_ends() {
    breaks("ends", "ends", "with code 3", false);
    breaks("line", "long line", "longer than 256 KB", false);
    let mut stage = Stage::new("slow", "never ready");
    stage.setup.limits.ready = Duration::from_millis(500);
    let (_service, seen) = stage.start();
    let state = seen.state("an end", |state| matches!(state.status, Status::Again(_)));
    assert!(state.status.parts().1.contains("did not get ready"));
}

#[test]
fn ends_a_mod_that_will_not_stop() {
    let stage = Stage::new("stays", "will not stop");
    let (service, seen) = stage.start();
    seen.closed("start");
    let before = Instant::now();
    drop(service);
    assert!(before.elapsed() < Duration::from_millis(100), "the interface thread does not wait");
    settle();
    drop(Turn::queue(&stage.name).wait());
    assert!(stage.log().contains("ended for it"), "{}", stage.log());
}

#[test]
fn asks_the_shell_to_run_only_allowed_commands() {
    let stage = Stage::new("copies", "copies");
    let (service, seen) = stage.start();
    seen.closed("start");
    act(&service, Input::Press("a.b".into()));
    let (request, answer) = seen.next("a command", |event| match event {
        Event::Poke(request, answer) => Some((request, answer)),
        _ => None,
    });
    assert_eq!(request.to_string(), "run text.copy x");
    answer.send(Err("no".into()));
    let mut told = String::new();
    seen.state("both answers", |state| {
        told.push_str(&closed(state));
        told.contains(r#"{"type":"result","request":9,"error":"no"}"#)
    });
    assert!(stage.log().contains("no permission for \"shell.launch\""), "{}", stage.log());
}

#[test]
fn holds_back_what_comes_too_fast() {
    let stage = Stage::new("peeks", "peeks");
    let (_service, seen) = stage.start();
    let mut peeks = 0;
    seen.next("the look after the peeks", |event| match event {
        Event::ModPeek { .. } => {
            peeks += 1;
            None
        }
        Event::Mod(state) => state.looks.open.is_some().then_some(()),
        _ => None,
    });
    assert_eq!(peeks, 6);

    let stage = Stage::new("flood", "flood");
    let (_service, seen) = stage.start();
    let mut shown = 0;
    let start = Instant::now();
    seen.state("the last look", |state| {
        shown += 1;
        closed(state) == "4999"
    });
    assert!(shown <= 4 + start.elapsed().as_millis() / 100, "{shown} looks in {:?}", start.elapsed());
}

#[test]
fn says_what_is_wrong_with_a_message_and_goes_on() {
    let stage = Stage::new("early", "early");
    let (_service, seen) = stage.start();
    // It is told that a look came before `ready`, and shows what it was told.
    seen.closed("ready comes first");
}
