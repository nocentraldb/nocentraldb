//! A space's stored files go up one wave at a time (NOC-1110): a session
//! asks for and puts at most as many parts as go up at once, then goes
//! back to its loop, where it reads what arrived and lets other spaces
//! push, before the next wave. Before, it asked for every waiting file of
//! the space and put all their parts before it read again, so on a slow
//! line nothing synced for as long as the whole backlog took.

use super::super::http_faults::{self, Mode};
use super::stored_files::{A, B, add, held, lock, parts, parts_relay, received, share};
use super::support::*;
use crate::value::Value;

/// More small files than go up at once: two waves of one part each.
const FILES: usize = 8;

/// One wave: as many parts as go up at once.
const WAVE: usize = 4;

/// A's files, each named by a task of its own, written to `space` while
/// A's sync is paused, so that its next push finds all of them waiting.
fn backlog(a: &crate::Db, space: &crate::Space) {
    now(a.sync().pause());
    for _ in 0..FILES {
        let file = add(space, 3_000);
        now(space.create("tasks", [("original", Value::from(file))])).unwrap();
    }
    now(a.sync().resume());
}

/// How many puts to `relay` ended, at whichever of its ports.
fn ended(relay: &LocalRelay) -> usize {
    http_faults::puts(relay.addr.port()).len() + http_faults::puts(relay.proxy.addr.port()).len()
}

/// How many upload requests A asked.
fn asked(a: &crate::Db) -> u32 {
    crate::db::lock(&a.inner).loads.push_test.asked
}

/// Lets the parts held now go through and holds every later one.
fn next_wave_held(relay: &LocalRelay) {
    parts(relay, Mode::HoldNew);
}

#[tokio::test(flavor = "multi_thread")]
async fn at_most_one_wave_of_files_is_asked_for_at_a_time() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    // The relay holds the space, so no file is asked for before it.
    synced(&a).await;
    parts(&relay, Mode::Hold);
    backlog(&a, &space);
    eventually("the first wave is held", || held(&relay) == WAVE).await;
    assert_eq!(
        asked(&a),
        WAVE as u32,
        "only the files of one wave are asked for"
    );

    parts(&relay, Mode::Pass);
    eventually("every file goes up", || {
        space.status().current().files_waiting == 0
    })
    .await;
    assert_eq!(ended(&relay), FILES);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_of_another_device_arrives_between_two_waves() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    parts(&relay, Mode::Hold);
    backlog(&a, &space);
    eventually("the first wave is held", || held(&relay) == WAVE).await;
    let of_b = now(b.spaces().get(space.id())).unwrap();
    let task = now(of_b.create("tasks", [("estimate", Value::from(1.0))]))
        .unwrap()
        .ids[0];
    synced(&b).await;

    next_wave_held(&relay);
    eventually("the second wave is held", || held(&relay) == FILES).await;
    eventually("B's change reaches A while the second wave is held", || {
        received(&a, space.id(), task)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn another_space_pushes_between_two_waves() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    let other = now(a.spaces().create()).unwrap();
    share(&a, &b, &other).await;
    parts(&relay, Mode::Hold);
    backlog(&a, &space);
    eventually("the first wave is held", || held(&relay) == WAVE).await;
    let task = now(other.create("tasks", [("estimate", Value::from(1.0))]))
        .unwrap()
        .ids[0];

    next_wave_held(&relay);
    eventually("the second wave is held", || held(&relay) == FILES).await;
    eventually("A's change in the other space reaches B", || {
        received(&b, other.id(), task)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pause_between_two_waves_drops_the_wave_that_goes_up() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    parts(&relay, Mode::Hold);
    backlog(&a, &space);
    eventually("the first wave is held", || held(&relay) == WAVE).await;
    next_wave_held(&relay);
    eventually("the second wave is held", || held(&relay) == FILES).await;

    now(a.sync().pause());
    parts(&relay, Mode::Pass);
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    assert_eq!(ended(&relay), WAVE, "only the first wave went up");

    now(a.sync().resume());
    eventually("every file goes up after the resume", || {
        space.status().current().files_waiting == 0
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_close_between_two_waves_drops_the_wave_that_goes_up() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    parts(&relay, Mode::Hold);
    backlog(&a, &space);
    eventually("the first wave is held", || held(&relay) == WAVE).await;
    next_wave_held(&relay);
    eventually("the second wave is held", || held(&relay) == FILES).await;

    drop(space);
    drop(a);
    parts(&relay, Mode::Pass);
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    assert_eq!(ended(&relay), WAVE, "only the first wave went up");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_move_of_a_file_half_up_waits_for_its_last_wave() {
    use std::time::Duration;

    use super::stored_files::bytes;
    use crate::File;

    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let old = now(a.spaces().create()).unwrap();
    share(&a, &b, &old).await;
    let new = now(a.spaces().create()).unwrap();
    share(&a, &b, &new).await;
    // Five parts: four in the first wave, one in the second.
    let len = 4 * ncdb_core::sealed_file::PART + 100_000;
    parts(&relay, Mode::Hold);
    let file = add(&old, len);
    let task = now(old.create("tasks", [("original", Value::from(file))]))
        .unwrap()
        .ids[0];
    eventually("the first wave is held", || held(&relay) == WAVE).await;
    next_wave_held(&relay);
    eventually("the second wave is held", || held(&relay) == WAVE + 1).await;

    let moving = {
        let (old, new) = (old.clone(), new.clone());
        tokio::spawn(async move {
            let read = now(old.get("tasks", task)).unwrap().unwrap();
            tokio::time::timeout(Duration::from_secs(30), old.move_objects(&[read], &new))
                .await
                .expect("the move ends in time")
                .map(|moved| moved.ids[0])
        })
    };
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(
        !moving.is_finished(),
        "the move waits for the file's last wave"
    );
    parts(&relay, Mode::Pass);
    let id = moving.await.unwrap().unwrap();

    eventually("B receives the moved task", || received(&b, new.id(), id)).await;
    let theirs = now(b.spaces().get(new.id())).unwrap();
    let file: File = now(theirs.get("tasks", id))
        .unwrap()
        .unwrap()
        .get::<File>("original")
        .unwrap()
        .unwrap();
    // Five parts of 8 MiB take B about 10 s of CPU to fetch and open in a
    // debug build, and far longer on a busy runner.
    tokio::time::timeout(Duration::from_secs(120), theirs.files().keep(&file))
        .await
        .expect("keep ends in time")
        .unwrap();
    let mut read = Vec::new();
    std::io::Read::read_to_end(&mut now(theirs.files().reader(&file)).unwrap(), &mut read).unwrap();
    assert!(read == bytes(len), "the moved file is whole");
}

#[tokio::test(flavor = "multi_thread")]
async fn two_spaces_with_files_waiting_take_turns_wave_by_wave() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let one = now(a.spaces().create()).unwrap();
    let two = now(a.spaces().create()).unwrap();
    synced(&a).await;
    now(a.sync().pause());
    for space in [&one, &two] {
        for _ in 0..FILES {
            let file = add(space, 3_000);
            now(space.create("tasks", [("original", Value::from(file))])).unwrap();
        }
    }
    now(a.sync().resume());
    eventually("every file goes up", || {
        one.status().current().files_waiting == 0 && two.status().current().files_waiting == 0
    })
    .await;
    let waves = crate::db::lock(&a.inner).loads.push_test.waves.clone();
    assert_eq!(waves.len(), 4, "two waves for each space: {waves:?}");
    assert!(
        waves.windows(2).all(|pair| pair[0] != pair[1]),
        "no space has two waves in a row while the other waits: {waves:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_refused_for_the_quota_is_asked_for_once_across_the_waves() {
    let relay = LocalRelay::with_file_bytes(200_000).await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    synced(&a).await;
    now(a.sync().pause());
    // Too large for the quota; the files after it fit, in two waves.
    let refused = add(&space, 300_000);
    now(space.create("tasks", [("original", Value::from(refused))])).unwrap();
    for _ in 0..FILES {
        let file = add(&space, 3_000);
        now(space.create("tasks", [("original", Value::from(file))])).unwrap();
    }
    now(a.sync().resume());
    eventually("every file that fits goes up", || {
        space.status().current().files_waiting == 1
    })
    .await;
    synced(&a).await;
    assert!(space.status().current().file_quota, "the quota is reported");
    // Each file that fits is asked for twice: for its parts, then for its
    // commit; the refused one once in the pass, not once per wave. A later
    // push of the space starts a pass of its own and may ask for it once
    // more, as before.
    let asked = asked(&a);
    assert!(
        (2 * FILES as u32 + 1..=2 * FILES as u32 + 2).contains(&asked),
        "{asked} requests"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_removed_between_two_waves_goes_on_syncing_its_other_spaces() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    let other = now(a.spaces().create()).unwrap();
    share(&a, &b, &other).await;
    let of_b = now(b.spaces().get(space.id())).unwrap();
    synced(&b).await;
    parts(&relay, Mode::Hold);
    backlog(&b, &of_b);
    eventually("B's first wave is held", || held(&relay) == WAVE).await;
    now(space.members().remove(b.member())).unwrap();
    synced(&a).await;

    next_wave_held(&relay);
    let task = now(other.create("tasks", [("estimate", Value::from(1.0))]))
        .unwrap()
        .ids[0];
    eventually("A's change in the other space reaches B", || {
        received(&b, other.id(), task)
    })
    .await;
    assert_eq!(
        b.sync().current().connection,
        crate::sync::Connection::Connected
    );
    parts(&relay, Mode::Pass);
}
