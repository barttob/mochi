//! Parses the mochi.exe command line into the role this process plays.

use std::fmt;

use mochi_core::command::Invocation;
use mochi_core::poke::{self, Request};

pub const USAGE: &str = "\
usage: mochi [ROLE] [OPTIONS]

roles:
  shell (default)    the Bars, the Blob and their Bits, as set in mochi.toml
      --config PATH      use this mochi.toml instead of %APPDATA%\\MochiShell\\mochi.toml
      --hide-taskbar     hide the Windows taskbar while running (default), with Bounce watching
      --show-taskbar     leave the Windows taskbar alone
      --exit-after-ms N  quit after N ms
  tune               the settings window
  install            install Mochi for this user (no administrator rights); also what
                     MochiShellSetup.exe does when started without arguments
      --update           install at once and start the shell again (after Tune's Install)
  uninstall          remove Mochi, keeping or removing the settings
  release keygen     maintainer: make the update signing key, print its public half
  release sign FILE  maintainer: sign an update manifest, writing FILE.sig
  release copy-key   maintainer: copy the private key, for GitHub's MOCHI_UPDATE_KEY secret
  identity           whether Mochi has package identity (Pings needs it to read
                     notifications) and where its identity package is registered
  identity register  register this build's signed identity package for this exe's folder
      --package FILE     register this signed .msix instead (e.g. signed with a test
                         certificate trusted on this PC); its publisher must be this build's
  identity remove    remove the identity package registered for this exe's folder
  identity pack FILE maintainer: write the unsigned identity package, for signing
  run COMMAND [ARG]  send a command to the running shell, e.g. `mochi run power.lock`
  open WHAT [TEXT]   open pop, blob, box, flip, spread, tune, config, or a Bit by its id;
                     TEXT is what Pop starts with, or the Blob's tab
  flavour [NAME]     list the flavours, or use one
  profile [NAME]     list the profiles, or hold one on whatever its conditions
      --auto             let the conditions choose again
  commands           list every command and every kind of Bit
                     these five take --json first, to answer in JSON for scripts
  claude-status      read Claude Code status-line JSON for the ai Bit; --passthrough forwards it unchanged
  render [BIT]       draw Bits with sample data into PNG files (all of them by default);
                     `render blob` draws the Blob's looks, `render puff` Puff's pop-ups,
                     `render pop` Pop's looks, `render flip` Flip's, `render box` Box's,
                     `render spread` Spread's, `render snap` Snap's zones,
                     `render tune` Tune's sections
      --open             draw the open look instead of the pill
      --side             draw the pill as on a Bar at the left or right
      --out DIR          where to write (default target\\render)
      --scale PERCENT    100, 150, 200 ... (default 100)
      --light            light colours instead of dark
  keys               print the shortcuts the keyboard hook catches
      --self-test        inject keys, stall the hook, and check that it recovers
      --stall-ms N       how long the self-test stalls the hook (default 2500)
      --seconds N        stop after N seconds
  taskbar status     print the taskbar state
  taskbar restore    put back a taskbar Mochi left hidden
  taskbar hold       hide the taskbar until Ctrl+C, with Bounce watching
      --panic-after-ms N crash on purpose after N ms
  crash-test         hide the taskbar, crash, check it comes back
      --runs N           number of crashes (default 20)
  previews           show live previews of other windows and measure their cost
      --count N          previews to show (default 10)
      --spawn N          open N dummy windows to preview first
      --seconds N        close after N seconds and report idle use
  elevated           list what fails against windows of elevated programs
      --watch-seconds N  also report the keys the hook sees, per window in front
      --activate         also try bringing each elevated window to the front
  bounce --watch PID internal: restore the taskbar when process PID ends
  dummy --index N    internal: a plain window for preview experiments
  help               show this text";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellOptions {
    pub config: Option<String>,
    pub hide_taskbar: bool,
    pub exit_after_ms: Option<u32>,
}

impl Default for ShellOptions {
    fn default() -> Self {
        Self { config: None, hide_taskbar: true, exit_after_ms: None }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderOptions {
    pub bit: Option<String>,
    pub open: bool,
    /// Closed looks as on a Bar at the side of the screen.
    pub side: bool,
    pub out: String,
    pub scale_percent: u32,
    pub light: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeysOptions {
    pub self_test: bool,
    pub stall_ms: u32,
    pub seconds: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskbarCommand {
    Status,
    Restore,
    Hold { panic_after_ms: Option<u32> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewOptions {
    pub count: u32,
    pub spawn: u32,
    pub seconds: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ElevatedOptions {
    pub watch_seconds: Option<u32>,
    pub activate: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReleaseCommand {
    Keygen,
    Sign(String),
    CopyKey,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdentityCommand {
    Status,
    /// The package file to register instead of the one this build carries.
    Register {
        package: Option<String>,
    },
    Remove,
    Pack(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Role {
    Shell(ShellOptions),
    Tune,
    Install {
        update: bool,
    },
    Uninstall,
    Release(ReleaseCommand),
    Identity(IdentityCommand),
    /// Ask the running shell.
    Ask {
        request: Request,
        json: bool,
    },
    Commands {
        json: bool,
    },
    ClaudeStatus {
        passthrough: bool,
    },
    Render(RenderOptions),
    Keys(KeysOptions),
    Taskbar(TaskbarCommand),
    CrashTest {
        runs: u32,
    },
    Previews(PreviewOptions),
    Elevated(ElevatedOptions),
    Bounce {
        watch: u32,
    },
    Dummy {
        index: u32,
    },
    /// Started by the shell, for `[spread] move_windows`.
    MoveWindow {
        window: isize,
        desktop: String,
    },
    /// Started by the shell for each Mod: makes its window station and starts its program.
    ModHost,
    Help,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArgError {
    UnknownRole(String),
    UnknownOption { role: &'static str, option: String },
    MissingValue(String),
    BadNumber { option: String, value: String },
    Missing(&'static str),
}

impl fmt::Display for ArgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownRole(role) => write!(f, "unknown role '{role}'"),
            Self::UnknownOption { role, option } => write!(f, "'{role}' has no option '{option}'"),
            Self::MissingValue(option) => write!(f, "{option} needs a value"),
            Self::BadNumber { option, value } => write!(f, "{option} needs a whole number, not '{value}'"),
            Self::Missing(what) => write!(f, "missing {what}"),
        }
    }
}

impl std::error::Error for ArgError {}

struct Options<I> {
    role: &'static str,
    args: I,
}

impl<I: Iterator<Item = String>> Options<I> {
    /// The next option name, if any.
    fn next(&mut self) -> Option<String> {
        self.args.next()
    }

    fn number(&mut self, option: &str) -> Result<u32, ArgError> {
        let value = self.args.next().ok_or_else(|| ArgError::MissingValue(option.into()))?;
        value.parse().map_err(|_| ArgError::BadNumber { option: option.into(), value })
    }

    fn text(&mut self, option: &str) -> Result<String, ArgError> {
        self.args.next().ok_or_else(|| ArgError::MissingValue(option.into()))
    }

    fn unknown(&self, option: String) -> ArgError {
        ArgError::UnknownOption { role: self.role, option }
    }
}

pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Role, ArgError> {
    let mut args = args.into_iter().peekable();
    let role = match args.peek().map(String::as_str) {
        None => "shell",
        Some(first) if first.starts_with("--") && first != "--help" => "shell",
        Some(_) => {
            let first = args.next().unwrap_or_default();
            match first.as_str() {
                "shell" => "shell",
                "tune" => "tune",
                "install" => "install",
                "uninstall" => "uninstall",
                "release" => "release",
                "identity" => "identity",
                "run" => "run",
                "open" => "open",
                "flavour" => "flavour",
                "profile" => "profile",
                "commands" => "commands",
                "claude-status" => "claude-status",
                "render" => "render",
                "keys" => "keys",
                "taskbar" => "taskbar",
                "crash-test" => "crash-test",
                "previews" => "previews",
                "elevated" => "elevated",
                "bounce" => "bounce",
                "dummy" => "dummy",
                "move-window" => "move-window",
                "mod-host" => "mod-host",
                "help" | "-h" | "--help" | "/?" => return Ok(Role::Help),
                _ => return Err(ArgError::UnknownRole(first)),
            }
        }
    };
    let mut o = Options { role, args };
    match role {
        "shell" => {
            let mut opts = ShellOptions::default();
            while let Some(option) = o.next() {
                match option.as_str() {
                    "--config" => opts.config = Some(o.text(&option)?),
                    "--hide-taskbar" => opts.hide_taskbar = true,
                    "--show-taskbar" => opts.hide_taskbar = false,
                    "--exit-after-ms" => opts.exit_after_ms = Some(o.number(&option)?),
                    _ => return Err(o.unknown(option)),
                }
            }
            Ok(Role::Shell(opts))
        }
        "tune" | "uninstall" => match o.next() {
            Some(option) => Err(o.unknown(option)),
            None if role == "tune" => Ok(Role::Tune),
            None => Ok(Role::Uninstall),
        },
        "install" => {
            let mut update = false;
            while let Some(option) = o.next() {
                match option.as_str() {
                    "--update" => update = true,
                    _ => return Err(o.unknown(option)),
                }
            }
            Ok(Role::Install { update })
        }
        "release" => match o.next().as_deref() {
            Some("keygen") => Ok(Role::Release(ReleaseCommand::Keygen)),
            Some("sign") => Ok(Role::Release(ReleaseCommand::Sign(o.text("sign")?))),
            Some("copy-key") => Ok(Role::Release(ReleaseCommand::CopyKey)),
            Some(other) => Err(o.unknown(other.to_string())),
            None => Err(ArgError::Missing("keygen, sign FILE, or copy-key")),
        },
        "identity" => {
            let command = match o.next().as_deref() {
                None => return Ok(Role::Identity(IdentityCommand::Status)),
                Some("register") => {
                    let mut package = None;
                    while let Some(option) = o.next() {
                        match option.as_str() {
                            "--package" => package = Some(o.text(&option)?),
                            _ => return Err(o.unknown(option)),
                        }
                    }
                    return Ok(Role::Identity(IdentityCommand::Register { package }));
                }
                Some("remove") => IdentityCommand::Remove,
                Some("pack") => IdentityCommand::Pack(o.text("pack")?),
                Some(other) => return Err(o.unknown(other.to_string())),
            };
            match o.next() {
                Some(option) => Err(o.unknown(option)),
                None => Ok(Role::Identity(command)),
            }
        }
        "run" => {
            // Only before the command: after it, everything is the command's argument.
            let json = o.args.next_if(|word| word == "--json").is_some();
            let words: Vec<String> = o.args.collect();
            if words.is_empty() {
                return Err(ArgError::Missing("a command, e.g. `mochi run power.lock`"));
            }
            Ok(Role::Ask { request: Request::Run(Invocation::parse(&words.join(" "))), json })
        }
        "open" => {
            let json = o.args.next_if(|word| word == "--json").is_some();
            let what = match o.next() {
                Some(option) if option.starts_with("--") => return Err(o.unknown(option)),
                Some(what) => what,
                None => {
                    return Err(ArgError::Missing("what to open: pop, blob, box, flip, spread, tune, config or a Bit"));
                }
            };
            let text = o.args.by_ref().collect::<Vec<_>>().join(" ");
            match poke::open(&what, (!text.is_empty()).then(|| text.clone())) {
                Some(invocation) => Ok(Role::Ask { request: Request::Run(invocation), json }),
                None => Err(o.unknown(text)),
            }
        }
        "flavour" | "profile" => {
            let (mut json, mut request) = (false, None);
            while let Some(option) = o.next() {
                match option.as_str() {
                    "--json" => json = true,
                    "--auto" if role == "profile" && request.is_none() => {
                        request = Some(Request::Run(Invocation::new("profile.auto")));
                    }
                    name if !name.starts_with("--") && request.is_none() => {
                        request = Some(Request::Run(Invocation::with_arg(format!("{role}.use"), name)));
                    }
                    _ => return Err(o.unknown(option)),
                }
            }
            let list = if role == "flavour" { Request::Flavours } else { Request::Profiles };
            Ok(Role::Ask { request: request.unwrap_or(list), json })
        }
        "claude-status" => {
            let passthrough = match o.next() {
                Some(option) if option == "--passthrough" => true,
                Some(option) => return Err(o.unknown(option)),
                None => false,
            };
            if let Some(option) = o.next() {
                return Err(o.unknown(option));
            }
            Ok(Role::ClaudeStatus { passthrough })
        }
        "commands" => {
            let json = o.args.next_if(|word| word == "--json").is_some();
            match o.next() {
                Some(option) => Err(o.unknown(option)),
                None => Ok(Role::Commands { json }),
            }
        }
        "render" => {
            let mut opts = RenderOptions {
                bit: None,
                open: false,
                side: false,
                out: "target\\render".into(),
                scale_percent: 100,
                light: false,
            };
            while let Some(option) = o.next() {
                match option.as_str() {
                    "--open" => opts.open = true,
                    "--side" => opts.side = true,
                    "--light" => opts.light = true,
                    "--out" => opts.out = o.text(&option)?,
                    "--scale" => opts.scale_percent = o.number(&option)?,
                    bit if !bit.starts_with("--") && opts.bit.is_none() => opts.bit = Some(option),
                    _ => return Err(o.unknown(option)),
                }
            }
            Ok(Role::Render(opts))
        }
        "keys" => {
            // Longer than the 1000 ms ceiling Windows puts on LowLevelHooksTimeout.
            let mut opts = KeysOptions { self_test: false, stall_ms: 2_500, seconds: None };
            while let Some(option) = o.next() {
                match option.as_str() {
                    "--self-test" => opts.self_test = true,
                    "--stall-ms" => opts.stall_ms = o.number(&option)?,
                    "--seconds" => opts.seconds = Some(o.number(&option)?),
                    _ => return Err(o.unknown(option)),
                }
            }
            Ok(Role::Keys(opts))
        }
        "taskbar" => {
            let command = match o.next().as_deref() {
                Some("status") => TaskbarCommand::Status,
                Some("restore") => TaskbarCommand::Restore,
                Some("hold") => {
                    let mut panic_after_ms = None;
                    while let Some(option) = o.next() {
                        match option.as_str() {
                            "--panic-after-ms" => panic_after_ms = Some(o.number(&option)?),
                            _ => return Err(o.unknown(option)),
                        }
                    }
                    return Ok(Role::Taskbar(TaskbarCommand::Hold { panic_after_ms }));
                }
                Some(other) => return Err(ArgError::UnknownRole(format!("taskbar {other}"))),
                None => return Err(ArgError::Missing("taskbar command: status, restore or hold")),
            };
            match o.next() {
                Some(option) => Err(o.unknown(option)),
                None => Ok(Role::Taskbar(command)),
            }
        }
        "crash-test" => {
            let mut runs = 20;
            while let Some(option) = o.next() {
                match option.as_str() {
                    "--runs" => runs = o.number(&option)?,
                    _ => return Err(o.unknown(option)),
                }
            }
            Ok(Role::CrashTest { runs })
        }
        "previews" => {
            let mut opts = PreviewOptions { count: 10, spawn: 0, seconds: None };
            while let Some(option) = o.next() {
                match option.as_str() {
                    "--count" => opts.count = o.number(&option)?,
                    "--spawn" => opts.spawn = o.number(&option)?,
                    "--seconds" => opts.seconds = Some(o.number(&option)?),
                    _ => return Err(o.unknown(option)),
                }
            }
            Ok(Role::Previews(opts))
        }
        "elevated" => {
            let mut opts = ElevatedOptions::default();
            while let Some(option) = o.next() {
                match option.as_str() {
                    "--watch-seconds" => opts.watch_seconds = Some(o.number(&option)?),
                    "--activate" => opts.activate = true,
                    _ => return Err(o.unknown(option)),
                }
            }
            Ok(Role::Elevated(opts))
        }
        "bounce" => {
            let mut watch = None;
            while let Some(option) = o.next() {
                match option.as_str() {
                    "--watch" => watch = Some(o.number(&option)?),
                    _ => return Err(o.unknown(option)),
                }
            }
            Ok(Role::Bounce { watch: watch.ok_or(ArgError::Missing("--watch PID"))? })
        }
        "dummy" => {
            let mut index = 0;
            while let Some(option) = o.next() {
                match option.as_str() {
                    "--index" => index = o.number(&option)?,
                    _ => return Err(o.unknown(option)),
                }
            }
            Ok(Role::Dummy { index })
        }
        "move-window" => {
            let value = o.text("move-window")?;
            let window = value.parse().map_err(|_| ArgError::BadNumber { option: "move-window".into(), value })?;
            let desktop = o.next().ok_or(ArgError::Missing("a desktop's id"))?;
            Ok(Role::MoveWindow { window, desktop })
        }
        "mod-host" => match o.next() {
            Some(option) => Err(o.unknown(option)),
            None => Ok(Role::ModHost),
        },
        _ => unreachable!("every role name above is handled"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_str(line: &str) -> Result<Role, ArgError> {
        parse(line.split_whitespace().map(String::from))
    }

    #[test]
    fn no_arguments_runs_the_shell() {
        assert_eq!(parse_str(""), Ok(Role::Shell(ShellOptions::default())));
    }

    #[test]
    fn move_window_names_a_window_and_a_desktop() {
        assert_eq!(parse_str("mod-host"), Ok(Role::ModHost));
        assert_eq!(parse_str("move-window 42 AB"), Ok(Role::MoveWindow { window: 42, desktop: "AB".into() }));
        assert!(parse_str("move-window 42").is_err() && parse_str("move-window x AB").is_err());
    }

    #[test]
    fn tune_and_fresh_roles() {
        assert_eq!(parse_str("tune"), Ok(Role::Tune));
        assert_eq!(parse_str("install"), Ok(Role::Install { update: false }));
        assert_eq!(parse_str("install --update"), Ok(Role::Install { update: true }));
        assert_eq!(parse_str("uninstall"), Ok(Role::Uninstall));
        assert_eq!(parse_str("release keygen"), Ok(Role::Release(ReleaseCommand::Keygen)));
        assert_eq!(parse_str("release copy-key"), Ok(Role::Release(ReleaseCommand::CopyKey)));
        assert_eq!(parse_str("release sign m.txt"), Ok(Role::Release(ReleaseCommand::Sign("m.txt".into()))));
        assert!(parse_str("release").is_err());
        assert!(parse_str("release sign").is_err());
        assert!(parse_str("tune --x").is_err());
    }

    #[test]
    fn identity_commands() {
        assert_eq!(parse_str("identity"), Ok(Role::Identity(IdentityCommand::Status)));
        assert_eq!(parse_str("identity register"), Ok(Role::Identity(IdentityCommand::Register { package: None })));
        assert_eq!(
            parse_str("identity register --package signed.msix"),
            Ok(Role::Identity(IdentityCommand::Register { package: Some("signed.msix".into()) }))
        );
        assert_eq!(parse_str("identity register --package"), Err(ArgError::MissingValue("--package".into())));
        assert_eq!(parse_str("identity remove"), Ok(Role::Identity(IdentityCommand::Remove)));
        assert_eq!(parse_str("identity pack out.msix"), Ok(Role::Identity(IdentityCommand::Pack("out.msix".into()))));
        assert_eq!(parse_str("identity pack"), Err(ArgError::MissingValue("pack".into())));
        assert_eq!(
            parse_str("identity register --unsigned"),
            Err(ArgError::UnknownOption { role: "identity", option: "--unsigned".into() })
        );
        assert!(matches!(parse_str("identity remove now"), Err(ArgError::UnknownOption { .. })));
        assert!(matches!(parse_str("identity grant"), Err(ArgError::UnknownOption { .. })));
    }

    #[test]
    fn shell_hides_the_taskbar_unless_overridden() {
        for args in ["", "shell", "--hide-taskbar", "shell --show-taskbar --hide-taskbar"] {
            assert!(matches!(parse_str(args), Ok(Role::Shell(ShellOptions { hide_taskbar: true, .. }))));
        }
        for args in ["--show-taskbar", "shell --hide-taskbar --show-taskbar"] {
            assert!(matches!(parse_str(args), Ok(Role::Shell(ShellOptions { hide_taskbar: false, .. }))));
        }
    }

    #[test]
    fn options_without_a_role_belong_to_the_shell() {
        assert_eq!(
            parse_str("--config my.toml --exit-after-ms 500"),
            Ok(Role::Shell(ShellOptions {
                config: Some("my.toml".into()),
                hide_taskbar: true,
                exit_after_ms: Some(500)
            }))
        );
    }

    #[test]
    fn run_takes_the_rest_of_the_line() {
        let seek = Request::Run(Invocation::with_arg("media.seek", "0.5"));
        assert_eq!(parse_str("run media.seek 0.5"), Ok(Role::Ask { request: seek.clone(), json: false }));
        assert_eq!(parse_str("run --json media.seek 0.5"), Ok(Role::Ask { request: seek, json: true }));
        let peek = Request::Run(Invocation::with_arg("blob.peek", "use --json"));
        assert_eq!(parse_str("run blob.peek use --json"), Ok(Role::Ask { request: peek, json: false }));
        for line in ["run", "run --json", "open", "open --json"] {
            assert!(matches!(parse_str(line), Err(ArgError::Missing(_))), "{line}");
        }
    }

    #[test]
    fn open_flavour_and_profile_become_requests() {
        let run = |name: &str, arg: Option<&str>| {
            Request::Run(Invocation { name: name.into(), arg: arg.map(str::to_string) })
        };
        for (line, request, json) in [
            ("open pop", run("pop.open", None), false),
            ("open --json blob calendar", run("blob.open", Some("calendar")), true),
            ("open clock", run("bit.clock.open", None), false),
            ("flavour", Request::Flavours, false),
            ("flavour --json", Request::Flavours, true),
            ("flavour kuro --json", run("flavour.use", Some("kuro")), true),
            ("profile", Request::Profiles, false),
            ("profile auto", run("profile.use", Some("auto")), false),
            ("profile --auto", run("profile.auto", None), false),
        ] {
            assert_eq!(parse_str(line), Ok(Role::Ask { request, json }), "{line}");
        }
        for line in ["open clock now", "open --x", "flavour --auto", "flavour a b", "profile a --auto", "commands x"] {
            assert!(matches!(parse_str(line), Err(ArgError::UnknownOption { .. })), "{line}");
        }
        assert_eq!(parse_str("commands --json"), Ok(Role::Commands { json: true }));
    }

    #[test]
    fn render_options() {
        assert_eq!(
            parse_str("render clock --open --side --scale 150 --out shots"),
            Ok(Role::Render(RenderOptions {
                bit: Some("clock".into()),
                open: true,
                side: true,
                out: "shots".into(),
                scale_percent: 150,
                light: false
            }))
        );
        assert!(matches!(parse_str("render clock media"), Err(ArgError::UnknownOption { .. })));
    }

    #[test]
    fn taskbar_commands() {
        assert_eq!(parse_str("taskbar status"), Ok(Role::Taskbar(TaskbarCommand::Status)));
        assert_eq!(
            parse_str("taskbar hold --panic-after-ms 300"),
            Ok(Role::Taskbar(TaskbarCommand::Hold { panic_after_ms: Some(300) }))
        );
        assert_eq!(parse_str("taskbar"), Err(ArgError::Missing("taskbar command: status, restore or hold")));
        assert!(matches!(parse_str("taskbar status --x"), Err(ArgError::UnknownOption { .. })));
    }

    #[test]
    fn defaults_and_numbers() {
        assert_eq!(parse_str("crash-test"), Ok(Role::CrashTest { runs: 20 }));
        assert_eq!(
            parse_str("previews --spawn 10 --seconds 5"),
            Ok(Role::Previews(PreviewOptions { count: 10, spawn: 10, seconds: Some(5) }))
        );
        assert_eq!(parse_str("bounce --watch 1234"), Ok(Role::Bounce { watch: 1234 }));
    }

    #[test]
    fn errors_name_the_problem() {
        assert_eq!(parse_str("launch"), Err(ArgError::UnknownRole("launch".into())));
        assert_eq!(parse_str("crash-test --runs"), Err(ArgError::MissingValue("--runs".into())));
        assert_eq!(
            parse_str("crash-test --runs many"),
            Err(ArgError::BadNumber { option: "--runs".into(), value: "many".into() })
        );
        assert_eq!(parse_str("keys --fast"), Err(ArgError::UnknownOption { role: "keys", option: "--fast".into() }));
        assert_eq!(parse_str("bounce"), Err(ArgError::Missing("--watch PID")));
    }

    #[test]
    fn help_spellings() {
        for line in ["help", "--help", "-h", "/?"] {
            assert_eq!(parse_str(line), Ok(Role::Help), "{line}");
        }
    }
}
