//! Reading a Bit's options from its `[bit.<id>]` table, with errors that say which option is wrong.

use std::fmt;
use std::time::Duration;

pub type Options = toml::Table;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionError {
    /// The option at fault, if one is.
    pub key: Option<String>,
    pub message: String,
}

impl OptionError {
    pub fn new(key: &str, message: impl Into<String>) -> Self {
        Self { key: Some(key.to_string()), message: message.into() }
    }
}

impl fmt::Display for OptionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.key {
            Some(key) => write!(f, "{key}: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

/// Fails on any option not in `known`.
pub fn only(options: &Options, known: &[&str]) -> Result<(), OptionError> {
    match options.keys().find(|k| !known.contains(&k.as_str())) {
        Some(key) if known.is_empty() => Err(OptionError::new(key, "this Bit has no options")),
        Some(key) => Err(OptionError::new(key, format!("unknown option; known: {}", known.join(", ")))),
        None => Ok(()),
    }
}

pub fn string(options: &Options, key: &str) -> Result<Option<String>, OptionError> {
    match options.get(key) {
        None => Ok(None),
        Some(toml::Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(OptionError::new(key, "must be text in quotes")),
    }
}

pub fn boolean(options: &Options, key: &str) -> Result<Option<bool>, OptionError> {
    match options.get(key) {
        None => Ok(None),
        Some(toml::Value::Boolean(b)) => Ok(Some(*b)),
        Some(_) => Err(OptionError::new(key, "must be true or false")),
    }
}

/// A folder's full path; "" when the option is left out or empty, for a usual folder.
pub fn folder(options: &Options, key: &str) -> Result<String, OptionError> {
    let folder = string(options, key)?.unwrap_or_default().trim().to_string();
    if !folder.is_empty() && !std::path::Path::new(&folder).is_absolute() {
        return Err(OptionError::new(key, "must be a folder's full path, such as 'D:\\Pictures'"));
    }
    Ok(folder)
}

/// A duration written `"500ms"`, `"30s"`, `"5m"` or `"1h"`, at least `min`.
pub fn duration(options: &Options, key: &str, min: Duration) -> Result<Option<Duration>, OptionError> {
    let Some(text) = string(options, key)? else { return Ok(None) };
    let duration = mochi_core::time::parse_duration(&text).ok_or_else(|| {
        OptionError::new(key, format!("\"{text}\" is not a duration like \"500ms\", \"30s\", \"5m\" or \"1h\""))
    })?;
    if duration < min {
        return Err(OptionError::new(key, format!("must be at least {min:?}")));
    }
    Ok(Some(duration))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(text: &str) -> Options {
        toml::from_str(text).unwrap()
    }

    #[test]
    fn reads_values() {
        let o = table("a = \"x\"\nb = true\nevery = \"30s\"\nfast = \"250ms\"\n");
        assert_eq!(string(&o, "a").unwrap().as_deref(), Some("x"));
        assert_eq!(boolean(&o, "b").unwrap(), Some(true));
        assert_eq!(duration(&o, "every", Duration::ZERO).unwrap(), Some(Duration::from_secs(30)));
        assert_eq!(string(&o, "missing").unwrap(), None);
    }

    #[test]
    fn explains_bad_values() {
        let o = table("a = 3\nevery = \"soon\"\nfast = \"10ms\"\n");
        assert_eq!(string(&o, "a").unwrap_err().key.as_deref(), Some("a"));
        assert!(duration(&o, "every", Duration::ZERO).unwrap_err().message.contains("not a duration"));
        assert!(duration(&o, "fast", Duration::from_secs(1)).unwrap_err().message.contains("at least"));
        assert!(only(&o, &["a"]).unwrap_err().message.contains("known: a"));
        assert!(only(&o, &[]).unwrap_err().message.contains("no options"));
    }
}
