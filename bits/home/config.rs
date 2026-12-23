//! The home Bit takes no options.

use crate::options::{self, OptionError, Options};

pub fn read(options: &Options) -> Result<(), OptionError> {
    options::only(options, &[])
}

#[cfg(test)]
mod tests {
    #[test]
    fn takes_no_options() {
        assert!(super::read(&Default::default()).is_ok());
        assert!(super::read(&toml::from_str("cards = 3").unwrap()).is_err());
    }
}
