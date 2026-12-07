//! The confirmations of one push answer (NOC-823): every change the
//! answer confirms is recorded in one commit, so they land together or
//! not at all.

use ncdb_core::ids::{ChangeId as CoreChangeId, SpaceId as CoreSpaceId};

use super::pushed;
use crate::Db;
use crate::db::lock;
use crate::sync::tests::support::*;
use crate::sync::wire::Pushed;
use crate::value::Value;

const ME: Who = 1;

/// A database whose relay is cut off, with a space and `n` changes of
/// this member's in it that the relay has not confirmed.
async fn unconfirmed(n: usize) -> (LocalRelay, Db, CoreSpaceId, Vec<CoreChangeId>) {
    let relay = LocalRelay::start().await;
    relay.proxy.cut();
    let db = open(ME, &relay.url()).await;
    let space = db.spaces().create().await.unwrap();
    let mut ids = Vec::new();
    for _ in 0..n {
        let written = space
            .write(|tx| {
                tx.create("tasks", [("title", Value::from("pushed"))])?;
                Ok(())
            })
            .await
            .unwrap();
        ids.push(written.change.0);
    }
    let id = space.id().0;
    (relay, db, id, ids)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_whose_confirmations_fail_confirms_none_of_its_changes() {
    let (_relay, db, space, ids) = unconfirmed(2).await;
    {
        let mut inner = lock(&db.inner);
        // A position the log cannot hold fails the second confirmation.
        let results = vec![Pushed::Accepted(1_000), Pushed::Accepted(u64::MAX)];
        assert!(pushed(&mut inner, space, &ids, results).is_err());
        let unconfirmed: Vec<CoreChangeId> = inner
            .view
            .unconfirmed(space)
            .unwrap()
            .iter()
            .map(|change| change.id())
            .collect();
        assert!(unconfirmed.contains(&ids[0]), "the log kept a confirmation");
    }
    assert!(!db.sync().is_confirmed(crate::ChangeId(ids[0])));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_confirms_every_change_it_accepts() {
    let (_relay, db, space, ids) = unconfirmed(3).await;
    {
        let mut inner = lock(&db.inner);
        let results = vec![
            Pushed::Accepted(1_000),
            Pushed::Duplicate(1_001),
            Pushed::Accepted(1_002),
        ];
        assert_eq!(pushed(&mut inner, space, &ids, results).unwrap(), None);
        let unconfirmed = inner.view.unconfirmed(space).unwrap();
        assert!(unconfirmed.iter().all(|change| !ids.contains(&change.id())));
    }
    for id in &ids {
        assert!(db.sync().is_confirmed(crate::ChangeId(*id)));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_transient_code_keeps_the_confirmations_before_it() {
    let (_relay, db, space, ids) = unconfirmed(2).await;
    {
        let mut inner = lock(&db.inner);
        let results = vec![
            Pushed::Accepted(1_000),
            Pushed::Rejected("rate_limited".to_owned()),
        ];
        let stopped = pushed(&mut inner, space, &ids, results).unwrap();
        assert_eq!(stopped.as_deref(), Some("rate_limited"));
    }
    assert!(db.sync().is_confirmed(crate::ChangeId(ids[0])));
    assert!(!db.sync().is_confirmed(crate::ChangeId(ids[1])));
}
