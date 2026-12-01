//! A database waiting to be paired that already holds a space refuses a
//! recovery code (NOC-710): a device of the account paired it, and the
//! relay handed it the spaces the pairing added it to, under the member
//! key it drew. Dropping that key would leave a member nobody runs in
//! those spaces, so the open refuses with `InvalidValue` and the database
//! stays as it was, for the person to complete the pairing.

use super::support::*;
use crate::db::{Db, OpenOptions, lock};
use crate::error::ErrorCode;
use crate::pairing::PairKind;

/// The laptop, the account's first device.
const LAPTOP: Who = 1;

#[tokio::test(flavor = "multi_thread")]
async fn a_waiting_database_that_holds_a_space_refuses_the_recovery_code() {
    let relay = LocalRelay::start().await;
    let laptop = open(LAPTOP, &relay.url()).await;
    now(laptop.spaces().create()).unwrap();
    let dir = TempDir::new();
    let at = || {
        OpenOptions::new(LOCK)
            .path(dir.0.join("data"))
            .key_file(dir.0.join("phone.keys"))
    };
    let phone = Db::open(at().pairing().relay(&relay.url())).await.unwrap();
    let drawn = phone.member();
    now(laptop
        .account()
        .pair(PairKind::Device, &now(phone.invitation())))
    .unwrap();
    synced(&laptop).await;
    eventually(
        "the waiting phone holds the spaces the pairing added it to",
        || lock(&phone.inner).view.spaces().next().is_some(),
    )
    .await;
    drop(phone);

    let words = ncdb_core::recovery::RecoveryCode::generate().words();
    let refused = Db::open(at().recover(&words)).await.unwrap_err();

    assert_eq!(refused.code(), ErrorCode::InvalidValue);
    let phone = Db::open(at().pairing()).await.unwrap();
    assert_eq!(
        phone.member(),
        drawn,
        "the member key drawn for the pairing stays"
    );
    assert_eq!(phone.account().origin(), None);
}
