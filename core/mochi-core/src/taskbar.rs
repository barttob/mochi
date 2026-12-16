//! The taskbar state Mochi writes to disk before touching the taskbar, so it can always be put back.

use std::fmt;

const HEADER: &str = "mochi-taskbar 1";

/// The process that changed the taskbar; `started` tells it apart from a later process reusing its id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Owner {
    pub pid: u32,
    pub started: u64,
}

/// Taskbar settings as they were before Mochi changed them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SavedTaskbar {
    pub auto_hide: bool,
    pub owner: Owner,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub reason: &'static str,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.reason)
    }
}

impl std::error::Error for ParseError {}

impl SavedTaskbar {
    pub fn to_text(&self) -> String {
        format!(
            "{HEADER}\nauto_hide={}\nowner_pid={}\nowner_started={}\n",
            self.auto_hide, self.owner.pid, self.owner.started
        )
    }

    pub fn parse(text: &str) -> Result<Self, ParseError> {
        let mut lines = text.lines().enumerate().map(|(i, line)| (i + 1, line.trim()));
        match lines.next() {
            Some((_, HEADER)) => {}
            _ => return Err(ParseError { line: 1, reason: "not a Mochi taskbar file" }),
        }
        let (mut auto_hide, mut pid, mut started) = (None, None, None);
        for (line, content) in lines.filter(|(_, l)| !l.is_empty()) {
            let fail = |reason| ParseError { line, reason };
            let (key, value) = content.split_once('=').ok_or(fail("expected key=value"))?;
            match key {
                "auto_hide" => auto_hide = Some(value.parse().map_err(|_| fail("auto_hide must be true or false"))?),
                "owner_pid" => pid = Some(value.parse().map_err(|_| fail("owner_pid must be a number"))?),
                "owner_started" => started = Some(value.parse().map_err(|_| fail("owner_started must be a number"))?),
                _ => return Err(fail("unknown key")),
            }
        }
        let end = text.lines().count() + 1;
        let missing = |reason| ParseError { line: end, reason };
        Ok(Self {
            auto_hide: auto_hide.ok_or(missing("auto_hide is missing"))?,
            owner: Owner {
                pid: pid.ok_or(missing("owner_pid is missing"))?,
                started: started.ok_or(missing("owner_started is missing"))?,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVED: SavedTaskbar = SavedTaskbar { auto_hide: true, owner: Owner { pid: 4242, started: 133_000_000_000 } };

    #[test]
    fn round_trips() {
        assert_eq!(SavedTaskbar::parse(&SAVED.to_text()), Ok(SAVED));
    }

    #[test]
    fn accepts_windows_line_endings() {
        assert_eq!(SavedTaskbar::parse(&SAVED.to_text().replace('\n', "\r\n")), Ok(SAVED));
    }

    #[test]
    fn rejects_foreign_files() {
        assert_eq!(SavedTaskbar::parse("auto_hide=true\n").unwrap_err().line, 1);
        assert_eq!(SavedTaskbar::parse("").unwrap_err().line, 1);
    }

    #[test]
    fn names_the_broken_line() {
        let text = format!("{HEADER}\nauto_hide=maybe\nowner_pid=1\nowner_started=2\n");
        assert_eq!(SavedTaskbar::parse(&text), Err(ParseError { line: 2, reason: "auto_hide must be true or false" }));
        let text = format!("{HEADER}\nauto_hide=false\ncolour=red\n");
        assert_eq!(SavedTaskbar::parse(&text).unwrap_err(), ParseError { line: 3, reason: "unknown key" });
    }

    #[test]
    fn reports_missing_fields() {
        let text = format!("{HEADER}\nauto_hide=false\nowner_pid=1\n");
        assert_eq!(SavedTaskbar::parse(&text).unwrap_err().reason, "owner_started is missing");
    }
}
