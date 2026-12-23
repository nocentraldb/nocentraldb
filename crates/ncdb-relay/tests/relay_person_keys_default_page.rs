//! `RelayStore::person_keys_after`'s default (NOC-1025): a backend that
//! implements only `person_keys`, as one written before pages does, still
//! serves pages of `person-keys`, in id order, after an id or from the
//! first, at most `limit` records.

mod support;

use ncdb_core::ids::{MemberId, SpaceId};
use ncdb_relay::conformance::block_on;
use ncdb_relay::store::{PersonKeyId, PersonKeyPut, PersonKeyRecord, PutOutcome, RelayStore};
use support::TempDir;
use support::counting::Counting;

fn record(id: u8) -> PersonKeyRecord {
    PersonKeyRecord {
        id: PersonKeyId([id; 16]),
        generation: 1,
        writer: MemberId([id; 32]),
        wrapped: vec![id; 48],
        signature: vec![id; 64],
    }
}

#[test]
fn a_backend_without_its_own_page_reads_pages_through_person_keys() {
    let dir = TempDir::new();
    let store = Counting::new(dir.store());
    let space = SpaceId([1; 16]);
    let puts = [5, 1, 3, 7]
        .map(|id| PersonKeyPut {
            record: record(id),
            replaces: None,
        })
        .into();
    assert!(matches!(
        block_on(store.put_person_keys(space, puts)),
        Ok(PutOutcome::Stored)
    ));
    let page = |after: Option<u8>, limit| {
        block_on(store.person_keys_after(space, after.map(|id| PersonKeyId([id; 16])), limit))
            .expect("a page")
    };
    assert_eq!(page(None, 2), [record(1), record(3)]);
    assert_eq!(page(Some(3), 2), [record(5), record(7)]);
    assert_eq!(page(Some(2), 9), [record(3), record(5), record(7)]);
    assert!(page(Some(7), 2).is_empty());
}
