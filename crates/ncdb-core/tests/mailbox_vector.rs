//! The pairing mailbox's vectors (RFC 0019, "The mailbox key" and "The
//! request and the answer"): docs/rfc/vectors/0019/mailbox.py writes them
//! with its own HKDF, HPKE, Ed25519 and canonical CBOR, from the inputs of
//! RFC 0010's pairing answer vectors. The core derives the same mailbox
//! key, signs the same record and seals the same bytes from the same
//! inputs, and opens them.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ed25519_dalek::SigningKey;
use ncdb_core::keys::{MemberKey, RecoveryKey};
use ncdb_core::mailbox::{self, MailboxKey, MailboxRecord, SealError};
use ncdb_core::membership::AccountKeyStatement;

const MAILBOX_KEY: &str = include_str!("../../../docs/rfc/vectors/0019/mailbox-key.public.hex");
const RECORD: &str = include_str!("../../../docs/rfc/vectors/0019/mailbox-record.hex");
const REQUEST_INFO: &str = include_str!("../../../docs/rfc/vectors/0019/request.info.hex");
const REQUEST: &str = include_str!("../../../docs/rfc/vectors/0019/request.sealed.hex");
const ANSWER_INFO: &str = include_str!("../../../docs/rfc/vectors/0019/answer.info.hex");
const ANSWER: &str = include_str!("../../../docs/rfc/vectors/0019/answer.sealed.hex");
const INVITATION: &str = include_str!("../../../docs/rfc/vectors/0003/invitation-pairing.hex");
const ANSWER_TEXT: &str = include_str!("../../../docs/rfc/vectors/0010/pairing-answer.device.txt");

fn hex(text: &str) -> Vec<u8> {
    let text: String = text.split_whitespace().collect();
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

fn recovery() -> RecoveryKey {
    RecoveryKey::from_code(&[0x42; 16])
}

fn identity() -> [u8; 32] {
    recovery().public()
}

fn account() -> SigningKey {
    SigningKey::from_bytes(&[0x11; 32])
}

fn statement() -> AccountKeyStatement {
    AccountKeyStatement::sign(&recovery(), account().verifying_key().to_bytes(), 2)
}

fn member() -> MemberKey {
    MemberKey::from_secrets(
        std::array::from_fn(|i| 0x10 + i as u8),
        std::array::from_fn(|i| 0x60 + i as u8),
    )
}

fn answer_bytes() -> Vec<u8> {
    let text = ANSWER_TEXT.trim().strip_prefix("ncdb-pair-1:").unwrap();
    let text: String = text.to_owned();
    data_encoding::BASE64URL_NOPAD
        .decode(text.as_bytes())
        .unwrap()
}

fn request_ikm() -> [u8; 32] {
    std::array::from_fn(|i| 0xc0 + i as u8)
}

fn answer_ikm() -> [u8; 32] {
    std::array::from_fn(|i| 0xd0 + i as u8)
}

#[test]
fn every_device_derives_the_vectors_mailbox_key_from_the_account_key() {
    assert_eq!(
        MailboxKey::derive(&account()).public().to_vec(),
        hex(MAILBOX_KEY)
    );
}

#[test]
fn the_account_key_signs_the_vectors_record() {
    let record = MailboxRecord::sign(&account(), statement());
    assert_eq!(record.encode(), hex(RECORD));
    assert!(record.verify(&identity()));
    assert_eq!(record.mailbox_key, MailboxKey::derive(&account()).public());
}

#[test]
fn the_infos_bind_the_account_the_number_and_the_member() {
    assert_eq!(mailbox::request_info(&identity(), 2), hex(REQUEST_INFO));
    assert_eq!(
        mailbox::answer_info(&identity(), member().id()),
        hex(ANSWER_INFO)
    );
}

#[test]
fn the_core_seals_the_vectors_request_and_opens_it_with_the_mailbox_key() {
    let record = MailboxRecord::sign(&account(), statement());
    let sealed =
        mailbox::seal_request_with_ephemeral(&record, &hex(INVITATION), request_ikm()).unwrap();
    assert_eq!(sealed.to_vec(), hex(REQUEST));
    let opened =
        mailbox::open_request(&MailboxKey::derive(&account()), &identity(), 2, &sealed).unwrap();
    assert_eq!(opened, hex(INVITATION));
}

#[test]
fn the_core_seals_the_vectors_answer_and_the_member_opens_it() {
    let sealed = mailbox::seal_answer_with_ephemeral(
        &member().public(),
        &identity(),
        &answer_bytes(),
        answer_ikm(),
    )
    .unwrap();
    assert_eq!(sealed.to_vec(), hex(ANSWER));
    let opened = mailbox::open_answer(&member(), &identity(), &sealed).unwrap();
    assert_eq!(opened, answer_bytes());
}

#[test]
fn a_request_opens_under_no_other_account_or_number() {
    let sealed = hex(REQUEST);
    let key = MailboxKey::derive(&account());
    let other = RecoveryKey::from_code(&[0x43; 16]).public();
    assert_eq!(
        mailbox::open_request(&key, &other, 2, &sealed),
        Err(SealError::Open)
    );
    assert_eq!(
        mailbox::open_request(&key, &identity(), 3, &sealed),
        Err(SealError::Open)
    );
    let other_key = MailboxKey::derive(&SigningKey::from_bytes(&[0x12; 32]));
    assert_eq!(
        mailbox::open_request(&other_key, &identity(), 2, &sealed),
        Err(SealError::Open)
    );
}

#[test]
fn an_answer_opens_for_no_other_account_or_member() {
    let sealed = hex(ANSWER);
    let other = RecoveryKey::from_code(&[0x43; 16]).public();
    assert_eq!(
        mailbox::open_answer(&member(), &other, &sealed),
        Err(SealError::Open)
    );
    let stranger = MemberKey::from_secrets([0x01; 32], [0x02; 32]);
    assert_eq!(
        mailbox::open_answer(&stranger, &identity(), &sealed),
        Err(SealError::Open)
    );
}

#[test]
fn sealed_bytes_of_another_length_are_refused() {
    let key = MailboxKey::derive(&account());
    let mut long = hex(REQUEST);
    long.push(0);
    assert_eq!(
        mailbox::open_request(&key, &identity(), 2, &long),
        Err(SealError::Length)
    );
    let short = &hex(ANSWER)[..397];
    assert_eq!(
        mailbox::open_answer(&member(), &identity(), short),
        Err(SealError::Length)
    );
}

#[test]
fn what_does_not_fit_its_padding_is_not_sealed() {
    let record = MailboxRecord::sign(&account(), statement());
    assert_eq!(
        mailbox::seal_request(&record, &[0x02; 268]),
        Err(SealError::TooLong)
    );
    assert!(mailbox::seal_request(&record, &[0x02; 267]).is_ok());
    assert_eq!(
        mailbox::seal_answer(&member().public(), &identity(), &[0x01; 349]),
        Err(SealError::TooLong)
    );
}

#[test]
fn a_seal_draws_a_new_ephemeral_key_each_time() {
    let record = MailboxRecord::sign(&account(), statement());
    let one = mailbox::seal_request(&record, &hex(INVITATION)).unwrap();
    let two = mailbox::seal_request(&record, &hex(INVITATION)).unwrap();
    assert_ne!(one, two);
}

#[test]
fn a_mailbox_keys_debug_shows_no_secret() {
    let key = MailboxKey::derive(&account());
    let shown = format!("{key:?}");
    assert!(shown.contains("MailboxKey"));
    assert!(!shown.contains("secret"));
}
