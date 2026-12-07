//! The rollback step of `docs/relay-deploy.md` for a revert past the
//! control-only index (NOC-660, NOC-833 Q1), run as the guide gives it,
//! with the AWS CLI and jq, against tables on the AWS Emulator: it deletes
//! the backfill's item and every space's count, and the backfill then
//! numbers every space again. Ignored unless an AWS Emulator runs on this
//! machine (docs/aws-emulator.md); the CI job `aws-emulator` runs it.

#[path = "backend/fresh.rs"]
mod fresh;

#[path = "backend/controls.rs"]
mod controls;

use std::process::Command;

use controls::{entries, head_item, log_item, number, space};
use fresh::{Aws, fresh};
use ncdb_relay::conformance::{Backend, block_on};
use ncdb_relay::store::RelayStore;
use ncdb_relay_aws::{INDEX_ITEM, IndexOutcome, SweepBudget};

/// The shell block of the guide's rollback step, for the tables of `aws`.
fn rollback_script(aws: &Aws) -> String {
    let guide = include_str!("../../../docs/relay-deploy.md");
    let step = guide
        .find("**A revert past the control-only index.**")
        .expect("the guide's rollback step");
    let open = step + guide[step..].find("```sh\n").expect("its shell block") + "```sh\n".len();
    let close = open
        + guide[open..]
            .find("```")
            .expect("the end of its shell block");
    guide[open..close].replace("ncdb-prod-spaces", &aws.names.spaces)
}

/// Runs `script` with bash, with the AWS CLI pointed at the emulator.
fn run(script: &str) -> std::process::Output {
    let mut command = Command::new("bash");
    command.arg("-c").arg(script);
    // The AWS CLI trusts the emulator's certificate through AWS_CA_BUNDLE,
    // where the Rust SDK reads SSL_CERT_FILE.
    if let Ok(ca) = std::env::var("SSL_CERT_FILE") {
        command.env("AWS_CA_BUNDLE", ca);
    }
    command.output().expect("bash runs")
}

fn index_item_exists(aws: &Aws) -> bool {
    let out = aws
        .runtime
        .block_on(
            aws.db()
                .get_item()
                .table_name(&aws.names.spaces)
                .key(
                    "space",
                    aws_sdk_dynamodb::types::AttributeValue::B(INDEX_ITEM.to_vec().into()),
                )
                .consistent_read(true)
                .send(),
        )
        .expect("the spaces table answers");
    out.item.is_some()
}

#[test]
#[ignore = "needs the AWS Emulator, the AWS CLI and jq; see docs/aws-emulator.md"]
fn the_guide_s_rollback_step_clears_every_count_and_the_backfill_numbers_again() {
    let aws = fresh();
    let store = aws.connect();
    for s in [1, 2, 3] {
        block_on(store.append(space(s), 0, entries(1, 9), vec![])).unwrap();
        assert_eq!(number(&head_item(&aws, space(s)), "controls"), Some(3));
    }
    assert!(index_item_exists(&aws), "new tables are marked done");

    let out = run(&rollback_script(&aws));

    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "the step failed: {stderr}");
    assert!(!index_item_exists(&aws), "the backfill's item is gone");
    for s in [1, 2, 3] {
        assert_eq!(
            number(&head_item(&aws, space(s)), "controls"),
            None,
            "space {s}"
        );
    }

    let run = block_on(store.index_controls_run(SweepBudget::visits(100))).unwrap();
    assert_eq!(run.outcome, IndexOutcome::Completed);
    for s in [1, 2, 3] {
        assert_eq!(
            number(&head_item(&aws, space(s)), "controls"),
            Some(3),
            "space {s}"
        );
        for (position, control) in [(1, 1), (4, 2), (7, 3)] {
            let item = log_item(&aws, space(s), position);
            assert_eq!(number(&item, "control_number"), Some(control));
        }
    }
}

#[test]
#[ignore = "needs the AWS Emulator, the AWS CLI and jq; see docs/aws-emulator.md"]
fn the_guide_s_rollback_step_fails_loudly_when_a_command_is_refused() {
    let aws = fresh();
    let script = rollback_script(&aws).replace(&aws.names.spaces, "ncdb-no-such-table-spaces");

    let out = run(&script);

    assert!(
        !out.status.success(),
        "a refused command must fail the step"
    );
    assert!(
        !String::from_utf8_lossy(&out.stdout).contains("every count are gone"),
        "it must not report success"
    );
}
