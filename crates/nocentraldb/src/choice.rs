//! A choice as a read gives it, with an option the reader's lock does not
//! list kept as written (RFC 0005, "What old clients do", point 3; RFC
//! 0009, "The Rust SDK"; NOC-943). `object.get::<Choice>("status")` reads a
//! choice and `object.get::<Vec<Choice>>("labels")` a set of choices, as
//! TypeScript reads `nc.Unknown`, `{ unknown: rawValue }`, for such an
//! option. A read as `&str` or as `&[Value]` leaves such an option out.

use std::fmt;

use crate::error::Error;
use crate::value::{Repr, Value, other_kind};

/// A choice as a read gives it: an option the reader's lock does not list
/// yet, kept as written, or any other text value. It is only read: a write of a choice takes
/// `Value::from(&str)`. Its `Debug` output prints `[redacted]`: an
/// option is content.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Choice {
    /// Any text value other than an option the reader's lock does not
    /// list, an option the lock lists among them.
    Known(String),
    /// An option the reader's lock does not list, as a newer version of
    /// the app wrote it.
    Unknown(String),
}

impl fmt::Debug for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Choice::Known(_) => f.write_str("Known([redacted])"),
            Choice::Unknown(_) => f.write_str("Unknown([redacted])"),
        }
    }
}

impl<'a> TryFrom<&'a Value> for Choice {
    type Error = Error;

    fn try_from(value: &'a Value) -> Result<Choice, Error> {
        match &value.0 {
            Repr::Text(option) => Ok(Choice::Known(option.clone())),
            Repr::Unknown(option) => Ok(Choice::Unknown(option.clone())),
            _ => Err(other_kind(crate::texts::part::KIND_CHOICE)),
        }
    }
}

impl<'a> TryFrom<&'a Value> for Vec<Choice> {
    type Error = Error;

    fn try_from(value: &'a Value) -> Result<Vec<Choice>, Error> {
        let asked = || other_kind(crate::texts::part::KIND_CHOICES);
        match &value.0 {
            Repr::List(elements) => elements
                .iter()
                .map(|element| Choice::try_from(element).map_err(|_| asked()))
                .collect(),
            _ => Err(asked()),
        }
    }
}
