//! The control-only index of the AWS backend (NOC-660): `log`'s global
//! secondary index `controls` holds the control items alone, each with its
//! dense control number, and the head item counts them (NOC-833 Q1).
//! `keys` and the relay's own checks (NOC-831) read through the index once
//! the backfill is done, and where the numbers they read have a hole, or end
//! below the count, they read the missing range from the log consistently,
//! so a read holds every control change however far the index lags. Ignored unless an AWS
//! Emulator runs on this machine (docs/aws-emulator.md); the CI job
//! `aws-emulator` runs them.

#[path = "backend/fresh.rs"]
mod fresh;

#[path = "backend/controls.rs"]
mod controls;

use controls::{entries, entry, head_item, hide, index_as, log_item, number, positions, space};
use fresh::fresh;
use ncdb_core::change::Kind;
use ncdb_relay::conformance::{Backend, block_on};
use ncdb_relay::store::RelayStore;
use ncdb_relay_aws::CONTROLS_INDEX;

#[test]
#[ignore = "needs the AWS Emulator; see docs/aws-emulator.md"]
fn each_control_item_carries_its_position_and_dense_number_and_the_head_counts_them() {
    let aws = fresh();
    let store = aws.connect();
    block_on(store.append(space(1), 0, entries(1, 6), vec![])).unwrap();
    // Sealed changes alone leave the count as it is.
    block_on(store.append(space(1), 6, vec![entry(7, Kind::SEALED)], vec![])).unwrap();
    block_on(store.append(space(1), 7, entries(8, 3), vec![])).unwrap();

    for (position, control) in [(1, 1), (4, 2), (10, 3)] {
        let item = log_item(&aws, space(1), position);
        assert_eq!(number(&item, "control_position"), Some(position));
        assert_eq!(
            number(&item, "control_number"),
            Some(control),
            "at {position}"
        );
    }
    for sealed in [2, 3, 5, 6, 7, 8, 9] {
        let item = log_item(&aws, space(1), sealed);
        assert!(!item.contains_key("control_position"), "at {sealed}");
        assert!(!item.contains_key("control_number"), "at {sealed}");
    }
    assert_eq!(number(&head_item(&aws, space(1)), "controls"), Some(3));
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
    // A sealed item given an index entry is read: the read goes through
    // the index, which a read of the log's control items would not show.
    index_as(&aws, space(1), 9, 4);
    let through_index = block_on(store.read_controls_until(space(1), 0, 9, 64)).unwrap();
    assert_eq!(positions(&through_index), [1, 4, 7, 9]);
    assert_eq!(through_index[0].frame, 1u32.to_be_bytes().repeat(4));
    // The relay's own checks read through it too (NOC-831).
    let checks = block_on(store.read_controls(space(1), 0, 64)).unwrap();
    assert_eq!(positions(&checks), [1, 4, 7, 9]);
    // The range and the limit bound the read.
    let bounded = block_on(store.read_controls_until(space(1), 1, 6, 64)).unwrap();
    assert_eq!(positions(&bounded), [4]);
    let limited = block_on(store.read_controls_until(space(1), 0, 9, 1)).unwrap();
    assert_eq!(positions(&limited), [1]);
}

#[test]
#[ignore = "needs the AWS Emulator; see docs/aws-emulator.md"]
fn the_newest_control_change_the_index_lacks_still_comes_from_the_log() {
    let aws = fresh();
    let store = aws.connect();
    block_on(store.append(space(1), 0, entries(1, 12), vec![])).unwrap();
    hide(&aws, space(1), 10);

    let read = block_on(store.read_controls_until(space(1), 0, 12, 64)).unwrap();
    assert_eq!(positions(&read), [1, 4, 7, 10]);
    assert_eq!(read[3].frame, 10u32.to_be_bytes().repeat(4));
    let after = block_on(store.read_controls_until(space(1), 7, 12, 64)).unwrap();
    assert_eq!(positions(&after), [10]);
}

#[test]
#[ignore = "needs the AWS Emulator; see docs/aws-emulator.md"]
fn a_control_change_the_index_lacks_in_the_middle_still_comes_in_order() {
    let aws = fresh();
    let store = aws.connect();
    block_on(store.append(space(1), 0, entries(1, 12), vec![])).unwrap();
    hide(&aws, space(1), 4);
    hide(&aws, space(1), 7);

    let read = block_on(store.read_controls_until(space(1), 0, 12, 64)).unwrap();
    assert_eq!(positions(&read), [1, 4, 7, 10]);
    // A read that starts after the hidden change does not bring it again,
    // and one that starts before it brings it once.
    let after_it = block_on(store.read_controls_until(space(1), 4, 12, 64)).unwrap();
    assert_eq!(positions(&after_it), [7, 10]);
    let before_it = block_on(store.read_controls_until(space(1), 2, 12, 64)).unwrap();
    assert_eq!(positions(&before_it), [4, 7, 10]);
    // The limit still holds.
    let limited = block_on(store.read_controls_until(space(1), 0, 12, 2)).unwrap();
    assert_eq!(positions(&limited), [1, 4]);
}

#[test]
#[ignore = "needs the AWS Emulator; see docs/aws-emulator.md"]
fn a_lagging_change_inside_a_range_that_ends_before_the_head_still_comes() {
    // `keys` reads the log in ranges a backend bounds: the range (1, 6]
    // holds the control change at 4, which the index lacks, and no control
    // change the index holds.
    let aws = fresh();
    let store = aws.connect();
    block_on(store.append(space(1), 0, entries(1, 12), vec![])).unwrap();
    hide(&aws, space(1), 4);

    let read = block_on(store.read_controls_until(space(1), 1, 6, 64)).unwrap();
    assert_eq!(positions(&read), [4]);
    let none = block_on(store.read_controls_until(space(1), 4, 6, 64)).unwrap();
    assert!(none.is_empty());
}
