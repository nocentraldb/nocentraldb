//! What a round of part uploads counts (NOC-1017): a part that did not
//! start because its URL had too little time left is no failure, so a
//! round that ends early for that does not count towards the space's wait.

use std::collections::BTreeSet;

use super::super::super::http::Failed;
use super::{Put, Tally, Went, tally};

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

fn put(file: usize, n: u64, went: Went) -> Put {
    Put { file, n, went }
}

#[test]
fn a_part_that_did_not_start_for_its_url_is_neither_up_nor_failed() {
    let tallied = tally(vec![
        put(0, 0, Went::Up),
        put(1, 0, Went::Aged),
        put(0, 1, Went::Aged),
    ]);
    assert_eq!(
        tallied,
        Tally {
            up: vec![(0, 0)],
            went_up: BTreeSet::from([0]),
            ..Tally::default()
        }
    );
}

#[test]
fn a_part_that_failed_on_the_way_marks_a_slow_line_and_its_file_failed() {
    let tallied = tally(vec![
        put(0, 0, Went::Failed(Failed::Network)),
        put(1, 0, Went::Failed(Failed::Status(403))),
        put(2, 0, Went::Gone),
    ]);
    assert_eq!(
        tallied,
        Tally {
            failed: BTreeSet::from([0, 1]),
            gone: BTreeSet::from([2]),
            slow: true,
            ..Tally::default()
        }
    );
}
