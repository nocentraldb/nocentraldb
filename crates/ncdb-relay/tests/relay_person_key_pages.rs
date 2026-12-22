//! RFC 0007, "Pages of person-key records" (NOC-1025): `person-keys`
//! answers in pages that each fit into one message, in person-key id
//! order, with the id of the last record read as `next`; a request without
//! a cursor gets the first page, and a space whose records fit into one
//! message gets one answer without `next`.

mod support;

use ncdb_core::change::Change;
use ncdb_core::membership::{self, Entry, PersonKeyEntry, Role};
use ncdb_relay::conformance::block_on;
use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::store::{PersonKeyId, PersonKeyRecord};
use ncdb_relay::wire::{self, MAX_MESSAGE};
use ncdb_relay::{Pushed, Relay};
use support::space::{Space, id, key};
use support::{TempDir, relay};

const CREATOR: u8 = 0;
const WRITER: u8 = 1;
const READER: u8 = 2;

/// The person-key id of person `n`.
fn person(n: u32) -> [u8; 16] {
    let mut id = [0x50; 16];
    id[..4].copy_from_slice(&n.to_be_bytes());
    id
}

/// A wrapped key about as long as the core's (RFC 0003).
fn wrapped(n: u32, generation: u64) -> Vec<u8> {
    let mut bytes = n.to_be_bytes().to_vec();
    bytes.extend(generation.to_be_bytes());
    bytes.resize(72, 0xaa);
    bytes
}

fn record(space: &Space, n: u32) -> PersonKeyRecord {
    let generation = space.first_generation;
    let wrapped = wrapped(n, generation);
    let signature =
        membership::sign_record(&key(WRITER), space.space, person(n), generation, &wrapped);
    PersonKeyRecord {
        id: PersonKeyId(person(n)),
        generation,
        writer: id(WRITER),
        wrapped,
        signature: signature.to_vec(),
    }
}

/// A space where the writer announced and put the records of `persons`
/// persons, and a reader reads them.
fn space_of(persons: u32) -> (Relay<SqliteStore>, TempDir, Space) {
    let (relay, dir) = relay();
    let mut space = Space::new(CREATOR);
    let genesis = space.genesis.clone();
    let writer = space.add(CREATOR, WRITER, Role::Writer, &[&genesis]);
    let reader = space.add(CREATOR, READER, Role::Reader, &[&writer]);
    let frames = [&genesis, &writer, &reader]
        .iter()
        .map(|c| c.bytes().to_vec())
        .collect();
    let pushed = block_on(relay.push(id(CREATOR), space.space, frames)).results;
    assert!(pushed.iter().all(|p| matches!(p, Pushed::Accepted(_))));
    let mut head: Change = reader;
    let mut entries = Vec::new();
    for n in 0..persons {
        let generation = space.first_generation;
        let entry = PersonKeyEntry {
            person_key: person(n),
            commitment: [0xc0; 32],
            generation,
            record_hash: membership::record_hash(&wrapped(n, generation)),
        };
        head = space.write(WRITER, Entry::PersonKey(entry), &[&head]);
        entries.push(head.clone());
    }
    for chunk in entries.chunks(32) {
        let frames = chunk.iter().map(|c| c.bytes().to_vec()).collect();
        let pushed = block_on(relay.push(id(WRITER), space.space, frames)).results;
        assert!(pushed.iter().all(|p| matches!(p, Pushed::Accepted(_))));
    }
    let records = (0..persons).map(|n| record(&space, n)).collect();
    block_on(relay.put_person_keys(id(WRITER), space.space, records))
        .expect("the relay stores the records");
    (relay, dir, space)
}

#[test]
fn a_space_whose_records_fit_into_one_message_gets_one_answer_without_next() {
    let (relay, _dir, space) = space_of(3);
    let page = block_on(relay.person_keys_page(id(READER), space.space, None))
        .expect("the reader reads the records");
    let all: Vec<_> = (0..3).map(|n| record(&space, n)).collect();
    assert_eq!(page.records, all);
    assert_eq!(page.next, None);
}

#[test]
fn the_records_of_a_large_space_come_in_pages_that_each_fit_into_one_message() {
    let persons = 400;
    let (relay, _dir, space) = space_of(persons);
    let mut after = None;
    let mut read = Vec::new();
    let mut pages = 0;
    loop {
        let page = block_on(relay.person_keys_page(id(READER), space.space, after))
            .expect("the reader reads a page");
        let answer = wire::person_keys(u64::MAX, space.space, &page.records, page.next);
        assert!(
            answer.len() <= MAX_MESSAGE,
            "a page of {} bytes",
            answer.len()
        );
        assert!(!page.records.is_empty(), "a page without records");
        pages += 1;
        read.extend(page.records.iter().cloned());
        match page.next {
            Some(next) => {
                assert_eq!(Some(next), page.records.last().map(|r| r.id));
                after = Some(next);
            }
            None => break,
        }
    }
    assert!(pages > 1, "{pages} page");
    let all: Vec<_> = (0..persons).map(|n| record(&space, n)).collect();
    assert_eq!(read, all, "every record once, in person-key id order");
}

#[test]
fn a_request_without_a_cursor_gets_the_first_page_and_a_next() {
    let (relay, _dir, space) = space_of(400);
    let page = block_on(relay.person_keys_page(id(READER), space.space, None))
        .expect("the reader reads the first page");
    let first: Vec<_> = (0..page.records.len() as u32)
        .map(|n| record(&space, n))
        .collect();
    assert_eq!(page.records, first);
    assert!(page.next.is_some());
}
