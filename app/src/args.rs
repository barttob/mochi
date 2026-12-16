//! Parses the mochi.exe command line into the role this process plays.

use std::fmt;

pub const USAGE: &str = "\
usage: mochi [ROLE] [OPTIONS]

roles:
  shell (default)    Blob at the top of the main screen; Win tapped alone opens and closes it
      --no-keys          leave the keyboard alone (the Blob opens by click only)
      --hide-taskbar     hide the Windows taskbar while running, with Bounce watching
      --cycle-ms N       open or close the Blob every N ms
      --exit-after-ms N  quit after N ms
  blob               shell without the keyboard hook (same options)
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShellOptions {
    pub keys: bool,
    pub hide_taskbar: bool,
    pub cycle_ms: Option<u32>,
    pub exit_after_ms: Option<u32>,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Shell(ShellOptions),
    Keys(KeysOptions),
    Taskbar(TaskbarCommand),
    CrashTest { runs: u32 },
    Previews(PreviewOptions),
    Elevated(ElevatedOptions),
    Bounce { watch: u32 },
    Dummy { index: u32 },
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
                "blob" => "blob",
                "keys" => "keys",
                "taskbar" => "taskbar",
                "crash-test" => "crash-test",
                "previews" => "previews",
                "elevated" => "elevated",
                "bounce" => "bounce",
                "dummy" => "dummy",
                "help" | "-h" | "--help" | "/?" => return Ok(Role::Help),
                _ => return Err(ArgError::UnknownRole(first)),
            }
        }
    };
    let mut o = Options { role, args };
    match role {
        "shell" | "blob" => {
            let mut opts = ShellOptions { keys: role == "shell", ..Default::default() };
            while let Some(option) = o.next() {
                match option.as_str() {
                    "--no-keys" => opts.keys = false,
                    "--hide-taskbar" => opts.hide_taskbar = true,
                    "--cycle-ms" => opts.cycle_ms = Some(o.number(&option)?),
                    "--exit-after-ms" => opts.exit_after_ms = Some(o.number(&option)?),
                    _ => return Err(o.unknown(option)),
                }
            }
            Ok(Role::Shell(opts))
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
    fn no_arguments_runs_the_shell_with_keys() {
        assert_eq!(parse_str(""), Ok(Role::Shell(ShellOptions { keys: true, ..Default::default() })));
    }

    #[test]
    fn options_without_a_role_belong_to_the_shell() {
        assert_eq!(
            parse_str("--hide-taskbar --exit-after-ms 500"),
            Ok(Role::Shell(ShellOptions { keys: true, hide_taskbar: true, cycle_ms: None, exit_after_ms: Some(500) }))
        );
    }

    #[test]
    fn blob_is_the_shell_without_keys() {
        assert_eq!(
            parse_str("blob --cycle-ms 800"),
            Ok(Role::Shell(ShellOptions { keys: false, cycle_ms: Some(800), ..Default::default() }))
        );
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
