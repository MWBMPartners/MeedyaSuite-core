// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Identifier types: four separate types over a private `String`, so a track
//! identifier can never be passed where a group identifier is wanted.
//!
//! An identifier is 1 to 128 ASCII letters, digits, `.`, `_`, `-` or `:`.
//! Reading from JSON goes through the same check as [`TryFrom<String>`].

use serde::{Deserialize, Serialize};
use std::fmt;

/// Longest identifier, in bytes.
pub const MAX_ID_LEN: usize = 128;

/// Why an identifier was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum IdError {
    /// Empty text.
    #[error("an identifier cannot be empty")]
    Empty,
    /// More than 128 bytes.
    #[error("an identifier is at most {MAX_ID_LEN} characters (found {0})")]
    TooLong(usize),
    /// A character outside letters, digits and `. _ - :`.
    #[error("an identifier may only hold ASCII letters, digits and . _ - : (found {0:?})")]
    BadCharacter(char),
}

fn check(s: &str) -> Result<(), IdError> {
    if s.is_empty() {
        return Err(IdError::Empty);
    }
    if s.len() > MAX_ID_LEN {
        return Err(IdError::TooLong(s.len()));
    }
    if let Some(c) = s
        .chars()
        .find(|c| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':')))
    {
        return Err(IdError::BadCharacter(c));
    }
    Ok(())
}

macro_rules! id_type {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            /// Checks and wraps `value`.
            pub fn new(value: impl Into<String>) -> Result<Self, IdError> {
                let value = value.into();
                check(&value)?;
                Ok(Self(value))
            }

            /// The identifier text.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = IdError;
            fn try_from(value: String) -> Result<Self, IdError> {
                Self::new(value)
            }
        }

        impl TryFrom<&str> for $name {
            type Error = IdError;
            fn try_from(value: &str) -> Result<Self, IdError> {
                Self::new(value)
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> String {
                id.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

id_type!(
    /// Names one media file (an *asset*) inside the document.
    AssetId
);
id_type!(
    /// Names one video track inside the document.
    TrackId
);
id_type!(
    /// Names one alternates group.
    GroupId
);
id_type!(
    /// Names one composition.
    CompositionId
);
id_type!(
    /// Names one view, unique within its composition only.
    ViewId
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_and_refuses() {
        assert!(TrackId::new("a").is_ok());
        assert!(TrackId::new("v1.main_x-y:z").is_ok());
        assert_eq!(TrackId::new(""), Err(IdError::Empty));
        assert!(TrackId::new("a".repeat(128)).is_ok());
        assert_eq!(TrackId::new("a".repeat(129)), Err(IdError::TooLong(129)));
        assert_eq!(TrackId::new("a b"), Err(IdError::BadCharacter(' ')));
        // Cyrillic small a, a look-alike for the Latin one.
        assert_eq!(
            TrackId::new("\u{430}"),
            Err(IdError::BadCharacter('\u{430}'))
        );
    }

    #[test]
    fn json_goes_through_the_same_check() {
        assert_eq!(
            serde_json::from_str::<GroupId>("\"g1\"").unwrap().as_str(),
            "g1"
        );
        assert!(serde_json::from_str::<GroupId>("\"\"").is_err());
        assert!(serde_json::from_str::<GroupId>("\"a b\"").is_err());
        assert!(serde_json::from_str::<GroupId>("\"\\u0430\"").is_err());
        assert!(serde_json::from_str::<GroupId>(&format!("\"{}\"", "a".repeat(129))).is_err());
        assert!(serde_json::from_str::<GroupId>("5").is_err());
        assert_eq!(
            serde_json::to_string(&AssetId::new("x").unwrap()).unwrap(),
            "\"x\""
        );
    }
}
