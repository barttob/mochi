//! Mochi Pop's platform-free parts: what a query asks for (prefixes and keywords), and the answers worked out from
//! the text alone.

pub mod calc;
pub mod colour;
pub mod currency;
pub mod dates;
pub mod fuzzy;
pub mod learn;
pub mod pages;
pub mod timers;
pub mod units;
pub mod zones;

/// What a prefix limits a query to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    /// No prefix: everything.
    All,
    Calculator,
    Commands,
    Files,
    Windows,
    Processes,
    Settings,
    /// Bookmarks, history and browser profiles.
    Browser,
    /// Snippets and scripts.
    Snippets,
    /// What the prefixes do.
    Help,
}

/// Pop's prefixes: the first character of a query limits it to one kind of result.
pub const PREFIXES: &[(char, Scope, &str)] = &[
    ('=', Scope::Calculator, "Calculate"),
    ('>', Scope::Commands, "Mochi commands"),
    ('/', Scope::Files, "Files and folders"),
    ('@', Scope::Windows, "Open windows"),
    ('!', Scope::Processes, "Running processes, to end one"),
    (':', Scope::Settings, "Windows settings pages"),
    ('*', Scope::Browser, "Bookmarks, history and browser profiles"),
    (';', Scope::Snippets, "Snippets and scripts"),
    ('?', Scope::Help, "What the prefixes do"),
];

/// A query as typed, split into its scope and the words to look for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Query<'a> {
    pub scope: Scope,
    /// Without the prefix and the white space around it.
    pub text: &'a str,
}

/// Reads a query: a prefix as its first character (white space before it allowed) picks the scope.
pub fn parse(text: &str) -> Query<'_> {
    let trimmed = text.trim_start();
    let mut chars = trimmed.chars();
    if let Some(first) = chars.next()
        && let Some((_, scope, _)) = PREFIXES.iter().find(|(prefix, _, _)| *prefix == first)
    {
        return Query { scope: *scope, text: chars.as_str().trim() };
    }
    Query { scope: Scope::All, text: text.trim() }
}

/// The first word of `text` and the rest, for keywords such as `gh mochi`: Some only when a space follows the
/// first word (the rest may be empty while it is being typed).
pub fn keyword(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_start();
    let (word, rest) = text.split_once(char::is_whitespace)?;
    (!word.is_empty()).then(|| (word, rest.trim()))
}

/// Something worked out from the query alone: a calculation, a conversion, a date or a time elsewhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// The result as shown, e.g. `= 42` or `3.107 mi`.
    pub title: String,
    /// What it was worked out from, e.g. `5 km in mi`.
    pub subtitle: String,
    /// What `Copy` puts on the clipboard, e.g. `3.107`.
    pub copy: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_pick_the_scope() {
        assert_eq!(parse("  chrome "), Query { scope: Scope::All, text: "chrome" });
        assert_eq!(parse("> blob"), Query { scope: Scope::Commands, text: "blob" });
        assert_eq!(parse(" =2+2"), Query { scope: Scope::Calculator, text: "2+2" });
        assert_eq!(parse("?"), Query { scope: Scope::Help, text: "" });
        assert_eq!(parse(""), Query { scope: Scope::All, text: "" });
    }

    #[test]
    fn keywords_need_a_space() {
        assert_eq!(keyword("gh mochi shell"), Some(("gh", "mochi shell")));
        assert_eq!(keyword("gh "), Some(("gh", "")));
        assert_eq!(keyword("gh"), None);
        assert_eq!(keyword("  "), None);
    }
}
