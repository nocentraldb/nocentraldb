//! The second read of the control-only index (NOC-833 Q1): when the
//! numbers show that the index lags, a `keys` read reads the index once
//! more before it reads the missing range from the log. A hook between the
//! two reads lets a test let the index catch up, or not, and a counter
//! shows whether the log was read. Ignored unless an AWS Emulator runs on
//! this machine (docs/aws-emulator.md); the CI job `aws-emulator` runs
//! them.

#[path = "backend/fresh.rs"]
mod fresh;

#[path = "backend/controls.rs"]
mod controls;

use aws_sdk_dynamodb::types::AttributeValue;
use controls::{entries, hide, positions, space};
use fresh::fresh;
use ncdb_relay::conformance::{Backend, block_on};
use ncdb_relay::store::RelayStore;

#[test]
#[ignore = "needs the AWS Emulator; see docs/aws-emulator.md"]
fn an_index_that_catches_up_before_the_second_read_spares_the_log() {
    let aws = fresh();
    let store = aws.connect();
    block_on(store.append(space(1), 0, entries(1, 12), vec![])).unwrap();
    hide(&aws, space(1), 10);
    // Between the two reads, the index catches up with the newest control
    // change, as a lagging index does within a fraction of a second.
    let (db, log) = (aws.db(), aws.names.log.clone());
    store.on_index_retry(move || {
        let (db, log) = (db.clone(), log.clone());
        Box::pin(async move {
            db.update_item()
                .table_name(log)
                .key("space", AttributeValue::B(space(1).0.to_vec().into()))
                .key("position", AttributeValue::N("10".into()))
                .update_expression("SET control_position = :p")
                .expression_attribute_values(":p", AttributeValue::N("10".into()))
                .send()
                .await
                .expect("the log takes the update");
        })
    });

    let read = block_on(store.read_controls_until(space(1), 0, 12, 64)).unwrap();

    assert_eq!(positions(&read), [1, 4, 7, 10]);
    assert_eq!(store.index_retries(), 1, "the index was read a second time");
    assert_eq!(store.log_range_reads(), 0, "no log range was read");
}

#[test]
#[ignore = "needs the AWS Emulator; see docs/aws-emulator.md"]
fn an_index_that_still_lags_at_the_second_read_is_filled_in_from_the_log() {
    let aws = fresh();
    let store = aws.connect();
    block_on(store.append(space(1), 0, entries(1, 12), vec![])).unwrap();
    hide(&aws, space(1), 10);

    let read = block_on(store.read_controls_until(space(1), 0, 12, 64)).unwrap();

    assert_eq!(positions(&read), [1, 4, 7, 10]);
    assert_eq!(read[3].frame, 10u32.to_be_bytes().repeat(4));
    assert_eq!(store.index_retries(), 1, "the index was read a second time");
    assert_eq!(store.log_range_reads(), 1, "one log range filled the gap");
}

#[test]
#[ignore = "needs the AWS Emulator; see docs/aws-emulator.md"]
fn an_index_that_does_not_lag_is_read_once() {
    let aws = fresh();
    let store = aws.connect();
    block_on(store.append(space(1), 0, entries(1, 12), vec![])).unwrap();

    let read = block_on(store.read_controls_until(space(1), 0, 12, 64)).unwrap();

    assert_eq!(positions(&read), [1, 4, 7, 10]);
    assert_eq!(store.index_retries(), 0);
    assert_eq!(store.log_range_reads(), 0);
}

/// Reads `(after, until]` as `Relay::keys` does: in chunks of 64 over the
/// same `until`, each after the last position the one before returned,
/// until a chunk returns fewer than 64.
fn read_in_chunks(store: &ncdb_relay_aws::AwsStore, until: u64) -> Vec<u64> {
    positions(&chunks_after(store, 0, until))
}

/// The entries of `(after, until]` read as `Relay::keys` reads them.
fn chunks_after(
    store: &ncdb_relay_aws::AwsStore,
    after: u64,
    until: u64,
) -> Vec<ncdb_relay::store::Entry> {
    let mut read = Vec::new();
    let mut after = after;
    loop {
        let chunk = block_on(store.read_controls_until(space(1), after, until, 64)).unwrap();
        let short = chunk.len() < 64;
        if let Some(last) = chunk.last() {
            after = last.position;
        }
        read.extend(chunk);
        if short {
            return read;
        }
    }
}

/// A space of `changes` changes appended in pushes of 30, every third a
/// control change, from position 1 on.
fn space_of(aws: &fresh::Aws, store: &ncdb_relay_aws::AwsStore, changes: u64) -> Vec<u64> {
    let mut head = 0u64;
    while head < changes {
        let count = (changes - head).min(30) as u32;
        let next = head as u32 + 1;
        block_on(store.append(space(1), head, entries(next, count), vec![])).unwrap();
        head += u64::from(count);
    }
    let _ = aws;
    (1..=changes).filter(|p| p % 3 == 1).collect()
}

#[test]
#[ignore = "needs the AWS Emulator; see docs/aws-emulator.md"]
fn a_long_lag_at_the_tail_costs_one_answer_one_second_read_and_each_log_position_once() {
    // 150 control changes, every one of them missing from the index: more
    // than two chunks of 64.
    let aws = fresh();
    let store = aws.connect();
    let head = 450;
    let controls = space_of(&aws, &store, head);
    assert_eq!(controls.len(), 150);
    for &position in &controls {
        hide(&aws, space(1), position);
    }

    let read = read_in_chunks(&store, head);

    assert_eq!(read, controls, "every control change, once, in order");
    assert_eq!(store.index_retries(), 1, "one second read of the index");
    assert_eq!(store.log_range_reads(), 1, "one range of the log");
    assert_eq!(store.log_entries_read(), 150, "no position read twice");
}

#[test]
#[ignore = "needs the AWS Emulator; see docs/aws-emulator.md"]
fn a_lag_inside_a_full_chunk_still_brings_every_control_change_after_it() {
    // 100 control changes in one range; the fifth is missing from the
    // index. The first chunk is full of what the index holds, and the
    // log fills the fifth in.
    let aws = fresh();
    let store = aws.connect();
    let controls = space_of(&aws, &store, 300);
    assert_eq!(controls.len(), 100);
    hide(&aws, space(1), controls[4]);

    assert_eq!(read_in_chunks(&store, 300), controls);
}

#[test]
#[ignore = "needs the AWS Emulator; see docs/aws-emulator.md"]
fn a_read_after_a_change_the_index_lacks_still_brings_the_rest_of_its_range() {
    // The read starts after the control change at 4, which the index
    // lacks: the number before the range looks short, the log has nothing
    // between, and the first chunk is full.
    let aws = fresh();
    let store = aws.connect();
    let controls = space_of(&aws, &store, 300);
    hide(&aws, space(1), 4);

    let read = positions(&chunks_after(&store, 4, 300));

    let expected: Vec<u64> = controls.into_iter().filter(|&p| p > 4).collect();
    assert_eq!(read, expected);
}

#[test]
#[ignore = "needs the AWS Emulator; see docs/aws-emulator.md"]
fn reads_in_chunks_give_exactly_what_a_consistent_read_of_the_log_gives() {
    // Whatever the index lacks, and wherever a read starts, the chunks
    // give the entries the log itself holds, frames included.
    let aws = fresh();
    let store = aws.connect();
    let controls = space_of(&aws, &store, 300);
    let lags: [&[usize]; 6] = [
        &[],
        &[99],
        &[4],
        &[1, 4, 99],
        &[60, 61, 62, 63, 64, 65, 66],
        &[0, 30, 63, 64, 65, 97, 98, 99],
    ];
    for lag in lags {
        let aws = fresh();
        let store = aws.connect();
        space_of(&aws, &store, 300);
        for &i in lag {
            hide(&aws, space(1), controls[i]);
        }
        for after in [0, 4, 190, 191] {
            let chunks = chunks_after(&store, after, 300);
            let log = block_on(store.read_controls(space(1), after, 1_000)).unwrap();
            assert_eq!(chunks, log, "lag {lag:?}, after {after}");
        }
    }
}
