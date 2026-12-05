//! An inline file between two devices through the relay (RFC 0022, "The
//! inline file"; NOC-803): it is in the log, so the member that receives
//! the change holds the file's bytes and reads them at once, without a
//! further request.

use super::support::*;
use crate::members::{AddMember, Role};
use crate::value::Value;
use crate::{Db, InlineFile};

const A: Who = 1;
const B: Who = 2;

/// The test model with `tasks.preview`, an inline file.
fn lock() -> String {
    let lock = LOCK.replacen(
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },"#,
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },
        "preview": { "inline": true, "rule": 1, "since": 1, "type": "ncdb/file" },"#,
        1,
    );
    assert!(lock.contains(r#""preview""#));
    lock
}

fn preview(db: &Db, space: crate::SpaceId, task: crate::ObjectId) -> Option<InlineFile> {
    let space = now(db.spaces().get(space)).ok()?;
    now(space.get("tasks", task))
        .unwrap()?
        .get::<InlineFile>("preview")
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_reads_an_inline_file_it_received() {
    let relay = LocalRelay::start().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    let bytes: Vec<u8> = (0..150_000u32).map(|i| (i % 253) as u8).collect();
    let file = InlineFile::new(bytes, "image/webp")
        .unwrap()
        .name("note.webp");
    let task = now(space.create("tasks", [("preview", Value::from(file.clone()))]))
        .unwrap()
        .ids[0];
    let writer = AddMember {
        role: Role::Writer,
        fingerprint: None,
    };
    now(space.members().add(&now(b.invitation()), writer)).unwrap();
    synced(&a).await;

    eventually("B reads the preview", || {
        preview(&b, space.id(), task).as_ref() == Some(&file)
    })
    .await;
}
