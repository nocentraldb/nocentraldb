//! The words that may stand at a position of a fingerprint (RFC 0019, "In
//! the SDK": `nocentraldb::fingerprint_word_list(position)`; pm,
//! 2026-12-13, NOC-934): the 256 words of the PGP word list's
//! two-syllable half at odd positions and of its three-syllable half at
//! even ones, in the order of the bytes they show, which an app offers to
//! complete a word as the person types it. A position outside 1 to 32 is
//! `InvalidValue`.

use nocentraldb::{ErrorCode, fingerprint_word_list};

/// The committed list, as RFC 0019 commits it beside its vectors.
const LIST: &str = include_str!("../../../docs/rfc/vectors/0019/pgp-word-list.txt");

#[test]
fn odd_positions_give_the_two_syllable_words_and_even_ones_the_three_syllable_words() {
    let lines: Vec<&str> = LIST.lines().collect();
    for position in [1, 3, 31] {
        let words = fingerprint_word_list(position).unwrap();
        assert_eq!(words.as_slice(), &lines[..256], "position {position}");
    }
    for position in [2, 4, 32] {
        let words = fingerprint_word_list(position).unwrap();
        assert_eq!(words.as_slice(), &lines[256..], "position {position}");
    }
    // The first byte's words, as the list writes them.
    assert_eq!(fingerprint_word_list(1).unwrap()[0], "aardvark");
    assert_eq!(fingerprint_word_list(2).unwrap()[0], "adroitness");
    assert_eq!(fingerprint_word_list(2).unwrap()[255], "Yucatan");
}

#[test]
fn a_position_outside_1_to_32_is_an_invalid_value() {
    for position in [0, 33, usize::MAX] {
        let error = fingerprint_word_list(position).unwrap_err();
        assert_eq!(error.code(), ErrorCode::InvalidValue, "position {position}");
        assert!(error.to_string().contains(&position.to_string()));
    }
}
