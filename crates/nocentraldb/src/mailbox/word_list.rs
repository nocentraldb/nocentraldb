//! The words that may stand at a position of a fingerprint (RFC 0019, "In
//! the SDK"; pm, 2026-12-13, NOC-934), which an app offers to complete a
//! word as the person types it. Positions alternate between the PGP word
//! list's two halves, so one flat list would offer wrong completions.

use std::sync::OnceLock;

use crate::error::{Error, ErrorCode};

/// The 256 words that may stand at `position` of a fingerprint, counted
/// from 1, in the order of the bytes they show: the PGP word list's
/// two-syllable words at odd positions, its three-syllable words at even
/// ones, written with the list's own capitals. A position outside 1 to 32
/// is `InvalidValue`.
pub fn fingerprint_word_list(position: usize) -> Result<&'static [&'static str; 256], Error> {
    if !(1..=32).contains(&position) {
        return Err(Error::new(
            ErrorCode::InvalidValue,
            crate::texts::error::fingerprint_position_outside(position),
        ));
    }
    let [odd, even] = halves();
    Ok(if position % 2 == 1 { odd } else { even })
}

/// The list's two halves, read once through the core's words of a
/// digest: byte `b` at an even offset shows its two-syllable word, at an
/// odd offset its three-syllable word.
fn halves() -> &'static [[&'static str; 256]; 2] {
    static HALVES: OnceLock<[[&'static str; 256]; 2]> = OnceLock::new();
    HALVES.get_or_init(|| {
        let words: [[&'static str; 32]; 256] =
            std::array::from_fn(|b| ncdb_core::fingerprint_words::words(&[b as u8; 32]));
        [
            std::array::from_fn(|b| words[b][0]),
            std::array::from_fn(|b| words[b][1]),
        ]
    })
}
