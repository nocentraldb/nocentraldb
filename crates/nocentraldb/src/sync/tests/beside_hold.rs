//! NOC-913's race, provoked on purpose with the hold on `Db::open`
//! (NOC-950): the syncing handle's confirmation lands after the second
//! handle's view read the log and before its sync loaded the cursors. The
//! second handle then pulls from past the change and never confirms it
//! itself; it must count the confirmation the first handle recorded.

use super::beside::{offline, open_at, write};
use super::support::*;
use crate::sync::hold;

#[tokio::test(flavor = "multi_thread")]
async fn a_confirmation_between_the_log_and_the_cursors_is_counted() {
    let relay = LocalRelay::start().await;
    let dir = TempDir::new();
    let a = open_at(&dir, Some(&relay.url())).await;
    let space = a.spaces().create().await.unwrap();
    write(&space, "online").await;
    synced(&a).await;
    relay.proxy.cut();
    offline(&a).await;
    write(&space, "offline").await;
    assert_eq!(a.sync().current().unconfirmed, 1);

    let mut hold = hold::before_cursors(&dir.0.join("data"));
    // The second handle reaches the relay directly, not through the
    // proxy that cuts off the first.
    let direct = format!("ws://{}", relay.addr);
    let confirm = async {
        hold.reached().await;
        relay.proxy.restore();
        synced(&a).await;
        hold.release();
    };
    let (b, ()) = tokio::join!(open_at(&dir, Some(&direct)), confirm);

    synced(&b).await;
}
