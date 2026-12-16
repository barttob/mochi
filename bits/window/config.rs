//! The window Bit's options: it has none.

use crate::options::{self, OptionError, Options};

pub fn read(options: &Options) -> Result<(), OptionError> {
    options::only(options, &[])
}
