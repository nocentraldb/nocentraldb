//! The time of a part on its way up in a browser (NOC-1017).

use std::time::Duration;

use super::{LEAST, MARGIN, SHORTEST, UNKNOWN, may_start, time_for, valid_for};

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

const S3: &str = "https://bucket.s3.eu-central-1.amazonaws.com/parts/x?X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Date=20261230T120000Z&X-Amz-Expires=900&X-Amz-SignedHeaders=host&X-Amz-Signature=ab";

fn mins(n: u64) -> Duration {
    Duration::from_secs(n * 60)
}

#[test]
fn a_presigned_url_is_valid_for_its_expires_and_another_for_an_unknown_time() {
    assert_eq!(valid_for(S3), Some(mins(15)));
    assert_eq!(valid_for("http://127.0.0.1:8787/parts/abc?token=x"), None);
    assert_eq!(
        valid_for("https://b.s3.amazonaws.com/p?X-Amz-Expires=soon"),
        None,
        "one that does not read as seconds"
    );
    assert_eq!(
        valid_for("https://b.s3.amazonaws.com/p?Not-X-Amz-Expires=60"),
        None,
        "only the parameter itself"
    );
}

#[test]
fn a_part_gets_what_its_url_has_left_less_the_margin_and_never_less_than_the_shortest() {
    assert_eq!(time_for(Some(mins(15)), Duration::ZERO), mins(15) - MARGIN);
    assert_eq!(time_for(Some(mins(15)), mins(10)), mins(5) - MARGIN);
    assert_eq!(
        time_for(Some(mins(15)), mins(20)),
        SHORTEST,
        "an expired URL"
    );
    assert_eq!(time_for(None, mins(3)), UNKNOWN);
}

#[test]
fn the_first_part_of_a_round_always_starts_and_a_later_one_only_with_enough_time_left() {
    let valid = Some(mins(15));
    assert!(may_start(valid, mins(14), true), "the first, on an old URL");
    assert!(
        may_start(Some(Duration::from_secs(20)), Duration::ZERO, true),
        "the first, on a short URL"
    );
    assert!(may_start(valid, mins(15) - LEAST, false));
    assert!(!may_start(
        valid,
        mins(15) - LEAST + Duration::from_secs(1),
        false
    ));
    assert!(may_start(None, mins(60), false), "a URL that tells nothing");
}
