//! A player's name, a value type (milestone 13, D8 (i)). Provisional until accounts and their
//! characters' names (milestone 30).

use std::fmt;

/// The longest name, in bytes.
pub const MAX_NAME_LENGTH: usize = 24;

/// A player's name: 1 to [`MAX_NAME_LENGTH`] ASCII letters, digits, `_` or `-`. Only those, so a
/// name can never forge a log line or hide behind invisible or reversing characters (the expert
/// review of D8), and two names are the same name regardless of letter case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerName(String);

/// A name that breaks the rule of [`PlayerName`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidName;

impl PlayerName {
    /// The name, if it follows the rule.
    pub fn new(name: &str) -> Result<Self, InvalidName> {
        let allowed = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-';
        if (1..=MAX_NAME_LENGTH).contains(&name.len()) && name.bytes().all(allowed) {
            Ok(Self(name.to_owned()))
        } else {
            Err(InvalidName)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether `other` is the same name, letters compared regardless of case: no two players
    /// online share one.
    pub fn is_same_name_as(&self, other: &str) -> bool {
        self.0.eq_ignore_ascii_case(other)
    }
}

impl fmt::Display for PlayerName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_ascii_letters_digits_underscores_and_hyphens() {
        for name in [
            "a",
            "Owner",
            "bot-07",
            "dev_window_2",
            &"x".repeat(MAX_NAME_LENGTH),
        ] {
            assert_eq!(
                PlayerName::new(name).map(|n| n.as_str().to_owned()),
                Ok(name.to_owned())
            );
        }
    }

    #[test]
    fn other_names_are_invalid() {
        let too_long = "x".repeat(MAX_NAME_LENGTH + 1);
        for name in [
            "",
            "two words",
            "tab\there",
            "line\nbreak",
            "ação",
            "rev\u{202E}ersed",
            "zero\u{200B}width",
            "semi;colon",
            &too_long,
        ] {
            assert_eq!(PlayerName::new(name), Err(InvalidName), "{name:?}");
        }
    }

    #[test]
    fn names_are_compared_regardless_of_case() {
        let name = PlayerName::new("Owner").expect("valid");
        assert!(name.is_same_name_as("owner"));
        assert!(name.is_same_name_as("OWNER"));
        assert!(!name.is_same_name_as("owner2"));
    }
}
