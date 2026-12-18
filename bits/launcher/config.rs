//! The launcher Bit's options: words beside its icon, and the text Pop starts with.

use crate::options::{self, OptionError, Options};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LauncherConfig {
    /// Shown beside the search icon; empty shows the icon alone.
    pub text: String,
    /// What Pop starts with, such as `>` for Mochi's commands.
    pub query: String,
}

pub fn read(options: &Options) -> Result<LauncherConfig, OptionError> {
    options::only(options, &["text", "query"])?;
    Ok(LauncherConfig {
        text: options::string(options, "text")?.unwrap_or_default(),
        query: options::string(options, "query")?.unwrap_or_default(),
    })
}
