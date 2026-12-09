//! The backfill of the control-only index (NOC-660, NOC-833 Q1): a log
//! written before the index gets, space by space, each control item's
//! `control_position` and its control number in log order, and each head
//! item the count, in bounded runs that resume where the last stopped.
//! Until it is done, `keys` reads the log as before. Ignored unless an AWS
//! Emulator runs on this machine (docs/aws-emulator.md); the CI job
//! `aws-emulator` runs them.

#[path = "backend/fresh.rs"]
mod fresh;

#[path = "backend/controls.rs"]
mod controls;

use controls::{
    entries, forget_done, head_item, hide, log_item, number, positions, space, uncount, unindex,
};
use fresh::{Aws, fresh};
use ncdb_relay::conformance::{Backend, block_on};
use ncdb_relay::store::RelayStore;
use ncdb_relay_aws::{IndexOutcome, SweepBudget};

/// The control number of each position of `space` up to `head`, none for
/// a sealed change.
fn numbers(aws: &Aws, space: ncdb_core::ids::SpaceId, head: u64) -> Vec<Option<u64>> {
    (1..=head)
        .map(|position| number(&log_item(aws, space, position), "control_number"))
        .collect()
}

/// Control numbers 1, 2, 3 … at the positions `n % 3 == 1`, up to `head`.
fn dense(head: u64) -> Vec<Option<u64>> {
    (1..=head)
        .map(|position| (position % 3 == 1).then_some(position.div_ceil(3)))
        .collect()
}

#[test]
#[ignore = "needs the AWS Emulator; see docs/aws-emulator.md"]
fn an_older_log_is_numbered_in_log_order_over_bounded_runs_and_read_the_old_way_until_then() {
    let aws = fresh();
    let store = aws.connect();
    for s in [1, 2, 3] {
        block_on(store.append(space(s), 0, entries(1, 12), vec![])).unwrap();
    }
    // Spaces 1 and 2 look as a relay before NOC-660 left them; space 3 was
    // numbered by its appends.
    for s in [1, 2] {
        for position in 1..=12 {
            unindex(&aws, space(s), position);
        }
        uncount(&aws, space(s));
    }
    forget_done(&aws);

    // Until the backfill is done, `keys` reads the log as it did.
    let before = block_on(aws.connect().read_controls_until(space(1), 0, 12, 64)).unwrap();
    assert_eq!(positions(&before), [1, 4, 7, 10]);

    let mut runs = Vec::new();
    let mut heads = [12u64, 12, 12];
    loop {
        let run = block_on(store.index_controls_run(SweepBudget::visits(3))).unwrap();
        runs.push(run);
        // A relay stopped halfway reads the old way, and misses nothing.
        for s in [1, 2] {
            let halfway = aws.connect();
            let read = block_on(halfway.read_controls_until(space(s), 0, 12, 64)).unwrap();
            assert_eq!(positions(&read), [1, 4, 7, 10]);
        }
        if run.outcome != IndexOutcome::Paused {
            break;
        }
        // Appends between two runs, to every space, whatever the backfill
        // has done to it so far.
        if runs.len() <= 2 {
            for (s, head) in [1u8, 2, 3].into_iter().zip(heads.iter_mut()) {
                let next = *head as u32 + 1;
                block_on(store.append(space(s), *head, entries(next, 3), vec![])).unwrap();
                *head += 3;
            }
        }
    }
    assert!(runs.len() > 2, "the budget bounds a run: {runs:?}");
    assert_eq!(runs.last().unwrap().outcome, IndexOutcome::Completed);

    for (s, head) in [1u8, 2, 3].into_iter().zip(heads) {
        assert_eq!(numbers(&aws, space(s), head), dense(head), "space {s}");
        let count = head.div_ceil(3);
        assert_eq!(
            number(&head_item(&aws, space(s)), "controls"),
            Some(count),
            "space {s}"
        );
        for position in (1..=head).filter(|p| p % 3 == 1) {
            let item = log_item(&aws, space(s), position);
            assert_eq!(number(&item, "control_position"), Some(position));
        }
    }

    let done = block_on(store.index_controls_run(SweepBudget::visits(3))).unwrap();
    assert_eq!(done.outcome, IndexOutcome::Done);
    // Done: the read goes through the index, and still holds every control
    // change when the index lacks one.
    hide(&aws, space(1), 4);
    let after = block_on(aws.connect().read_controls_until(space(1), 0, heads[0], 64)).unwrap();
    let expected: Vec<u64> = (1..=heads[0]).filter(|p| p % 3 == 1).collect();
    assert_eq!(positions(&after), expected);
    // An append after the backfill continues each space's numbers.
    block_on(store.append(space(2), heads[1], entries(heads[1] as u32 + 1, 1), vec![])).unwrap();
    assert_eq!(numbers(&aws, space(2), heads[1] + 1), dense(heads[1] + 1));
}

#[test]
#[ignore = "needs the AWS Emulator; see docs/aws-emulator.md"]
fn a_backfill_run_again_after_its_item_is_deleted_keeps_the_numbers_appends_gave() {
    // The rollback path of docs/relay-deploy.md: deleting the backfill's
    // item runs it again; numbers an append gave stay as they are.
    let aws = fresh();
    let store = aws.connect();
    block_on(store.append(space(1), 0, entries(1, 9), vec![])).unwrap();
    let given = numbers(&aws, space(1), 9);
    forget_done(&aws);

    let run = block_on(store.index_controls_run(SweepBudget::visits(100))).unwrap();
    assert_eq!(run.outcome, IndexOutcome::Completed);
    assert_eq!(run.indexed, 0, "a counted space is left alone: {run:?}");
    assert_eq!(numbers(&aws, space(1), 9), given);
    assert_eq!(number(&head_item(&aws, space(1)), "controls"), Some(3));
}

#[test]
#[ignore = "needs the AWS Emulator; see docs/aws-emulator.md"]
fn a_space_that_lost_its_count_is_numbered_again_from_one_in_log_order() {
    // The rollback of docs/relay-deploy.md: a relay without the numbers
    // appended control changes that carry none, so the numbers left from
    // before are not followed; the whole space is numbered again.
    let aws = fresh();
    let store = aws.connect();
    block_on(store.append(space(1), 0, entries(1, 9), vec![])).unwrap();
    // Position 10 is a control change a relay without the numbers wrote.
    block_on(store.append(space(1), 9, entries(10, 1), vec![])).unwrap();
    unindex(&aws, space(1), 10);
    uncount(&aws, space(1));
    forget_done(&aws);

    let run = block_on(store.index_controls_run(SweepBudget::visits(100))).unwrap();

    assert_eq!(run.outcome, IndexOutcome::Completed);
    assert_eq!(numbers(&aws, space(1), 10), dense(10));
    assert_eq!(number(&head_item(&aws, space(1)), "controls"), Some(4));
    let read = block_on(aws.connect().read_controls_until(space(1), 0, 10, 64)).unwrap();
    assert_eq!(positions(&read), [1, 4, 7, 10]);
}
