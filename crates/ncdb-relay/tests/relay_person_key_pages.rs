//! RFC 0007, "Pages of person-key records" (NOC-1025): `person-keys`
//! answers in pages that each fit into one message, in person-key id
//! order, with the id of the last record read as `next`; a request without
//! a cursor gets the first page, and a space whose records fit into one
//! message gets one answer without `next`.

mod support;

use ncdb_core::change::Change;
use ncdb_core::membership::{self, Entry, PersonKeyEntry, Role, ShredEntry, SignOff};
use ncdb_relay::conformance::block_on;
use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::store::{PersonKeyId, PersonKeyRecord};
use ncdb_relay::wire::{self, MAX_MESSAGE};
use ncdb_relay::{Pushed, Relay};
use support::space::{Space, account, id, key};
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
/// persons, and a reader reads them; its last control change.
fn space_of(persons: u32) -> (Relay<SqliteStore>, TempDir, Space, Change) {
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
    (relay, dir, space, head)
}

#[test]
fn a_space_whose_records_fit_into_one_message_gets_one_answer_without_next() {
    let (relay, _dir, space, _) = space_of(3);
    let page = block_on(relay.person_keys_page(id(READER), space.space, None))
        .expect("the reader reads the records");
    let all: Vec<_> = (0..3).map(|n| record(&space, n)).collect();
    assert_eq!(page.records, all);
    assert_eq!(page.next, None);
}

#[test]
fn the_records_of_a_large_space_come_in_pages_that_each_fit_into_one_message() {
    let persons = 400;
    let (relay, _dir, space, _) = space_of(persons);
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
                // `next` is the last record read, which an erased key's
                // record may be: at or after the last record served.
                assert!(page.records.last().is_some_and(|r| next >= r.id));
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
    let (relay, _dir, space, _) = space_of(400);
    let page = block_on(relay.person_keys_page(id(READER), space.space, None))
        .expect("the reader reads the first page");
    let first: Vec<_> = (0..page.records.len() as u32)
        .map(|n| record(&space, n))
        .collect();
    assert_eq!(page.records, first);
    assert!(page.next.is_some());
}

/// Every page of `space` that `READER` is served, read one after the
/// other: each page's records, and its `next`.
fn pages(
    relay: &Relay<SqliteStore>,
    space: &Space,
) -> Vec<(Vec<PersonKeyRecord>, Option<PersonKeyId>)> {
    let mut pages = Vec::new();
    let mut after = None;
    loop {
        let page = block_on(relay.person_keys_page(id(READER), space.space, after))
            .expect("the reader reads a page");
        let answer = wire::person_keys(u64::MAX, space.space, &page.records, page.next);
        assert!(
            answer.len() <= MAX_MESSAGE,
            "a page of {} bytes",
            answer.len()
        );
        after = page.next;
        pages.push((page.records, page.next));
        if after.is_none() {
            return pages;
        }
    }
}

#[test]
fn the_records_of_erased_keys_are_left_out_of_every_page_and_one_may_end_a_page() {
    let persons = 400;
    let (relay, _dir, mut space, last) = space_of(persons);
    // The writer shreds every key whose number leaves 1 or 2 by 3, signed
    // off by its own account: provisional shreds, whose records the relay
    // keeps but serves to no member (NOC-962).
    let erased = |n: u32| !n.is_multiple_of(3);
    let mut shreds = Vec::new();
    let mut head = last;
    for n in (0..persons).filter(|n| erased(*n)) {
        let sign_off = SignOff::sign(&account(), space.space, person(n), id(WRITER));
        let entry = Entry::Shred(ShredEntry {
            person_key: person(n),
            sign_off,
        });
        let shred = space.write(WRITER, entry, &[&head]);
        head = shred.clone();
        shreds.push(shred);
    }
    for chunk in shreds.chunks(32) {
        let frames = chunk.iter().map(|c| c.bytes().to_vec()).collect();
        let pushed = block_on(relay.push(id(WRITER), space.space, frames)).results;
        assert!(
            pushed.iter().all(|p| matches!(p, Pushed::Accepted(_))),
            "{pushed:?}"
        );
    }

    let pages = pages(&relay, &space);
    let served: Vec<_> = pages
        .iter()
        .flat_map(|(records, _)| records.clone())
        .collect();
    let kept: Vec<_> = (0..persons)
        .filter(|n| !erased(*n))
        .map(|n| record(&space, n))
        .collect();
    assert_eq!(
        served, kept,
        "the records of kept keys, once each, in id order"
    );
    assert!(pages.len() > 1, "{} page", pages.len());
    for window in pages.windows(2) {
        let (records, next) = &window[0];
        let next = next.expect("a page before the last names next");
        let last = records.last().expect("a page holds a record").id;
        assert!(
            next >= last,
            "next is the last record read, at or after the last served"
        );
        let first_after = window[1].0.first().expect("a record").id;
        assert!(first_after > next, "the next page starts after next");
    }
    assert!(
        pages
            .iter()
            .any(|(records, next)| next.is_some() && *next != records.last().map(|r| r.id)),
        "a page that an erased key's record ends"
    );
}
