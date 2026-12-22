//! The launcher Bit's options: what it opens, words beside its icon, and the text Pop starts with.

use crate::options::{self, OptionError, Options};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LauncherConfig {
    /// Opens Box, the start menu, instead of Pop.
    pub opens_box: bool,
    /// Shown beside the icon; empty shows the icon alone.
    pub text: String,
    /// What Pop starts with, such as `>` for Mochi's commands.
    pub query: String,
}

pub fn read(options: &Options) -> Result<LauncherConfig, OptionError> {
    options::only(options, &["opens", "text", "query"])?;
    let opens_box = match options::string(options, "opens")?.as_deref() {
        None | Some("pop") => false,
        Some("box") => true,
        Some(other) => return Err(OptionError::new("opens", format!("\"{other}\" is not \"pop\" or \"box\""))),
    };
    let query = options::string(options, "query")?.unwrap_or_default();
    if opens_box && !query.is_empty() {
        return Err(OptionError::new("query", "is for Pop; leave it out with opens = \"box\""));
    }
    Ok(LauncherConfig { opens_box, text: options::string(options, "text")?.unwrap_or_default(), query })
}
