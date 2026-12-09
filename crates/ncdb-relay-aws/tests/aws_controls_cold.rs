//! The relay's membership read on a cold handle (NOC-831): a Lambda
//! container without the relay's memory reads a space's control changes
//! from the start through `RelayStore::read_controls`. Through the
//! control-only index and its numbers (NOC-833 Q1) it reads about the
//! control items it returns, not every item of the space's log, and still
//! gets every control change in order, also where the index lags. Ignored
//! unless an AWS Emulator runs on this machine (docs/aws-emulator.md); the
//! CI job `aws-emulator` runs them.

#[path = "backend/fresh.rs"]
mod fresh;

#[path = "backend/controls.rs"]
mod controls;

use controls::{entries, hide, positions, space};
use fresh::fresh;
use ncdb_relay::conformance::{Backend, block_on};
use ncdb_relay::store::{Entry, RelayStore};
use ncdb_relay_aws::AwsStore;

/// The changes of the space: every third one a control change, so 100
/// control changes among 300.
const CHANGES: u32 = 300;

/// Appends changes `1..=CHANGES` to `space(1)`, in pushes of 30.
fn fill(store: &AwsStore) {
    for from in (1..=CHANGES).step_by(30) {
        let head = u64::from(from - 1);
        block_on(store.append(space(1), head, entries(from, 30), vec![])).unwrap();
    }
}

/// What the relay's memory reads on a cold start: the control changes
/// from the start, page after page, as `known.rs` asks for them.
fn read_all(store: &AwsStore, page: u32) -> Vec<Entry> {
    let mut read = Vec::new();
    let mut after = 0;
    loop {
        let got = block_on(store.read_controls(space(1), after, page)).unwrap();
        let Some(last) = got.last() else {
            return read;
        };
        after = last.position;
        read.extend(got);
    }
}

fn every_control() -> Vec<u64> {
    (1..=u64::from(CHANGES)).filter(|n| n % 3 == 1).collect()
}

#[test]
#[ignore = "needs the AWS Emulator; see docs/aws-emulator.md"]
fn a_cold_membership_read_does_not_read_the_spaces_whole_log() {
    let aws = fresh();
    fill(&aws.connect());

    let cold = aws.connect();
    let read = read_all(&cold, 1024);
    assert_eq!(positions(&read), every_control());
    assert_eq!(read[1].frame, 4u32.to_be_bytes().repeat(4));
    // Read from the log with a filter, the read scanned all 300 items.
    let scanned = cold.log_items_scanned();
    assert!(
        scanned <= u64::from(CHANGES / 3),
        "the read scanned {scanned} log items for 100 control changes"
    );
}

#[test]
#[ignore = "needs the AWS Emulator; see docs/aws-emulator.md"]
fn a_cold_membership_read_still_gets_what_the_index_lacks() {
    let aws = fresh();
    fill(&aws.connect());
    // The index lags behind the log in the middle and at the end.
    hide(&aws, space(1), 151);
    hide(&aws, space(1), 298);

    let cold = aws.connect();
    assert_eq!(positions(&read_all(&cold, 1024)), every_control());
    // In pages smaller than the space, too.
    let paged = aws.connect();
    assert_eq!(positions(&read_all(&paged, 7)), every_control());
}
