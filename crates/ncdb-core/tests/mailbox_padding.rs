//! What a reader of a pairing mailbox seal refuses (RFC 0019, "The request
//! and the answer"; Carsten, 2026-12-04, NOC-746): a request or an answer
//! whose length field points past the padded plaintext, or whose padding
//! holds a byte that is not zero, does not open, though HPKE opens it. Both
//! SDKs open the seals through these functions. The test seals crafted
//! plaintexts with RFC 0003's HPKE suite directly, since the core never
//! writes them.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ed25519_dalek::SigningKey;
use hpke::rand_core::{TryCryptoRng, TryRng};
use hpke::{Deserializable, Kem, OpModeS, Serializable};
use ncdb_core::envelope::suite;
use ncdb_core::keys::{MemberKey, RecoveryKey};
use ncdb_core::mailbox::{self, MailboxKey, SealError};

fn recovery() -> RecoveryKey {
    RecoveryKey::from_code(&[0x42; 16])
}

fn identity() -> [u8; 32] {
    recovery().public()
}

fn account() -> SigningKey {
    SigningKey::from_bytes(&[0x11; 32])
}

fn member() -> MemberKey {
    MemberKey::from_secrets(
        std::array::from_fn(|i| 0x10 + i as u8),
        std::array::from_fn(|i| 0x60 + i as u8),
    )
}

/// The ephemeral key's input, given rather than drawn.
struct Given([u8; 32]);

impl TryRng for Given {
    type Error = std::convert::Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        unreachable!("HPKE draws with fill_bytes")
    }

    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        unreachable!("HPKE draws with fill_bytes")
    }

    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Self::Error> {
        dst.copy_from_slice(&self.0);
        Ok(())
    }
}

impl TryCryptoRng for Given {}

/// `plaintext` sealed to the X25519 key `recipient` under `info`, as the
/// core lays out a sealed request or answer: the encapsulated key, then the
/// ciphertext and tag.
fn sealed(plaintext: &[u8], info: &[u8], recipient: &[u8; 32]) -> Vec<u8> {
    let public = <suite::Kem as Kem>::PublicKey::from_bytes(recipient).unwrap();
    let (encapsulated, ciphertext) =
        hpke::single_shot_seal_with_rng::<suite::Aead, suite::Kdf, suite::Kem>(
            &OpModeS::Base,
            &public,
            info,
            plaintext,
            &[],
            &mut Given([0x5a; 32]),
        )
        .unwrap();
    let mut out = encapsulated.to_bytes().to_vec();
    out.extend_from_slice(&ciphertext);
    out
}

/// A padded plaintext of `size` bytes: the length field `length`, then
/// `data`, then zero bytes.
fn padded(size: usize, length: u16, data: &[u8]) -> Vec<u8> {
    let mut plaintext = vec![0u8; size];
    plaintext[..2].copy_from_slice(&length.to_be_bytes());
    plaintext[2..2 + data.len()].copy_from_slice(data);
    plaintext
}

fn open_request(plaintext: &[u8]) -> Result<Vec<u8>, SealError> {
    let key = MailboxKey::derive(&account());
    let info = mailbox::request_info(&identity(), 2);
    mailbox::open_request(
        &key,
        &identity(),
        2,
        &sealed(plaintext, &info, &key.public()),
    )
}

fn open_answer(plaintext: &[u8]) -> Result<Vec<u8>, SealError> {
    let member = member();
    let info = mailbox::answer_info(&identity(), member.id());
    let recipient = member.public().agreement;
    mailbox::open_answer(&member, &identity(), &sealed(plaintext, &info, &recipient))
}

#[test]
fn a_request_and_an_answer_laid_out_as_the_rfc_says_open() {
    assert_eq!(open_request(&padded(269, 3, b"abc")), Ok(b"abc".to_vec()));
    assert_eq!(open_answer(&padded(350, 3, b"abc")), Ok(b"abc".to_vec()));
}

#[test]
fn a_length_field_past_the_padded_plaintext_does_not_open() {
    assert_eq!(
        open_request(&padded(269, 268, b"abc")),
        Err(SealError::Open)
    );
    assert_eq!(open_answer(&padded(350, 349, b"abc")), Err(SealError::Open));
}

#[test]
fn padding_that_is_not_zero_does_not_open() {
    let mut request = padded(269, 3, b"abc");
    request[268] = 0x01;
    assert_eq!(open_request(&request), Err(SealError::Open));
    let mut answer = padded(350, 3, b"abc");
    answer[5] = 0x80;
    assert_eq!(open_answer(&answer), Err(SealError::Open));
}
