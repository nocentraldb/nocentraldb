//! RFC 0015, "Stored file bytes", and RFC 0022, "Cost and quota": the
//! relay counts each space's stored file bytes, and the stored bytes of
//! the spaces an identity created, against the identity's `fileBytes`:
//! from its admission of version 2, or else the operator's configuration
//! (`NCDB_FILE_BYTES`); with neither, there is no limit. A commit or a
//! copy that would take the count above it is `file_quota`; reading a
//! file never is.

mod support;

use std::collections::BTreeSet;

use ed25519_dalek::SigningKey;
use ncdb_core::admission::Admission;
use ncdb_core::membership::Role;
use ncdb_relay::conformance::block_on;
use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::{Config, ErrorCode, FilePut, Granted, Pushed, Relay};
use support::files::Sealed;
use support::space::{Space, account, id};
use support::{TempDir, config, push_one};

const RELAY_ID: [u8; 16] = [0x0e; 16];
const NOW: u64 = 1_700_000_000;

/// The simulated account's identity: its account key, as it has no
/// statement.
fn identity() -> [u8; 32] {
    account().verifying_key().to_bytes()
}

fn admission_key() -> SigningKey {
    SigningKey::from_bytes(&[0x5a; 32])
}

/// A relay with `file_bytes` as the operator's limit, a space of 0 in which
/// 1 writes, and a second space of 0.
fn relay(file_bytes: Option<u64>) -> (Relay<SqliteStore>, Space, Space, TempDir) {
    let dir = TempDir::new();
    let mut config: Config = config();
    config.file_bytes = file_bytes;
    config.admission_keys = BTreeSet::from([admission_key().verifying_key().to_bytes()]);
    let relay = Relay::new(dir.store(), config);
    let mut space = Space::new(0);
    assert_eq!(push_one(&relay, 0, &space.genesis), Pushed::Accepted(1));
    let genesis = space.genesis.clone();
    let writer = space.add(0, 1, Role::Writer, &[&genesis]);
    assert_eq!(push_one(&relay, 0, &writer), Pushed::Accepted(2));
    let other = Space::with_nonce(0, [0x77; 16]);
    assert_eq!(push_one(&relay, 0, &other.genesis), Pushed::Accepted(1));
    (relay, space, other, dir)
}

/// Uploads all of `file` into `space` as member 1, then commits it.
fn store(relay: &Relay<SqliteStore>, space: &Space, file: &Sealed) -> Result<(), ErrorCode> {
    let granted = block_on(relay.file_upload(
        id(1),
        space.space,
        file.id,
        file.size(),
        file.hashes.clone(),
    ))?;
    if let Granted::Parts(parts) = granted {
        for part in parts {
            let bytes = file.part(part.n);
            assert_eq!(
                block_on(relay.put_part(part.token, bytes)).unwrap(),
                FilePut::Stored
            );
        }
    }
    block_on(relay.file_commit(id(1), space.space, file.id))
}

#[test]
fn without_a_limit_every_commit_holds_and_is_counted() {
    let (relay, space, _, _dir) = relay(None);
    store(&relay, &space, &Sealed::new(1000, 1)).unwrap();
    store(&relay, &space, &Sealed::new(500, 2)).unwrap();
    assert_eq!(block_on(relay.file_usage(identity())).unwrap(), 1500);
    assert_eq!(block_on(relay.space_file_bytes(space.space)).unwrap(), 1500);
}

#[test]
fn the_operators_limit_refuses_a_commit_above_it() {
    let (relay, space, _, _dir) = relay(Some(1500));
    store(&relay, &space, &Sealed::new(1000, 1)).unwrap();
    let over = Sealed::new(501, 2);
    assert_eq!(store(&relay, &space, &over), Err(ErrorCode::FileQuota));
    // Up to the limit holds; the refused upload waits and commits later
    // once the limit allows it.
    store(&relay, &space, &Sealed::new(500, 3)).unwrap();
    assert_eq!(block_on(relay.file_usage(identity())).unwrap(), 1500);
    assert_eq!(
        block_on(relay.file_commit(id(1), space.space, over.id)),
        Err(ErrorCode::FileQuota)
    );
}

#[test]
fn the_admissions_limit_wins_over_the_operators() {
    let (relay, space, _, _dir) = relay(Some(100));
    let admission = Admission::sign_with_file_bytes(
        &admission_key(),
        RELAY_ID.to_vec(),
        identity(),
        NOW + 60,
        5,
        2000,
    );
    block_on(relay.admit(&RELAY_ID, &admission.encode())).unwrap();
    store(&relay, &space, &Sealed::new(1500, 1)).unwrap();
    assert_eq!(
        store(&relay, &space, &Sealed::new(501, 2)),
        Err(ErrorCode::FileQuota)
    );
}

/// A later admission of version 1 leaves the limit of version 2 in force,
/// so the operator's lower limit does not apply again (Carsten,
/// 2026-12-19, NOC-1002).
#[test]
fn a_version_1_after_a_version_2_keeps_the_admissions_limit() {
    let (relay, space, _, _dir) = relay(Some(100));
    let key = admission_key();
    let limited =
        Admission::sign_with_file_bytes(&key, RELAY_ID.to_vec(), identity(), NOW + 60, 5, 2000);
    block_on(relay.admit(&RELAY_ID, &limited.encode())).unwrap();
    let renewed = Admission::sign(&key, RELAY_ID.to_vec(), identity(), NOW + 120, 5);
    block_on(relay.admit(&RELAY_ID, &renewed.encode())).unwrap();
    store(&relay, &space, &Sealed::new(1500, 1)).unwrap();
    assert_eq!(
        store(&relay, &space, &Sealed::new(501, 2)),
        Err(ErrorCode::FileQuota)
    );
}

#[test]
fn a_copy_counts_against_the_target_spaces_identity() {
    let (relay, space, other, _dir) = relay(Some(1500));
    let file = Sealed::new(1000, 1);
    store(&relay, &space, &file).unwrap();
    let copy = block_on(relay.file_copy(id(0), space.space, other.space, file.id));
    // Both spaces are the same identity's: 2000 bytes would exceed 1500.
    assert_eq!(copy, Err(ErrorCode::FileQuota));
    assert_eq!(block_on(relay.space_file_bytes(other.space)).unwrap(), 0);
}

#[test]
fn over_the_limit_a_member_still_fetches_every_file() {
    let (relay, space, _, _dir) = relay(Some(1000));
    let file = Sealed::new(1000, 1);
    store(&relay, &space, &file).unwrap();
    assert_eq!(
        store(&relay, &space, &Sealed::new(1, 2)),
        Err(ErrorCode::FileQuota)
    );
    let (token, size) = block_on(relay.file_fetch(id(1), space.space, file.id)).unwrap();
    assert_eq!(size, 1000);
    let read = block_on(relay.read_file(token, 0, None)).unwrap();
    assert_eq!(read.map(|(bytes, _)| bytes), Some(file.bytes));
}
