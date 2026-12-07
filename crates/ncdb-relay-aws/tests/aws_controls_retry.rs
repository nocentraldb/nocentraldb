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
