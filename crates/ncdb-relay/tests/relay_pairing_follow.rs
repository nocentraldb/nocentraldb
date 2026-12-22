//! RFC 0019, "Who reads and who posts": who follows an account's pairing
//! mailbox, and which accounts have one. A device follows with its member
//! certificate and the mailbox record; the relay checks from public data
//! only that the certificate is the connection's, of a device, signed under
//! a statement no lower than the highest the relay has seen, and that the
//! record carries that statement and verifies. The relay keeps the record
//! with the highest statement number, and only for an account it serves.

mod support;

use ncdb_core::change::Change;
use ncdb_core::membership::{Certificate, MemberKind};
use ncdb_relay::conformance::block_on;
use ncdb_relay::store::{Admitted, RelayStore};
use ncdb_relay::{ErrorCode, Relay};
use support::genesis::genesis_of;
use support::mailbox::{
    LIFE, START, account_key, agent, device, identity, member, record, relay, set_now,
    stranger_relay,
};
use support::push_one;
use support::space::key;

const PHONE: u8 = 1;
const LAPTOP: u8 = 2;

#[test]
fn a_device_of_the_account_follows_and_its_record_is_kept() {
    let (relay, _dir) = relay();
    assert_eq!(
        block_on(relay.mailbox(identity())),
        Err(ErrorCode::UnknownMailbox)
    );
    let followed = block_on(relay.follow_mailbox(
        member(PHONE),
        &device(PHONE, 1).encode(),
        &record(1).encode(),
    ));
    assert_eq!(followed, Ok(identity()));
    assert_eq!(block_on(relay.mailbox(identity())), Ok(record(1).encode()));
}

#[test]
fn a_newer_record_replaces_the_older_and_an_older_one_does_not() {
    let (relay, _dir) = relay();
    let follow = |who, number| {
        block_on(relay.follow_mailbox(
            member(who),
            &device(who, number).encode(),
            &record(number).encode(),
        ))
    };
    assert_eq!(follow(LAPTOP, 2), Ok(identity()));
    assert_eq!(follow(PHONE, 1), Ok(identity()));
    assert_eq!(block_on(relay.mailbox(identity())), Ok(record(2).encode()));
}

#[test]
fn a_certificate_of_another_member_is_not_allowed() {
    let (relay, _dir) = relay();
    let followed = block_on(relay.follow_mailbox(
        member(LAPTOP),
        &device(PHONE, 1).encode(),
        &record(1).encode(),
    ));
    assert_eq!(followed, Err(ErrorCode::NotAllowed));
}

#[test]
fn an_agent_does_not_follow() {
    let (relay, _dir) = relay();
    let followed =
        block_on(relay.follow_mailbox(member(PHONE), &agent(PHONE).encode(), &record(1).encode()));
    assert_eq!(followed, Err(ErrorCode::NotAllowed));
}

#[test]
fn a_certificate_without_a_statement_is_not_allowed() {
    let (relay, _dir) = relay();
    let bare = Certificate::sign(&account_key(1), key(PHONE).id(), MemberKind::Device);
    let followed =
        block_on(relay.follow_mailbox(member(PHONE), &bare.encode(), &record(1).encode()));
    assert_eq!(followed, Err(ErrorCode::NotAllowed));
}

#[test]
fn a_certificate_the_account_key_did_not_sign_is_not_allowed() {
    let (relay, _dir) = relay();
    let mut forged = device(PHONE, 1);
    forged.signature[0] ^= 1;
    let followed =
        block_on(relay.follow_mailbox(member(PHONE), &forged.encode(), &record(1).encode()));
    assert_eq!(followed, Err(ErrorCode::NotAllowed));
}

#[test]
fn a_record_of_another_statement_or_badly_signed_is_not_allowed() {
    let (relay, _dir) = relay();
    let followed = block_on(relay.follow_mailbox(
        member(PHONE),
        &device(PHONE, 1).encode(),
        &record(2).encode(),
    ));
    assert_eq!(followed, Err(ErrorCode::NotAllowed));
    let mut forged = record(1);
    forged.mailbox_key[0] ^= 1;
    let followed =
        block_on(relay.follow_mailbox(member(PHONE), &device(PHONE, 1).encode(), &forged.encode()));
    assert_eq!(followed, Err(ErrorCode::NotAllowed));
    assert_eq!(
        block_on(relay.mailbox(identity())),
        Err(ErrorCode::UnknownMailbox)
    );
}

#[test]
fn bytes_that_are_no_certificate_or_record_are_malformed() {
    let (relay, _dir) = relay();
    let certificate = device(PHONE, 1).encode();
    let followed = block_on(relay.follow_mailbox(member(PHONE), &[0xA0], &record(1).encode()));
    assert_eq!(followed, Err(ErrorCode::Malformed));
    let followed = block_on(relay.follow_mailbox(member(PHONE), &certificate, &[0x01]));
    assert_eq!(followed, Err(ErrorCode::Malformed));
}

#[test]
fn a_lost_device_is_shut_out_once_the_relay_saw_the_next_statement() {
    let (relay, _dir) = relay();
    // The relay sees statement 2 in a new device's genesis.
    let genesis: Change = genesis_of(LAPTOP, device(LAPTOP, 2), [2; 16]);
    let pushed = push_one(&relay, LAPTOP, &genesis);
    assert!(matches!(pushed, ncdb_relay::Pushed::Accepted(1)));
    let followed = block_on(relay.follow_mailbox(
        member(PHONE),
        &device(PHONE, 1).encode(),
        &record(1).encode(),
    ));
    assert_eq!(followed, Err(ErrorCode::NotAllowed));
}

#[test]
fn a_relay_keeps_no_mailbox_for_an_account_it_does_not_serve() {
    let (relay, _dir) = stranger_relay();
    let followed = block_on(relay.follow_mailbox(
        member(PHONE),
        &device(PHONE, 1).encode(),
        &record(1).encode(),
    ));
    assert_eq!(followed, Err(ErrorCode::UnknownMailbox));
    assert_eq!(
        block_on(relay.mailbox(identity())),
        Err(ErrorCode::UnknownMailbox)
    );
    assert_eq!(
        block_on(relay.wait_pairing(member(PHONE), identity())).map_err(|e| e.code),
        Err(ErrorCode::UnknownMailbox)
    );
}

#[test]
fn an_account_with_a_member_in_a_space_the_relay_holds_is_served() {
    let (listing, dir) = relay();
    let pushed = push_one(
        &listing,
        LAPTOP,
        &genesis_of(LAPTOP, device(LAPTOP, 1), [3; 16]),
    );
    assert!(matches!(pushed, ncdb_relay::Pushed::Accepted(1)));
    // The same storage, under a relay that lists no account.
    let mut config = listing.config().clone();
    config.allowed_accounts.clear();
    let relay = Relay::new(dir.store(), config);
    let followed = block_on(relay.follow_mailbox(
        member(PHONE),
        &device(PHONE, 1).encode(),
        &record(1).encode(),
    ));
    assert_eq!(followed, Ok(identity()));
}

#[test]
fn an_account_whose_admission_holds_is_served() {
    let (relay, _dir) = stranger_relay();
    let admitted = Admitted {
        until: START / 1000 + 60,
        spaces: 1,
        key: [0x0A; 32],
        file_bytes: None,
    };
    block_on(relay.store().admit(identity(), admitted)).unwrap();
    assert_eq!(
        block_on(relay.wait_pairing(member(PHONE), identity())).map(|posted| posted.until),
        Ok(START + LIFE)
    );
    // Once it lapsed, the account is no longer served by it.
    set_now(START + 61_000);
    assert_eq!(
        block_on(relay.wait_pairing(member(LAPTOP), identity())).map_err(|e| e.code),
        Err(ErrorCode::UnknownMailbox)
    );
}
