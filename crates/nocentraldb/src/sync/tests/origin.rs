//! The origin of a paired device from before the note (RFC 0010, "The
//! account space"; Carsten, 2026-11-29, NOC-682 Q1): once the account's
//! account space reached it, it keeps no `joined` row, and it reads
//! `paired` because another member created its account space.

use super::support::*;
use crate::AccountOrigin;
use crate::db::{Db, OpenOptions, lock};
use crate::pairing::PairKind;

/// The laptop, the account's first device.
const LAPTOP: Who = 1;

#[tokio::test(flavor = "multi_thread")]
async fn an_old_paired_device_that_holds_the_account_space_reads_paired() {
    let relay = LocalRelay::start().await;
    let laptop = open(LAPTOP, &relay.url()).await;
    now(laptop.spaces().create()).unwrap();
    let dir = TempDir::new();
    let at = |pairing: bool| {
        let options = OpenOptions::new(LOCK)
            .path(dir.0.join("data"))
            .key_file(dir.0.join("phone.keys"));
        if pairing { options.pairing() } else { options }
    };
    let phone = Db::open(at(true)).await.unwrap();
    let paired = now(laptop
        .account()
        .pair(PairKind::Device, &now(phone.invitation())))
    .unwrap();
    now(phone.account().complete_pairing(&paired.answer)).unwrap();
    drop(phone);
    synced(&laptop).await;

    let phone = Db::open(at(false).relay(&relay.url())).await.unwrap();
    eventually("the phone holds the account's account space", || {
        crate::account::space(&lock(&phone.inner)).is_some()
    })
    .await;
    {
        // As a database from before the note: no `joined` row any more,
        // and no origin.
        let mut inner = lock(&phone.inner);
        assert!(!inner.view.joined().unwrap());
        inner.view.clear_origin().unwrap();
    }
    drop(phone);

    let phone = Db::open(at(false)).await.unwrap();
    assert_eq!(phone.account().origin(), Some(AccountOrigin::Paired));
}
