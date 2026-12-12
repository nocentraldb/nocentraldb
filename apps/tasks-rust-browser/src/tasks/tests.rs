//! The example's calls natively, on a database in memory without a relay.

use super::*;

#[tokio::test(flavor = "current_thread")]
async fn written_tasks_read_back_through_the_index_in_title_order() {
    let db = open(None, false).await.unwrap();
    let space = db.spaces().create().await.unwrap().id();
    add(&db, space, "water the plants").await.unwrap();
    add(&db, space, "buy bread").await.unwrap();
    assert_eq!(
        open_titles(&db).await.unwrap(),
        ["buy bread", "water the plants"]
    );
    until_listed(&db, "buy bread").await.unwrap();
}

#[tokio::test(flavor = "current_thread")]
async fn a_failure_names_the_sdks_error_code() {
    let db = open(None, false).await.unwrap();
    let missing: SpaceId = db.spaces().create().await.unwrap().id();
    let other = open(None, false).await.unwrap();
    let error = add(&other, missing, "a task").await.unwrap_err();
    assert!(error.starts_with("NotFound: "), "{error}");
}
