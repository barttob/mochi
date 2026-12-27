//! The setup and uninstall windows: one question each, the work on a thread, then what happened.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};

use mochi_core::command::{Action, Invocation};
use mochi_fresh::install;
use mochi_glaze::{TextSize, Theme};
use mochi_ui::{Align, HitTarget, Laid, Mark, Measure, Node, Tone, layout};
use mochi_windows::window::{Modifiers, Waker};

use crate::kit::{App, Flow, VK_ESCAPE};

/// The widest a line of text may be, DIPs.
const LINE: f32 = 440.0;

/// Where installing or removing stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Ask,
    Working,
    Done,
    Failed(String),
}

fn heading(text: &str) -> Node {
    Node::row([
        Node::Mark { mark: Mark::Mochi, size: TextSize::Title },
        Node::text(text).size(TextSize::Title).heading().into(),
    ])
}

fn line(text: &str) -> Node {
    Node::text(text).max_width(LINE).into()
}

fn button(text: &str, name: &str, filled: bool) -> Node {
    Node::Button {
        content: Box::new(Node::text(text).into()),
        action: Action::command(name),
        label: text.into(),
        filled,
        on: None,
    }
}

/// A labelled pair of On and Off buttons, the current one filled.
fn switch(name: &str, on: bool) -> Node {
    let choice = |value: bool, text: &str| Node::Button {
        content: Box::new(Node::text(text).into()),
        action: Action::Command(Invocation::with_arg("switch", if value { "on" } else { "off" })),
        label: format!("{name}: {}", text.to_lowercase()),
        filled: on == value,
        on: Some(on == value),
    };
    Node::card(Node::Wrap {
        children: vec![
            Node::text(name).bold().into(),
            Node::segments(Node::row([choice(true, "On"), choice(false, "Off")])),
        ],
        gap: Some(12.0),
    })
}

fn column(children: Vec<Node>) -> Node {
    Node::Column { children, gap: Some(14.0), align: Align::Start }
}

fn failed(text: &str) -> Node {
    Node::text(text).tone(Tone::Warning).max_width(LINE).into()
}

/// Runs `work` on a thread named `name`, sending its result and waking the window.
fn spawn<T: Send + 'static>(
    name: &str,
    waker: Option<Waker>,
    tx: Sender<Result<T, String>>,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<(), String> {
    let Some(waker) = waker else { return Err("The window is not ready.".into()) };
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let _ = tx.send(work());
            waker.wake();
        })
        .map(drop)
        .map_err(|e| e.to_string())
}

pub(crate) struct Setup {
    /// Installing an update the user already chose: no questions, and the shell starts again at the end.
    update: bool,
    start_at_sign_in: bool,
    /// Where Mochi goes, or why that cannot be worked out.
    folder: Result<PathBuf, String>,
    step: Step,
    /// Why Pings cannot read notifications after this install: the identity package could not be registered.
    identity_failed: Option<String>,
    waker: Option<Waker>,
    tx: Sender<Result<install::Installed, String>>,
    rx: Receiver<Result<install::Installed, String>>,
}

impl Setup {
    pub fn new(update: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        // An update keeps the sign-in setting as it is; a first install starts at sign-in unless switched off.
        let start_at_sign_in = !update || install::start_at_sign_in();
        let folder = install::install_dir();
        Self { update, start_at_sign_in, folder, step: Step::Ask, identity_failed: None, waker: None, tx, rx }
    }

    fn install(&mut self) {
        let start = self.start_at_sign_in;
        self.step = match spawn("mochi-install", self.waker, self.tx.clone(), move || install::install(start)) {
            Ok(()) => Step::Working,
            Err(e) => Step::Failed(e),
        };
    }
}

impl App for Setup {
    fn body(&self, width: f32, theme: &Theme, measure: &dyn Measure) -> Laid {
        let working = if self.update { "Updating Mochi Shell…" } else { "Installing Mochi Shell…" };
        let node = column(match &self.step {
            Step::Ask => {
                let mut out = vec![heading("Install Mochi Shell")];
                match &self.folder {
                    Ok(folder) => out.push(line(&format!("Mochi goes to {}", folder.display()))),
                    Err(e) => out.push(failed(e)),
                }
                out.push(line("It installs for you alone and needs no administrator rights."));
                out.push(switch("Start Mochi when I sign in", self.start_at_sign_in));
                out.push(button("Install", "install", true));
                out
            }
            Step::Working => vec![heading(working), line("This takes a few seconds.")],
            Step::Done => {
                let mut out = vec![heading("Mochi Shell is installed")];
                if let Some(e) = &self.identity_failed {
                    out.push(failed(&format!("Pings cannot read notifications: {e}")));
                }
                out.push(Node::row([button("Start Mochi", "start", true), button("Close", "close", false)]));
                out
            }
            Step::Failed(e) => vec![
                heading("Mochi Shell could not be installed"),
                failed(e),
                Node::row([button("Try again", "install", true), button("Close", "close", false)]),
            ],
        });
        layout(&node, width, theme, measure)
    }

    fn started(&mut self, waker: Waker) {
        self.waker = Some(waker);
        if self.update {
            self.install();
        }
    }

    fn woke(&mut self) -> Flow {
        let Ok(result) = self.rx.try_recv() else { return Flow::Stay };
        self.step = match result {
            Ok(_) if self.update => match install::launch_shell() {
                Ok(()) => return Flow::Close,
                Err(e) => Step::Failed(e),
            },
            Ok(installed) => {
                self.identity_failed = installed.identity.err();
                Step::Done
            }
            Err(e) => Step::Failed(e),
        };
        Flow::Stay
    }

    fn key(&mut self, vk: u16, _: Modifiers, _: Option<&HitTarget>) -> Option<Flow> {
        (vk == VK_ESCAPE && self.step != Step::Working).then_some(Flow::Close)
    }

    fn act(&mut self, invocation: Invocation) -> Flow {
        match invocation.name.as_str() {
            "switch" => self.start_at_sign_in = invocation.arg.as_deref() == Some("on"),
            "install" if self.step != Step::Working => self.install(),
            "start" => match install::launch_shell() {
                Ok(()) => return Flow::Close,
                Err(e) => self.step = Step::Failed(e),
            },
            "close" => return Flow::Close,
            _ => {}
        }
        Flow::Stay
    }
}

pub(crate) struct Uninstall {
    keep_data: bool,
    step: Step,
    waker: Option<Waker>,
    tx: Sender<Result<(), String>>,
    rx: Receiver<Result<(), String>>,
}

impl Uninstall {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self { keep_data: true, step: Step::Ask, waker: None, tx, rx }
    }
}

impl App for Uninstall {
    fn body(&self, width: f32, theme: &Theme, measure: &dyn Measure) -> Laid {
        let node = column(match &self.step {
            Step::Ask => vec![
                heading("Uninstall Mochi Shell"),
                line("This removes Mochi from this PC and gives the taskbar back."),
                switch("Keep my settings, notes, pockets and pins", self.keep_data),
                button("Uninstall", "uninstall", true),
            ],
            Step::Working => vec![heading("Removing Mochi Shell…")],
            Step::Done => vec![heading("Mochi Shell is removed"), button("Close", "close", true)],
            Step::Failed(e) => vec![
                heading("Mochi Shell could not be removed"),
                failed(e),
                Node::row([button("Try again", "uninstall", true), button("Close", "close", false)]),
            ],
        });
        layout(&node, width, theme, measure)
    }

    fn started(&mut self, waker: Waker) {
        self.waker = Some(waker);
    }

    fn woke(&mut self) -> Flow {
        if let Ok(result) = self.rx.try_recv() {
            self.step = match result {
                Ok(()) => Step::Done,
                Err(e) => Step::Failed(e),
            };
        }
        Flow::Stay
    }

    fn key(&mut self, vk: u16, _: Modifiers, _: Option<&HitTarget>) -> Option<Flow> {
        (vk == VK_ESCAPE && self.step != Step::Working).then_some(Flow::Close)
    }

    fn act(&mut self, invocation: Invocation) -> Flow {
        match invocation.name.as_str() {
            "switch" => self.keep_data = invocation.arg.as_deref() == Some("on"),
            "uninstall" if self.step != Step::Working => {
                let keep = self.keep_data;
                self.step =
                    match spawn("mochi-uninstall", self.waker, self.tx.clone(), move || install::uninstall(keep)) {
                        Ok(()) => Step::Working,
                        Err(e) => Step::Failed(e),
                    };
            }
            "close" => return Flow::Close,
            _ => {}
        }
        Flow::Stay
    }
}

#[cfg(test)]
mod tests {
    use mochi_glaze::Theme;
    use mochi_ui::{Font, Measure};

    use super::*;
    use crate::kit::{PAD, lay_out};

    struct FixedMeasure;

    impl Measure for FixedMeasure {
        fn text(&self, text: &str, font: &Font) -> (f32, f32) {
            (text.chars().count() as f32 * font.size * 0.5, font.size * 1.3)
        }
    }

    fn fits(app: &dyn App, spec: &crate::kit::Spec, what: &str) {
        let (width, height) = (spec.min_width - 2.0 * PAD, spec.min_height - 2.0 * PAD);
        let (laid, _) = lay_out(app, width, height, &Theme::default(), &FixedMeasure);
        assert!(laid.width <= width && laid.height <= height, "{what}: {} × {}", laid.width, laid.height);
    }

    #[test]
    fn every_step_fits_the_window() {
        let long = "Cannot copy mochi.exe to C:\\Users\\someone\\AppData\\Local\\Programs\\MochiShell: access denied";
        let identity = "Windows did not register the package (0x800B0109): error 0x800B0109: The root certificate of \
                        the signature in the app package or bundle must be trusted.";
        for step in [Step::Ask, Step::Working, Step::Done, Step::Failed(long.into())] {
            let (tx, rx) = mpsc::channel();
            let folder = Ok(PathBuf::from(r"C:\Users\someone-with-a-long-name\AppData\Local\Programs\MochiShell"));
            let identity_failed = Some(identity.to_string());
            let setup = Setup {
                update: false,
                start_at_sign_in: true,
                folder,
                step: step.clone(),
                identity_failed,
                waker: None,
                tx,
                rx,
            };
            fits(&setup, &crate::SETUP, &format!("setup {step:?}"));
            let (tx, rx) = mpsc::channel();
            let uninstall = Uninstall { keep_data: true, step: step.clone(), waker: None, tx, rx };
            fits(&uninstall, &crate::UNINSTALL, &format!("uninstall {step:?}"));
        }
    }
}
