//! The control-only index of the AWS backend (NOC-660): `log`'s global
//! secondary index `controls` holds the control items alone, `keys` reads
//! through it once the backfill is done, and the backfill indexes a log
//! written before it in bounded runs that resume where the last stopped.
//! Ignored unless an AWS Emulator runs on this machine
//! (docs/aws-emulator.md); the CI job `aws-emulator` runs them.

#[path = "backend/fresh.rs"]
mod fresh;

use std::collections::HashMap;

use aws_sdk_dynamodb::types::AttributeValue;
use fresh::{Aws, fresh};
use ncdb_core::change::Kind;
use ncdb_core::ids::{ChangeId, MemberId, SpaceId};
use ncdb_relay::conformance::{Backend, block_on};
use ncdb_relay::store::{NewEntry, RelayStore};
use ncdb_relay_aws::{CONTROLS_INDEX, INDEX_ITEM, IndexOutcome, SweepBudget};

fn space(n: u8) -> SpaceId {
    SpaceId([n; 16])
}

/// A change with id `n` of `kind`: every third one, starting with the
/// first, is a control change in [`entries`].
fn entry(n: u32, kind: Kind) -> NewEntry {
    let mut change = [0xC2; 32];
    change[..4].copy_from_slice(&n.to_be_bytes());
    NewEntry {
        change: ChangeId(change),
        accepted_at: 1_700_000_000_000 + u64::from(n),
        author: MemberId([7; 32]),
        kind,
        frame: n.to_be_bytes().repeat(4),
    }
}

/// Changes `from..from + count`, where every third, the first included,
/// is a control change.
fn entries(from: u32, count: u32) -> Vec<NewEntry> {
    (from..from + count)
        .map(|n| match n % 3 {
            1 => entry(n, Kind::CONTROL),
            _ => entry(n, Kind::SEALED),
        })
        .collect()
}

fn key(space: SpaceId, position: u64) -> [(String, AttributeValue); 2] {
    [
        ("space".into(), AttributeValue::B(space.0.to_vec().into())),
        ("position".into(), AttributeValue::N(position.to_string())),
    ]
}

/// The raw `log` item at `position` of `space`.
fn log_item(aws: &Aws, space: SpaceId, position: u64) -> HashMap<String, AttributeValue> {
    let out = aws
        .runtime
        .block_on(
            aws.db()
                .get_item()
                .table_name(&aws.names.log)
                .set_key(Some(key(space, position).into_iter().collect()))
                .consistent_read(true)
                .send(),
        )
        .expect("the log answers");
    out.item.expect("a log item")
}

/// Takes `control_position` off the `log` item at `position`, as a relay
/// before NOC-660 wrote it.
fn strip(aws: &Aws, space: SpaceId, position: u64) {
    aws.runtime
        .block_on(
            aws.db()
                .update_item()
                .table_name(&aws.names.log)
                .set_key(Some(key(space, position).into_iter().collect()))
                .update_expression("REMOVE control_position")
                .send(),
        )
        .expect("the log takes the update");
}

/// Forgets that the backfill is done, as for tables made before NOC-660.
fn forget_done(aws: &Aws) {
    aws.runtime
        .block_on(
            aws.db()
                .delete_item()
                .table_name(&aws.names.spaces)
                .key("space", AttributeValue::B(INDEX_ITEM.to_vec().into()))
                .send(),
        )
        .expect("the spaces table takes the delete");
}

fn control_positions(read: &[ncdb_relay::store::Entry]) -> Vec<u64> {
    read.iter().map(|entry| entry.position).collect()
}

#[test]
#[ignore = "needs the AWS Emulator; see docs/aws-emulator.md"]
fn a_control_item_carries_its_position_for_the_index_and_a_sealed_one_does_not() {
    let aws = fresh();
    let store = aws.connect();
    block_on(store.append(space(1), 0, entries(1, 3), vec![])).unwrap();

    let control = log_item(&aws, space(1), 1);
    assert_eq!(
        control.get("control_position"),
        Some(&AttributeValue::N("1".into()))
    );
    for sealed in [2, 3] {
        assert!(!log_item(&aws, space(1), sealed).contains_key("control_position"));
    }
}

#[test]
#[ignore = "needs the AWS Emulator; see docs/aws-emulator.md"]
fn new_tables_have_the_index_and_the_keys_read_goes_through_it() {
    let aws = fresh();
    let described = aws
        .runtime
        .block_on(aws.db().describe_table().table_name(&aws.names.log).send())
        .expect("the log is described");
    let table = described.table.expect("a table");
    let index = table
        .global_secondary_indexes()
        .iter()
        .find(|index| index.index_name() == Some(CONTROLS_INDEX))
        .expect("the controls index");
    let keys: Vec<(&str, &str)> = index
        .key_schema()
        .iter()
        .map(|k| (k.attribute_name(), k.key_type().as_str()))
        .collect();
    assert_eq!(keys, [("space", "HASH"), ("control_position", "RANGE")]);
    assert_eq!(
        index
            .projection()
            .and_then(|p| p.projection_type())
            .map(|t| t.as_str()),
        Some("ALL")
    );

    let store = aws.connect();
    block_on(store.append(space(1), 0, entries(1, 9), vec![])).unwrap();
    // An item the index does not hold is not read: the read goes through
    // the index, not the log.
    strip(&aws, space(1), 4);
    let through_index = block_on(store.read_controls_until(space(1), 0, 9, 64)).unwrap();
    assert_eq!(control_positions(&through_index), [1, 7]);
    assert_eq!(through_index[0].frame, 1u32.to_be_bytes().repeat(4));
    // The relay's own checks still read the log itself.
    let consistent = block_on(store.read_controls(space(1), 0, 64)).unwrap();
    assert_eq!(control_positions(&consistent), [1, 4, 7]);
    // The range and the limit bound the read.
    let bounded = block_on(store.read_controls_until(space(1), 1, 6, 64)).unwrap();
    assert!(bounded.is_empty());
    let limited = block_on(store.read_controls_until(space(1), 0, 9, 1)).unwrap();
    assert_eq!(control_positions(&limited), [1]);
}

#[test]
#[ignore = "needs the AWS Emulator; see docs/aws-emulator.md"]
fn an_older_log_is_indexed_over_bounded_runs_and_read_the_old_way_until_then() {
    let aws = fresh();
    let store = aws.connect();
    for s in [1, 2] {
        block_on(store.append(space(s), 0, entries(1, 12), vec![])).unwrap();
        for position in 1..=12 {
            strip(&aws, space(s), position);
        }
    }
    forget_done(&aws);

    // Until the backfill is done, `keys` reads the log as it did.
    let before = block_on(aws.connect().read_controls_until(space(1), 0, 12, 64)).unwrap();
    assert_eq!(control_positions(&before), [1, 4, 7, 10]);

    let mut runs = Vec::new();
    loop {
        let run = block_on(store.index_controls_run(SweepBudget::visits(3))).unwrap();
        runs.push(run);
        // A relay stopped halfway reads the old way, and misses nothing.
        let halfway = block_on(aws.connect().read_controls_until(space(2), 0, 12, 64)).unwrap();
        assert_eq!(control_positions(&halfway), [1, 4, 7, 10]);
        if run.outcome != IndexOutcome::Paused {
            break;
        }
        // An append between two runs is indexed by the append itself.
        if runs.len() == 1 {
            block_on(store.append(space(1), 12, entries(13, 1), vec![])).unwrap();
        }
    }
    assert!(runs.len() > 2, "the budget bounds a run: {runs:?}");
    assert_eq!(runs.last().unwrap().outcome, IndexOutcome::Completed);
    let indexed: u32 = runs.iter().map(|run| run.indexed).sum();
    assert_eq!(indexed, 8, "four control items in each of two spaces");
    for s in [1, 2] {
        for position in 1..=12 {
            let item = log_item(&aws, space(s), position);
            assert_eq!(
                item.contains_key("control_position"),
                position % 3 == 1,
                "space {s}, position {position}"
            );
        }
    }

    let done = block_on(store.index_controls_run(SweepBudget::visits(3))).unwrap();
    assert_eq!(done.outcome, IndexOutcome::Done);
    // Done: an item the index does not hold is not read.
    strip(&aws, space(1), 1);
    let after = block_on(aws.connect().read_controls_until(space(1), 0, 13, 64)).unwrap();
    assert_eq!(control_positions(&after), [4, 7, 10, 13]);
}
