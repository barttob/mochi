//! Pings' pure parts: finding login codes in a notification, quiet hours, and reading `pings.*` commands.

use crate::events::{PingRule, ServiceCommand};

/// Words that say a notification carries a code to type somewhere, in lower case, in several languages.
const CODE_WORDS: &[&str] = &[
    "code",
    "otp",
    "one-time",
    "one time",
    "passcode",
    "password",
    "pin",
    "verif",
    "2fa",
    "two-factor",
    "sign-in",
    "sign in",
    "log in",
    "login",
    "security",
    "authenticat",
    "kod",
    "jednorazow",
    "weryfik",
    "código",
    "codigo",
    "codice",
    "bestätigung",
    "anmelde",
    "kód",
    "код",
];

/// The login code in a notification's text, if it has one: a run of 4 to 8 digits (or two groups of 3 or 4 joined
/// by a space or hyphen), or 5 to 10 capitals and digits with at least two digits, in a text that mentions a code.
/// Times, dates, amounts, phone numbers and years are not codes. With several candidates the first of 6 or more
/// characters wins, else the first.
pub fn login_code(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    if !CODE_WORDS.iter().any(|word| lower.contains(word)) {
        return None;
    }
    let candidates = candidates(text);
    candidates.iter().find(|c| c.len() >= 6).or(candidates.first()).cloned()
}

fn candidates(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_alphanumeric() {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i].is_alphanumeric() {
            i += 1;
        }
        let word: String = chars[start..i].iter().collect();
        let before = start.checked_sub(1).map(|b| chars[b]);
        let after = chars.get(i).copied();
        // A word glued to a number by `.`, `,`, `:` or `/` is part of an amount, a time or a date.
        let glued = |c: Option<char>, next: Option<char>| {
            matches!(c, Some('.' | ',' | ':' | '/')) && next.is_some_and(|n| n.is_ascii_digit())
        };
        let before_before = start.checked_sub(2).map(|b| chars[b]);
        if glued(before, before_before) || glued(after, chars.get(i + 1).copied()) {
            continue;
        }
        if matches!(before, Some('+' | '$' | '€' | '£' | '#')) || matches!(after, Some('%' | '€' | '$')) {
            continue;
        }
        let digits = word.chars().all(|c| c.is_ascii_digit());
        if digits {
            // `123 456` and `123-456`: two short groups read as one code.
            let joined = (|| {
                let gap = after?;
                if !(gap == ' ' || gap == '-') || !(3..=4).contains(&word.len()) {
                    return None;
                }
                let rest: String = chars[i + 1..].iter().take_while(|c| c.is_ascii_digit()).collect();
                let end = i + 1 + rest.chars().count();
                let next = chars.get(end).copied();
                let ok = (3..=4).contains(&rest.len()) && !next.is_some_and(|c| c.is_alphanumeric() || c == '-');
                ok.then(|| (format!("{word}{rest}"), end))
            })();
            if let Some((code, end)) = joined {
                found.push(code);
                i = end;
                continue;
            }
            let year = word.len() == 4 && word.parse::<u32>().is_ok_and(|y| (1900..=2100).contains(&y));
            if (4..=8).contains(&word.len()) && !year {
                found.push(word);
            }
        } else {
            let capitals = word.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
            let count = word.chars().filter(char::is_ascii_digit).count();
            if capitals && (5..=10).contains(&word.len()) && count >= 2 && count < word.len() {
                found.push(word);
            }
        }
    }
    found
}

/// A daily span of quiet, such as `22:00-07:00`; it may run past midnight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuietHours {
    /// Minutes after midnight.
    pub start: u16,
    pub end: u16,
}

impl QuietHours {
    /// Reads `HH:MM-HH:MM` (spaces allowed around the hyphen); start and end must differ.
    pub fn parse(text: &str) -> Option<Self> {
        let (start, end) = text.split_once('-')?;
        let minutes = |t: &str| {
            let (h, m) = t.trim().split_once(':')?;
            let (h, m) = (h.parse::<u16>().ok()?, m.parse::<u16>().ok()?);
            (h < 24 && m < 60 && t.trim().len() <= 5).then_some(h * 60 + m)
        };
        let (start, end) = (minutes(start)?, minutes(end)?);
        (start != end).then_some(Self { start, end })
    }

    /// Whether `hour:minute` falls inside, the start included and the end not.
    pub fn contains(&self, hour: u8, minute: u8) -> bool {
        let now = u16::from(hour) * 60 + u16::from(minute);
        if self.start < self.end { (self.start..self.end).contains(&now) } else { now >= self.start || now < self.end }
    }
}

/// Reads a `pings.*` command into the request for the Pings service; None for names that are not Pings commands.
pub fn service_command(name: &str, arg: Option<&str>) -> Option<Result<ServiceCommand, &'static str>> {
    let text = arg.map(str::trim).filter(|a| !a.is_empty());
    let id = || text.and_then(|t| t.parse::<u64>().ok()).ok_or("needs a notification's id");
    Some(match name {
        "pings.dismiss" => id().map(ServiceCommand::PingDismiss),
        "pings.forget" => id().map(ServiceCommand::PingForget),
        "pings.clear" => Ok(ServiceCommand::PingClear),
        "pings.forget_history" => Ok(ServiceCommand::PingForgetHistory),
        "pings.rule" => (|| {
            let (rule, app) =
                text.and_then(|t| t.split_once(char::is_whitespace)).ok_or("needs a rule, then an app")?;
            let rule = PingRule::parse(rule).ok_or("needs show, quiet or hide")?;
            let app = app.trim();
            if app.is_empty() {
                return Err("needs an app after the rule");
            }
            Ok(ServiceCommand::PingRule(app.to_string(), rule))
        })(),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_login_codes() {
        let code = |text: &str| login_code(text);
        assert_eq!(code("G-482913 is your Google verification code."), Some("482913".into()));
        assert_eq!(code("Your Microsoft account security code is 7741"), Some("7741".into()));
        assert_eq!(code("Twój kod weryfikacyjny: 123 456"), Some("123456".into()));
        assert_eq!(code("Use 381-902 to sign in to Slack"), Some("381902".into()));
        assert_eq!(code("Your one-time passcode is K7P2X9"), Some("K7P2X9".into()));
        assert_eq!(code("Login code 55 is not it; 90817263 is"), Some("90817263".into()));
        // No word about a code: a plain number is not one.
        assert_eq!(code("Meeting moved to room 4521"), None);
        // Times, dates, amounts, years and phone numbers are not codes.
        assert_eq!(code("Your code expires at 12:30 on 2026-12-19"), None);
        assert_eq!(code("Verification: you paid $1234.50"), None);
        assert_eq!(code("Security update for 2026 is ready"), None);
        assert_eq!(code("Code from +48 600700800"), None);
        assert_eq!(code("Pull request #4821 needs a code review"), None);
        assert_eq!(code("verification"), None);
    }

    #[test]
    fn quiet_hours_may_cross_midnight() {
        let night = QuietHours::parse("22:00-07:00").unwrap();
        assert_eq!(night, QuietHours { start: 22 * 60, end: 7 * 60 });
        assert!(night.contains(22, 0) && night.contains(3, 15) && night.contains(6, 59));
        assert!(!night.contains(7, 0) && !night.contains(12, 0) && !night.contains(21, 59));
        let lunch = QuietHours::parse(" 12:30 - 13:15 ").unwrap();
        assert!(lunch.contains(12, 30) && lunch.contains(13, 14) && !lunch.contains(13, 15) && !lunch.contains(9, 0));
        for bad in ["", "22:00", "22:00-22:00", "24:00-07:00", "22:60-07:00", "10-12", "22:00-07:00:00", "a:b-c:d"] {
            assert_eq!(QuietHours::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn reads_commands() {
        assert_eq!(service_command("pings.dismiss", Some("7")), Some(Ok(ServiceCommand::PingDismiss(7))));
        assert_eq!(service_command("pings.forget", Some(" 9 ")), Some(Ok(ServiceCommand::PingForget(9))));
        assert_eq!(service_command("pings.clear", None), Some(Ok(ServiceCommand::PingClear)));
        assert_eq!(service_command("pings.forget_history", None), Some(Ok(ServiceCommand::PingForgetHistory)));
        let app = r"C:\Program Files\Signal\Signal.exe";
        assert_eq!(
            service_command("pings.rule", Some(&format!("quiet {app}"))),
            Some(Ok(ServiceCommand::PingRule(app.into(), PingRule::Quiet)))
        );
        for (name, arg) in [
            ("pings.dismiss", None),
            ("pings.forget", Some("x")),
            ("pings.rule", Some("loud app")),
            ("pings.rule", Some("hide")),
        ] {
            assert!(matches!(service_command(name, arg), Some(Err(_))), "{name} {arg:?}");
        }
        assert_eq!(service_command("pings.dance", None), None);
    }
}
