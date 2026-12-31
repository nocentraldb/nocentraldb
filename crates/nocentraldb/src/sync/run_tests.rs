//! The waits of the reconnect loop as RFC 0007 ("Island mode") and the
//! owner (Carsten, 2026-12-02, NOC-757) give them, without a clock: the
//! wait after the network returned is drawn from 0 to 1 s, and a wait of
//! the backoff from half its delay to all of it. The test of the loop
//! itself (`sync::tests::network_back`) leaves room for a busy machine, so
//! these bounds are checked here (NOC-1096).

use std::time::Duration;

use super::{BACK, FIRST, fraction, jitter};

#[test]
fn the_wait_after_the_network_returned_is_at_most_1_s() {
    assert_eq!(BACK, Duration::from_secs(1));
    for _ in 0..1000 {
        let wait = BACK.mul_f64(fraction());
        assert!(wait <= Duration::from_secs(1), "{wait:?}");
    }
}

#[test]
fn a_wait_of_the_backoff_is_half_its_delay_to_all_of_it() {
    assert_eq!(FIRST, Duration::from_millis(100));
    for _ in 0..1000 {
        let wait = jitter(FIRST);
        assert!(
            (Duration::from_millis(50)..=Duration::from_millis(100)).contains(&wait),
            "{wait:?}"
        );
    }
}
