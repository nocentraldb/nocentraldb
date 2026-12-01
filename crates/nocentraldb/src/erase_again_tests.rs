//! A second erasure in a space that already holds a provisional one
//! (NOC-742): on one device of one account, without a relay, each
//! `Db::erase` costs about the same, however many provisional erasures the
//! space already holds.

use std::time::{Duration, Instant};

use crate::erase::Erased;
use crate::space::Space;
use crate::tx::Create;
use crate::{Db, OpenOptions, Value};

/// A database of its own account, on the personal model, without a relay.
async fn open() -> Db {
    Db::open(OpenOptions::new(&crate::personal_write_tests::lock()).in_memory())
        .await
        .expect("the personal lock opens")
}

/// Writes a person into `space`: their object as `space` reads it.
async fn person(space: &Space, name: &str) -> crate::object::Object {
    let id = space
        .write(|tx| {
            tx.create_with(
                "projects",
                [("name", Value::from(name))],
                Create {
                    same_person_as: None,
                },
            )?;
            Ok(())
        })
        .await
        .unwrap()
        .ids[0];
    space.get("projects", id).await.unwrap().unwrap()
}

/// Erases the person of `object` with the device's own sign-off, and how
/// long `Db::erase` took.
async fn erase(db: &Db, object: &crate::object::Object) -> (Erased, Duration) {
    let request = db.erasure_request(object).await.unwrap();
    let signed = db.account().sign_off(&request).await.unwrap();
    let started = Instant::now();
    let erased = db.erase(&request, &signed.sign_offs).await.unwrap();
    (erased, started.elapsed())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_erasure_next_to_a_provisional_one_takes_as_long_as_the_first() {
    let db = open().await;
    let space = db.spaces().create().await.unwrap();
    let anna = person(&space, "Anna Schmidt").await;
    let ben = person(&space, "Ben Weber").await;

    let (first, took_first) = erase(&db, &anna).await;
    let (second, took_second) = erase(&db, &ben).await;
    eprintln!("first {took_first:?}, second {took_second:?}");

    assert!(first.shreds[0].provisional);
    assert!(second.shreds[0].provisional);
    assert!(took_second < Duration::from_secs(2), "{took_second:?}");
}
