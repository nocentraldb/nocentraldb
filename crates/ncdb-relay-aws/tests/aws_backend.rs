//! What the AWS backend does beyond the conformance suite (RFC 0007, "The
//! AWS backend"; NOC-270): where a frame is kept by its size, the orphan a
//! failed append leaves in S3 and the sweep that deletes it, a sweep that
//! resumes across runs (NOC-293), appends from
//! several handles with frames on both sides of the line, the reserved
//! epoch item, the limit of one transaction for an append and for a put
//! of person-key records (NOC-1060), and the pairing mailbox's TTL
//! and its eight places under opens from several handles (RFC 0019, "In
//! the backend"; NOC-731). Ignored unless an AWS
//! Emulator runs on this machine (docs/aws-emulator.md); the CI job
//! `aws-emulator` runs them.

#[path = "backend/fresh.rs"]
mod fresh;

use std::thread;

use aws_sdk_dynamodb::types::AttributeValue;
use fresh::{Aws, fresh};
use ncdb_core::change::Kind;
use ncdb_core::ids::{ChangeId, MemberId, SpaceId};
use ncdb_relay::conformance::{Backend, block_on};
use ncdb_relay::store::pairing::{MAILBOX_PLACES, NewPairing, Opened, PairingStore, RequestId};
use ncdb_relay::store::{
    AppendOutcome, Effect, MemberRecord, NewEntry, PersonKeyId, PersonKeyPut, PersonKeyRecord,
    PutOutcome, RelayStore,
};
use ncdb_relay_aws::{EPOCH_ITEM, INLINE_LIMIT, SWEEP_ITEM, SweepBudget, SweepOutcome, frame_key};

fn space(n: u8) -> SpaceId {
    SpaceId([n; 16])
}

/// A change with id `n` and a frame of `size` bytes, at least 4, that tells
/// it apart.
fn entry(n: u32, size: usize) -> NewEntry {
    assert!(size >= 4, "a frame of the tests holds its change number");
    let mut change = [0xC1; 32];
    change[..4].copy_from_slice(&n.to_be_bytes());
    let mut frame = vec![n as u8; size];
    frame[..4].copy_from_slice(&n.to_be_bytes());
    NewEntry {
        change: ChangeId(change),
        accepted_at: 1_700_000_000_000 + u64::from(n),
        author: MemberId([7; 32]),
        kind: Kind::SEALED,
        frame,
    }
}

/// Whether the bucket holds an object under `key`.
fn object_exists(aws: &Aws, key: &str) -> bool {
    let s3 = aws.s3();
    let result = aws
        .runtime
        .block_on(s3.head_object().bucket(&aws.names.bucket).key(key).send());
    match result {
        Ok(_) => true,
        Err(error) if error.as_service_error().is_some_and(|e| e.is_not_found()) => false,
        Err(error) => panic!("the bucket answers: {error:?}"),
    }
}

/// The raw `log` item at `position` of `space`.
fn log_item(
    aws: &Aws,
    space: SpaceId,
    position: u64,
) -> std::collections::HashMap<String, AttributeValue> {
    let db = aws.db();
    let out = aws
        .runtime
        .block_on(
            db.get_item()
                .table_name(&aws.names.log)
                .key("space", AttributeValue::B(space.0.to_vec().into()))
                .key("position", AttributeValue::N(position.to_string()))
                .consistent_read(true)
                .send(),
        )
        .expect("the log answers");
    out.item.expect("a log item")
}

#[test]
#[ignore = "needs the AWS Emulator"]
fn a_frame_above_8_kib_goes_to_s3_and_one_of_8_kib_stays_inline() {
    let aws = fresh();
    let store = aws.connect();
    let (at_line, above) = (entry(1, INLINE_LIMIT), entry(2, INLINE_LIMIT + 1));
    let outcome = block_on(store.append(space(1), 0, vec![at_line.clone(), above.clone()], vec![]));
    assert_eq!(outcome.unwrap(), AppendOutcome::Appended { head: 2 });

    let inline = log_item(&aws, space(1), 1);
    assert!(inline.contains_key("frame"));
    assert!(!inline.contains_key("frame_key"));
    assert!(!object_exists(&aws, &frame_key(space(1), at_line.change)));

    let in_s3 = log_item(&aws, space(1), 2);
    assert!(!in_s3.contains_key("frame"));
    let key = frame_key(space(1), above.change);
    assert_eq!(
        in_s3.get("frame_key").and_then(|v| v.as_s().ok()),
        Some(&key)
    );
    assert_eq!(
        in_s3
            .get("size")
            .and_then(|v| v.as_n().ok())
            .map(String::as_str),
        Some("8193")
    );
    assert!(object_exists(&aws, &key));

    let read = block_on(store.read(space(1), 0, 10)).unwrap();
    assert_eq!(read[0].frame, at_line.frame);
    assert_eq!(read[1].frame, above.frame);
    // A bounded read counts the size of a frame in S3 without loading it.
    let bounded = block_on(store.read_bounded(space(1), 0, 10, 9_000)).unwrap();
    assert_eq!(bounded.len(), 1);
}

#[test]
#[ignore = "needs the AWS Emulator"]
fn a_failed_append_leaves_an_orphan_in_s3_which_the_sweep_deletes() {
    let aws = fresh();
    let store = aws.connect();
    let (first, lost, kept) = (
        entry(1, 10),
        entry(2, INLINE_LIMIT * 2),
        entry(3, INLINE_LIMIT * 3),
    );
    block_on(store.append(space(1), 0, vec![first], vec![])).unwrap();
    // The frame goes to S3 before the transaction, which fails on the head.
    let outcome = block_on(store.append(space(1), 0, vec![lost.clone()], vec![])).unwrap();
    assert_eq!(outcome, AppendOutcome::HeadMoved(1));
    let orphan = frame_key(space(1), lost.change);
    assert!(object_exists(&aws, &orphan), "the frame was written first");
    assert_eq!(block_on(store.find(space(1), lost.change)).unwrap(), None);
    assert_eq!(block_on(store.read(space(1), 0, 10)).unwrap().len(), 1);

    let outcome = block_on(store.append(space(1), 1, vec![kept.clone()], vec![])).unwrap();
    assert_eq!(outcome, AppendOutcome::Appended { head: 2 });
    let held = frame_key(space(1), kept.change);

    // A sweep keeps an object younger than its cutoff, orphan or not.
    assert_eq!(block_on(store.sweep_orphans(0)).unwrap(), 0);
    assert!(object_exists(&aws, &orphan));
    // A sweep with the cutoff after both objects deletes the orphan only.
    let later = now_ms() + 60_000;
    assert_eq!(block_on(store.sweep_orphans(later)).unwrap(), 1);
    assert!(!object_exists(&aws, &orphan));
    assert!(object_exists(&aws, &held));
    let read = block_on(store.read(space(1), 0, 10)).unwrap();
    assert_eq!(read[1].frame, kept.frame);
}

/// Writes an object under `frames/` that no change holds: what a failed
/// append leaves behind.
fn put_orphan(aws: &Aws, key: &str) {
    let s3 = aws.s3();
    aws.runtime
        .block_on(
            s3.put_object()
                .bucket(&aws.names.bucket)
                .key(key)
                .body(vec![0u8; 16].into())
                .send(),
        )
        .expect("the orphan is written");
}

#[test]
#[ignore = "needs the AWS Emulator"]
fn a_sweep_that_visits_fewer_objects_than_the_bucket_holds_resumes_until_its_pass_completes() {
    // NOC-293: a run of the Lambda stops before its timeout; the next run
    // continues where it stopped, so a pass finishes however many frames
    // the bucket holds. A budget of a few objects stands in for 29 seconds.
    let aws = fresh();
    let store = aws.connect();
    let kept = entry(1, INLINE_LIMIT * 2);
    block_on(store.append(space(1), 0, vec![kept.clone()], vec![])).unwrap();
    let held = frame_key(space(1), kept.change);
    let orphans: Vec<String> = (10..17u32)
        .map(|n| frame_key(space(2), entry(n, 4).change))
        .collect();
    for key in &orphans {
        put_orphan(&aws, key);
    }
    let cutoff = now_ms() + 60_000;
    let start = now_ms();
    let budget = SweepBudget::visits(3);

    let mut deleted = 0;
    let mut runs = 0;
    loop {
        runs += 1;
        assert!(runs <= 4, "8 objects at 3 a run take 3 runs");
        let run = block_on(store.sweep_orphans_run(cutoff, start, budget)).unwrap();
        assert!(run.visited <= 3, "a run visits at most its budget");
        deleted += run.deleted;
        match run.outcome {
            SweepOutcome::Paused => continue,
            SweepOutcome::Completed => break,
            SweepOutcome::Skipped => panic!("a pass with a cursor never skips"),
        }
    }
    assert_eq!(runs, 3);
    assert_eq!(deleted, 7);
    for key in &orphans {
        assert!(!object_exists(&aws, key), "{key} is swept");
    }
    assert!(object_exists(&aws, &held), "a change's frame is kept");

    // A completed pass is not started again within the day; a day later
    // a new pass runs from the start.
    let hour = 60 * 60 * 1000;
    let soon = block_on(store.sweep_orphans_run(cutoff, start + hour, budget)).unwrap();
    assert_eq!(soon.outcome, SweepOutcome::Skipped);
    assert_eq!((soon.visited, soon.deleted), (0, 0));
    let next_day = block_on(store.sweep_orphans_run(cutoff, start + 24 * hour, budget)).unwrap();
    assert_eq!(next_day.outcome, SweepOutcome::Completed);
    assert_eq!((next_day.visited, next_day.deleted), (1, 0));
    // The cursor is the reserved item SWEEP_ITEM in `spaces`, which no
    // space id can be.
    assert_eq!(SWEEP_ITEM, b"sweep");
    assert_eq!(block_on(store.head(space(1))).unwrap(), Some(1));
}

fn now_ms() -> u64 {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("a clock after 1970");
    since.as_millis() as u64
}

#[test]
#[ignore = "needs the AWS Emulator"]
fn concurrent_appends_with_frames_on_both_sides_of_the_line_stay_dense_and_exact() {
    const HANDLES: u32 = 4;
    const EACH: u32 = 8;
    let aws = fresh();
    let size = |n: u32| {
        if n.is_multiple_of(3) {
            INLINE_LIMIT + n as usize
        } else {
            n as usize * 10
        }
    };
    thread::scope(|scope| {
        for handle in 0..HANDLES {
            let aws = &aws;
            scope.spawn(move || {
                let store = aws.connect();
                for i in 0..EACH {
                    let n = handle * EACH + i + 1;
                    let mut head = block_on(store.head(space(1))).unwrap().unwrap_or(0);
                    loop {
                        let new = vec![entry(n, size(n))];
                        match block_on(store.append(space(1), head, new, vec![])).unwrap() {
                            AppendOutcome::HeadMoved(actual) => head = actual,
                            AppendOutcome::Appended { .. } => break,
                            other => panic!("{other:?}"),
                        }
                    }
                }
            });
        }
    });
    let read = block_on(aws.connect().read(space(1), 0, u32::MAX)).unwrap();
    let total = u64::from(HANDLES * EACH);
    let positions: Vec<u64> = read.iter().map(|e| e.position).collect();
    assert_eq!(positions, (1..=total).collect::<Vec<_>>());
    let mut seen: Vec<u32> = Vec::new();
    for got in &read {
        let n = u32::from_be_bytes(got.change.0[..4].try_into().unwrap());
        assert_eq!(
            got.frame,
            entry(n, size(n)).frame,
            "the frame of change {n}"
        );
        seen.push(n);
    }
    seen.sort();
    assert_eq!(seen, (1..=HANDLES * EACH).collect::<Vec<_>>());
}

#[test]
#[ignore = "needs the AWS Emulator"]
fn the_epoch_is_one_reserved_item_in_spaces() {
    let aws = fresh();
    let store = aws.connect();
    let epoch_item = || {
        let db = aws.db();
        let out = aws
            .runtime
            .block_on(
                db.get_item()
                    .table_name(&aws.names.spaces)
                    .key("space", AttributeValue::B(EPOCH_ITEM.to_vec().into()))
                    .consistent_read(true)
                    .send(),
            )
            .expect("spaces answers");
        out.item
            .and_then(|item| item.get("epoch").cloned())
            .and_then(|epoch| epoch.as_b().ok().map(|b| b.as_ref().to_vec()))
    };
    let first = block_on(store.epoch()).unwrap();
    assert_eq!(epoch_item(), Some(first.0.to_vec()));
    let second = block_on(store.new_epoch()).unwrap();
    assert_eq!(epoch_item(), Some(second.0.to_vec()));
    // The reserved item is no space: a space's head is untouched by it.
    block_on(store.append(space(1), 0, vec![entry(1, 8)], vec![])).unwrap();
    assert_eq!(block_on(store.head(space(1))).unwrap(), Some(1));
    assert_eq!(block_on(store.epoch()).unwrap(), second);
}

#[test]
#[ignore = "needs the AWS Emulator"]
fn an_append_beyond_one_transaction_fails_and_appends_nothing() {
    let aws = fresh();
    let store = aws.connect();
    // 2 × 49 + 1 = 99 items fit one transaction; one effect more does not.
    let entries: Vec<NewEntry> = (1..=49).map(|n| entry(n, 8)).collect();
    let effect = Effect::Member(MemberRecord {
        member: MemberId([1; 32]),
        current: true,
        state: vec![1],
    });
    let too_many = block_on(store.append(
        space(1),
        0,
        entries.clone(),
        vec![
            effect.clone(),
            Effect::Member(MemberRecord {
                member: MemberId([2; 32]),
                current: true,
                state: vec![1],
            }),
        ],
    ));
    assert!(too_many.is_err(), "{too_many:?}");
    assert_eq!(block_on(store.head(space(1))).unwrap(), None);
    let fits = block_on(store.append(space(1), 0, entries, vec![effect])).unwrap();
    assert_eq!(fits, AppendOutcome::Appended { head: 49 });
}

/// `n` new person-key records, none replacing a stored one.
fn person_key_puts(n: u16) -> Vec<PersonKeyPut> {
    (0..n)
        .map(|i| {
            let mut id = [0xB1; 16];
            id[..2].copy_from_slice(&i.to_be_bytes());
            PersonKeyPut {
                record: PersonKeyRecord {
                    id: PersonKeyId(id),
                    generation: 1,
                    writer: MemberId([1; 32]),
                    wrapped: vec![9; 72],
                    signature: vec![5; 64],
                },
                replaces: None,
            }
        })
        .collect()
}

/// A put of person-key records is one transaction: 100 records fit, which
/// is as many as the SDK puts in one request, and 101 store nothing
/// (NOC-1060). Ignored, as every test here, unless an AWS Emulator runs;
/// the CI job `aws-emulator` runs it.
#[test]
#[ignore = "needs the AWS Emulator"]
fn a_put_of_100_person_key_records_is_stored_and_101_store_nothing() {
    let aws = fresh();
    let store = aws.connect();
    let too_many = block_on(store.put_person_keys(space(1), person_key_puts(101)));
    assert!(too_many.is_err(), "{too_many:?}");
    assert!(block_on(store.person_keys(space(1))).unwrap().is_empty());
    let fits = block_on(store.put_person_keys(space(1), person_key_puts(100))).unwrap();
    assert_eq!(fits, PutOutcome::Stored);
    assert_eq!(block_on(store.person_keys(space(1))).unwrap().len(), 100);
}

/// A pairing request of member `n` to the account `[0xA1; 32]`, posted at
/// `at` for 10 minutes.
fn pairing_request(n: u8, at: u64) -> NewPairing {
    NewPairing {
        id: RequestId([n; 16]),
        identity: [0xA1; 32],
        member: MemberId([n; 32]),
        posted_at: at,
        until: at + 10 * 60 * 1000,
        sealed: Some(vec![n; 317]),
    }
}

/// Every item of the pairing table.
fn pairing_items(aws: &Aws) -> Vec<std::collections::HashMap<String, AttributeValue>> {
    let db = aws.db();
    let out = aws
        .runtime
        .block_on(
            db.scan()
                .table_name(&aws.names.pairing)
                .consistent_read(true)
                .send(),
        )
        .expect("a scan of the pairing table");
    out.items().to_vec()
}

#[test]
#[ignore = "needs the AWS Emulator"]
fn the_pairing_table_deletes_by_ttl_what_lapsed_a_second_after_its_until() {
    // RFC 0019, "In the backend": each request and wait carries its until
    // as a time-to-live attribute, so DynamoDB deletes what lapsed.
    let aws = fresh();
    let db = aws.db();
    let described = aws
        .runtime
        .block_on(
            db.describe_time_to_live()
                .table_name(&aws.names.pairing)
                .send(),
        )
        .expect("the pairing table's TTL");
    let ttl = described
        .time_to_live_description()
        .expect("a TTL description");
    assert_eq!(ttl.attribute_name(), Some("ttl"));
    let store = aws.connect();
    let at = 1_700_000_000_000;
    let request = pairing_request(1, at);
    let until = request.until;
    assert_eq!(
        block_on(store.open_pairing(request, at)).unwrap(),
        Opened::Opened
    );
    let items = pairing_items(&aws);
    assert!(!items.is_empty());
    for item in items {
        assert_eq!(
            item.get("ttl"),
            Some(&AttributeValue::N((until / 1000 + 1).to_string())),
            "every item of an open request lapses with it: {:?}",
            item.get("item")
        );
    }
}

#[test]
#[ignore = "needs the AWS Emulator"]
fn opens_from_several_handles_at_once_fill_eight_places_and_no_more() {
    const POSTERS: u8 = 16;
    let aws = fresh();
    let at = now_ms();
    let opened: Vec<Opened> = thread::scope(|scope| {
        let handles: Vec<_> = (1..=POSTERS)
            .map(|n| {
                let aws = &aws;
                scope.spawn(move || {
                    block_on(aws.connect().open_pairing(pairing_request(n, at), at)).unwrap()
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let stored = opened.iter().filter(|o| **o == Opened::Opened).count();
    assert_eq!(stored, MAILBOX_PLACES);
    assert!(
        opened
            .iter()
            .all(|o| matches!(o, Opened::Opened | Opened::MailboxFull { .. }))
    );
    let open = block_on(aws.connect().open_requests([0xA1; 32], at)).unwrap();
    assert_eq!(open.len(), MAILBOX_PLACES);
}
