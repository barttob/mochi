//! Which subscription window the Bar shows.

use crate::options::{self, OptionError, Options};

#[derive(Clone, Copy)]
pub enum Period {
    FiveHour,
    Weekly,
}

pub fn read(options: &Options) -> Result<Period, OptionError> {
    options::only(options, &["period"])?;
    match options::string(options, "period")?.as_deref() {
        None | Some("5h") => Ok(Period::FiveHour),
        Some("week") => Ok(Period::Weekly),
        _ => Err(OptionError::new("period", "expected 5h or week")),
    }
}
