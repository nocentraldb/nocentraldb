//! A fingerprint's words (RFC 0019, "R2. The fingerprint as words";
//! NOC-729): the 32 bytes of a fingerprint's SHA-256 digest, one word per
//! byte from the PGP word list, in the order of the bytes. A byte at an even
//! offset reads from the list's two-syllable words, one at an odd offset
//! from its three-syllable words, so two words swapped, a word repeated or a
//! word left out show. The words are a second rendering of the full digest,
//! beside its 60 digits, not a shorter code.

use std::sync::OnceLock;

/// The PGP word list, 512 lines: the 256 two-syllable words for the bytes
/// 0x00 to 0xff, then the 256 three-syllable words for the same bytes,
/// written with the list's own capitals. It is a copy of
/// docs/rfc/vectors/0019/pgp-word-list.txt, whose SHA-256 is committed
/// beside it; tests/fingerprint_words.rs checks both.
pub const WORD_LIST: &str = include_str!("fingerprint_words/pgp-word-list.txt");

/// The list's 512 words, in its order.
fn list() -> &'static [&'static str; 512] {
    static LIST: OnceLock<[&'static str; 512]> = OnceLock::new();
    LIST.get_or_init(|| {
        let mut list = [""; 512];
        let mut lines = WORD_LIST.lines();
        for word in list.iter_mut() {
            *word = lines.next().expect("the list has 512 lines");
        }
        list
    })
}

/// The 32 words of a fingerprint's `digest`: the word of byte `i` is the
/// two-syllable word of its value when `i` is even, and the three-syllable
/// one when `i` is odd.
pub fn words(digest: &[u8; 32]) -> [&'static str; 32] {
    let list = list();
    std::array::from_fn(|offset| list[(offset % 2) * 256 + usize::from(digest[offset])])
}
