//! Poke: what other processes ask of the running shell (`mochi run`, `open`, `flavour`, `profile`), and its answers
//! as one line on the pipe, as text and as JSON.
//!
//! A request is a line: `run <command>`, `flavours` or `profiles`. An answer is `ok`, `ok {fields}` or
//! `error: <reason>`; an installer may talk to an older shell, so `run` and those three forms must stay.

use std::fmt::{self, Write as _};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use crate::command::{Invocation, is_command};
use crate::flavour::{BUILT_IN, Flavour};
use crate::json::{self, Json};
use crate::profile::Profile;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Run(Invocation),
    /// The flavours there are, and which is in use.
    Flavours,
    /// The profiles in mochi.toml, and which apply.
    Profiles,
}

impl Request {
    /// Reads a request line, or says what is wrong with it.
    pub fn parse(line: &str) -> Result<Self, String> {
        match line.trim() {
            "flavours" => return Ok(Self::Flavours),
            "profiles" => return Ok(Self::Profiles),
            _ => {}
        }
        let text = line.strip_prefix("run ").map(str::trim).filter(|text| !text.is_empty());
        let request = Self::Run(Invocation::parse(text.ok_or("expected `run <command>`, `flavours` or `profiles`")?));
        request.check()?;
        Ok(request)
    }

    /// Whether Mochi knows the command asked for.
    pub fn check(&self) -> Result<(), String> {
        match self {
            Self::Run(invocation) if !is_command(&invocation.name) => {
                Err(format!("`{}` is not a command; `mochi commands` lists them", invocation.name))
            }
            _ => Ok(()),
        }
    }
}

/// The request's line on the pipe.
impl fmt::Display for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Run(invocation) => write!(f, "run {invocation}"),
            Self::Flavours => f.write_str("flavours"),
            Self::Profiles => f.write_str("profiles"),
        }
    }
}

/// The fields of an answer's JSON object; none for a command that only had to be done.
pub type Fields = Vec<(String, Json)>;

/// What came of a request, or why it failed.
pub type Reply = Result<Fields, String>;

/// Where the interface thread sends the reply to a request. Dropped unused, it tells the asker nobody will answer.
#[derive(Clone, Debug)]
pub struct Answer(Arc<Sender<Reply>>);

impl Answer {
    pub fn channel() -> (Self, Receiver<Reply>) {
        let (tx, rx) = mpsc::channel();
        (Self(Arc::new(tx)), rx)
    }

    pub fn send(&self, reply: Reply) {
        // The asker may have stopped waiting.
        let _ = self.0.send(reply);
    }
}

/// Equal when they answer the same request.
impl PartialEq for Answer {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// The command that opens `what`: one of Mochi's parts, else the Bit with that id. None when `text` is given and
/// `what` takes none.
pub fn open(what: &str, text: Option<String>) -> Option<Invocation> {
    let (name, takes_text) = match what {
        "pop" | "blob" => (format!("{what}.open"), true),
        "box" | "flip" | "spread" | "tune" | "config" => (format!("{what}.open"), false),
        bit => (format!("bit.{bit}.open"), false),
    };
    (takes_text || text.is_none()).then_some(Invocation { name, arg: text })
}

/// The answer as a line for the pipe.
pub fn reply_line(reply: &Reply) -> String {
    match reply {
        Ok(fields) if fields.is_empty() => "ok".into(),
        Ok(fields) => format!("ok {}", Json::Object(fields.clone())),
        Err(reason) => format!("error: {reason}"),
    }
}

/// Reads an answer's line.
pub fn read_reply(line: &str) -> Reply {
    if let Some(reason) = line.strip_prefix("error: ") {
        return Err(reason.into());
    }
    match line.strip_prefix("ok").map(str::trim) {
        Some("") => Ok(Vec::new()),
        Some(fields) if let Some(Json::Object(fields)) = json::parse(fields) => Ok(fields),
        _ => Err("Mochi gave an answer this version cannot read".into()),
    }
}

/// The answer as JSON for scripts: `{"ok":true, …}` or `{"ok":false,"error":"…"}`.
pub fn reply_json(reply: &Reply) -> Json {
    let ok = ("ok".to_string(), Json::Bool(reply.is_ok()));
    Json::Object(match reply {
        Ok(fields) => std::iter::once(ok).chain(fields.iter().cloned()).collect(),
        Err(reason) => vec![ok, ("error".into(), text(reason))],
    })
}

/// Answers `Request::Flavours`; `current` is the one in use.
pub fn flavours(flavours: &[Flavour], current: &str) -> Fields {
    let entry = |flavour: &Flavour| {
        object([
            ("name", text(&flavour.name)),
            ("description", text(&flavour.description)),
            ("built_in", Json::Bool(BUILT_IN.contains(&flavour.name.as_str()))),
            ("active", Json::Bool(flavour.name == current)),
        ])
    };
    vec![("flavours".into(), Json::Array(flavours.iter().map(entry).collect()))]
}

/// Answers `Request::Profiles`: `active` names those that apply, `held` the one chosen by `profile.use`.
pub fn profiles(profiles: &[Profile], active: &[String], held: Option<&str>) -> Fields {
    let entry = |profile: &Profile| {
        object([
            ("name", text(&profile.name)),
            ("when", text(&profile.summary())),
            ("active", Json::Bool(active.contains(&profile.name))),
        ])
    };
    vec![
        ("held".into(), held.map_or(Json::Null, text)),
        ("profiles".into(), Json::Array(profiles.iter().map(entry).collect())),
    ]
}

/// The answer as lines for people: `ok`, or the flavours or profiles with a `*` before each in use.
pub fn plain(fields: &Fields) -> String {
    let field = |key: &str| fields.iter().find(|(name, _)| name == key).map(|(_, value)| value);
    let (entries, about) = match (field("flavours"), field("profiles")) {
        (Some(flavours), _) => (flavours.items(), "description"),
        (None, Some(profiles)) if profiles.items().is_empty() => return "mochi.toml has no profiles".into(),
        (None, Some(profiles)) => (profiles.items(), "when"),
        (None, None) => return "ok".into(),
    };
    let part = |entry: &Json, key: &str| entry.get(key).and_then(Json::as_str).unwrap_or_default().to_string();
    let width = entries.iter().map(|entry| part(entry, "name").chars().count()).max().unwrap_or(0);
    let mut out = String::new();
    for entry in entries {
        let mark = if entry.get("active") == Some(&Json::Bool(true)) { '*' } else { ' ' };
        let line = format!("{mark} {:<width$}  {}", part(entry, "name"), part(entry, about));
        let _ = writeln!(out, "{}", line.trim_end());
    }
    if let Some(held) = field("held").and_then(Json::as_str) {
        let _ = writeln!(out, "{held} is held on; `mochi profile --auto` lets the conditions choose again");
    }
    out.truncate(out.trim_end().len());
    out
}

pub fn text(value: &str) -> Json {
    Json::String(value.into())
}

pub fn object<const N: usize>(fields: [(&str, Json); N]) -> Json {
    Json::Object(fields.into_iter().map(|(key, value)| (key.to_string(), value)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn requests_survive_the_pipe() {
        for request in [
            Request::Run(Invocation::new("power.lock")),
            Request::Run(Invocation::with_arg("blob.peek", "Build finished")),
            Request::Flavours,
            Request::Profiles,
        ] {
            assert_eq!(Request::parse(&request.to_string()), Ok(request));
        }
        assert!(Request::parse("run power.dance").unwrap_err().contains("`power.dance` is not a command"));
        for bad in ["", "run ", "hello", "power.lock"] {
            assert!(Request::parse(bad).unwrap_err().starts_with("expected"), "{bad:?}");
        }
    }

    #[test]
    fn open_names_parts_then_bits() {
        assert_eq!(open("pop", Some("> lock".into())), Some(Invocation::with_arg("pop.open", "> lock")));
        assert_eq!(open("tune", None), Some(Invocation::new("tune.open")));
        assert_eq!(open("clock", None), Some(Invocation::new("bit.clock.open")));
        assert_eq!(open("clock", Some("now".into())), None);
        for part in ["pop", "blob", "box", "flip", "spread", "tune", "config"] {
            let opens = open(part, None).unwrap();
            assert!(is_command(&opens.name) && !opens.name.starts_with("bit."), "{part}");
        }
    }

    #[test]
    fn replies_survive_the_pipe() {
        let config = Config::parse(
            "flavour = \"night\"\n[flavours.night]\ndescription = \"Say \\\"hi\\\"\\nC:\\\\ é\"\n[flavours.night.glaze]\ncolour = \"dark\"\n",
        )
        .unwrap();
        let listed = flavours(&config.flavours(), config.flavour_name());
        for reply in [Ok(Vec::new()), Ok(listed.clone()), Err("no such thing".to_string())] {
            let line = reply_line(&reply);
            assert!(!line.contains('\n'), "{line}");
            assert_eq!(read_reply(&line), reply);
        }
        assert_eq!(reply_line(&Ok(Vec::new())), "ok", "installers of other versions read this");
        assert!(read_reply("ok {").is_err() && read_reply("hello").is_err());

        let night = listed[0].1.items().last().unwrap();
        assert_eq!(night.get("active"), Some(&Json::Bool(true)));
        assert_eq!(night.get("built_in"), Some(&Json::Bool(false)));
    }

    #[test]
    fn json_always_says_whether_it_worked() {
        assert_eq!(reply_json(&Ok(Vec::new())).to_string(), r#"{"ok":true}"#);
        assert_eq!(reply_json(&Err("no \"x\"".into())).to_string(), r#"{"ok":false,"error":"no \"x\""}"#);
    }

    #[test]
    fn profiles_as_text_and_json() {
        let config = Config::parse("[profile.laptop]\nscreens = 1\n[profile.work]\ntime = \"09:00-17:00\"\n").unwrap();
        let active = ["work".to_string()];
        let fields = profiles(&config.profiles(), &active, None);
        assert_eq!(plain(&fields), "  laptop  1 screen\n* work    09:00-17:00");
        assert_eq!(
            reply_json(&Ok(fields)).to_string(),
            r#"{"ok":true,"held":null,"profiles":[{"name":"laptop","when":"1 screen","active":false},{"name":"work","when":"09:00-17:00","active":true}]}"#
        );
        let held = plain(&profiles(&config.profiles(), &active, Some("work")));
        assert!(held.lines().last().unwrap().starts_with("work is held on"), "{held}");
        assert_eq!(plain(&profiles(&[], &[], None)), "mochi.toml has no profiles");
        assert_eq!(plain(&Vec::new()), "ok");
    }
}
