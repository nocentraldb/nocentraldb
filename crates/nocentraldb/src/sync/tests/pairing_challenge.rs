//! The challenge of a request without a scan (RFC 0019, "The challenge"
//! and "In the SDK"): the account's device draws two positions and sends
//! them through the relay, the new device shows only its words at those
//! positions, and the account's device pairs it only when the person types
//! both, with at most three pairs of words. The account's device keeps the
//! invitation it held at the challenge, ignores a replay with other bytes
//! under that request id, and keeps the invitation and the positions
//! across a restart, or declines the request (pm, 2026-12-13 and
//! 2026-12-17, NOC-934).

use std::time::Duration;

use futures_util::StreamExt;
use ncdb_core::mailbox::{self as core, MailboxRecord};

use super::support::*;
use crate::db::{Db, OpenOptions};
use crate::error::ErrorCode;
use crate::keys::{Keys, Secrets};
use crate::mailbox::IncomingPairing;
use crate::members::NoticeCode;
use crate::sync::wire::Answer;

/// The laptop, the account's first device.
pub(super) const LAPTOP: Who = 1;

/// A new database waiting to be paired, syncing with the relay at `url`.
pub(super) async fn waiting(url: &str) -> Db {
    Db::open(OpenOptions::new(LOCK).in_memory().relay(url).pairing())
        .await
        .expect("the test lock opens")
}

/// The laptop at `options`; on its first open it creates an app space the
/// relay holds, so that the relay serves the account's mailbox.
pub(super) async fn laptop_at(options: OpenOptions, first: bool) -> Db {
    let laptop = Db::open_as(options, [LAPTOP; 32], [LAPTOP ^ 0x80; 32], account())
        .await
        .expect("the test lock opens");
    if first {
        now(laptop.spaces().create()).unwrap();
    }
    synced(&laptop).await;
    laptop
}

/// The request `db` posts to the account `identity`, once a device of the
/// account follows the mailbox.
pub(super) async fn posted(db: &Db, identity: &str) -> crate::PairingRequest {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match db.account().request_pairing(identity).await {
                Ok(request) => return request,
                Err(error) if error.code() == ErrorCode::UnknownMailbox => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                Err(error) => panic!("{error:?}"),
            }
        }
    })
    .await
    .expect("no mailbox in time")
}

/// The next list of requests the stream yields that holds `count`.
pub(super) async fn requests(
    stream: &mut (impl futures_core::Stream<Item = Vec<IncomingPairing>> + Unpin),
    count: usize,
) -> Vec<IncomingPairing> {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let list = stream.next().await.expect("the stream goes on");
            if list.len() == count {
                return list;
            }
        }
    })
    .await
    .expect("the requests in time")
}

/// The words the new device shows once it was challenged.
pub(super) async fn shown(request: &crate::PairingRequest) -> [&'static str; 2] {
    tokio::time::timeout(Duration::from_secs(10), request.challenged())
        .await
        .expect("challenged in time")
        .unwrap()
        .words()
}

/// A laptop of the account that follows its mailbox, a phone waiting to
/// be paired, the phone's request, and the laptop's view of it. The laptop
/// follows while the test holds the last of them, the stream.
pub(super) async fn asked(
    relay: &LocalRelay,
) -> (
    Db,
    Db,
    crate::PairingRequest,
    IncomingPairing,
    impl futures_core::Stream<Item = Vec<IncomingPairing>>,
) {
    let laptop = laptop_at(OpenOptions::new(LOCK).in_memory().relay(&relay.url()), true).await;
    let identity = laptop.account().identity().unwrap();
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    let phone = waiting(&relay.url()).await;
    let request = posted(&phone, &identity).await;
    let chosen = requests(&mut followed, 1).await.remove(0);
    (laptop, phone, request, chosen, followed)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_new_device_shows_only_the_two_words_at_the_positions_the_laptop_drew() {
    let relay = LocalRelay::server(None).await;
    let (_laptop, phone, request, chosen, _followed) = asked(&relay).await;
    let positions = chosen.challenge().await.unwrap();
    let [first, second] = positions;
    assert!((1..=32).contains(&first) && first < second && second <= 32);

    let challenge = tokio::time::timeout(Duration::from_secs(10), request.challenged())
        .await
        .expect("challenged in time")
        .unwrap();
    assert_eq!(challenge.positions(), positions);
    let words = now(phone.invitation()).fingerprint().words();
    assert_eq!(challenge.words(), [words[first - 1], words[second - 1]]);

    // Letter case and the spacing around a word do not matter.
    let [a, b] = challenge.words();
    let accepted = chosen
        .accept([a.to_uppercase().as_str(), format!("  {b} ").as_str()])
        .await
        .unwrap();
    assert_eq!(accepted.added.len(), 1);
    let notices = tokio::time::timeout(Duration::from_secs(10), request.completed())
        .await
        .expect("completed in time")
        .unwrap();
    assert_eq!(notices[0].code, NoticeCode::DevicePaired);
}

#[tokio::test(flavor = "multi_thread")]
async fn accept_needs_a_challenge_and_a_request_is_challenged_once() {
    let relay = LocalRelay::server(None).await;
    let (_laptop, _phone, request, chosen, _followed) = asked(&relay).await;
    let early = chosen.accept(["one", "two"]).await.unwrap_err();
    assert_eq!(early.code(), ErrorCode::NotAllowed);
    chosen.challenge().await.unwrap();
    let again = chosen.challenge().await.unwrap_err();
    assert_eq!(again.code(), ErrorCode::NotAllowed);
    // The positions the new device shows are the first ones.
    let words = shown(&request).await;
    chosen.accept(words).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_word_names_first_or_second_and_the_third_wrong_pair_declines() {
    let relay = LocalRelay::server(None).await;
    let (_laptop, _phone, request, chosen, _followed) = asked(&relay).await;
    chosen.challenge().await.unwrap();
    let [a, b] = shown(&request).await;

    let wrong = chosen.accept(["wrong", b]).await.unwrap_err();
    assert_eq!(wrong.code(), ErrorCode::InvalidValue);
    assert!(wrong.to_string().contains("first"), "{wrong}");
    assert!(!wrong.to_string().contains("wrong"), "never a word");
    let wrong = chosen.accept([a, "wrong"]).await.unwrap_err();
    assert_eq!(wrong.code(), ErrorCode::InvalidValue);
    assert!(wrong.to_string().contains("second"), "{wrong}");

    let third = chosen.accept(["wrong", "wrong"]).await.unwrap_err();
    assert_eq!(third.code(), ErrorCode::PairingDeclined);
    let declined = tokio::time::timeout(Duration::from_secs(10), request.completed())
        .await
        .expect("in time")
        .unwrap_err();
    assert_eq!(declined.code(), ErrorCode::PairingDeclined);
    // Even the right words no longer pair it.
    let late = chosen.accept([a, b]).await.unwrap_err();
    assert!(
        [ErrorCode::NotAllowed, ErrorCode::PairingExpired].contains(&late.code()),
        "{late:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_follower_declines_before_a_challenge_and_challenged_rejects_as_completed() {
    let relay = LocalRelay::server(None).await;
    let (_laptop, _phone, request, chosen, _followed) = asked(&relay).await;
    chosen.decline().await.unwrap();
    let challenged = tokio::time::timeout(Duration::from_secs(10), request.challenged())
        .await
        .expect("in time")
        .unwrap_err();
    assert_eq!(challenged.code(), ErrorCode::PairingDeclined);
    let completed = request.completed().await.unwrap_err();
    assert_eq!(completed.code(), ErrorCode::PairingDeclined);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_new_device_reads_the_positions_after_a_reconnect() {
    let relay = LocalRelay::server(None).await;
    let (_laptop, phone, request, chosen, _followed) = asked(&relay).await;
    phone.sync().pause().await;
    let positions = chosen.challenge().await.unwrap();
    phone.sync().resume().await;
    let challenge = tokio::time::timeout(Duration::from_secs(10), request.challenged())
        .await
        .expect("challenged in time")
        .unwrap();
    assert_eq!(challenge.positions(), positions);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_replay_with_other_bytes_after_the_challenge_is_ignored() {
    let relay = LocalRelay::server(None).await;
    let (laptop, _phone, request, chosen, _followed) = asked(&relay).await;
    chosen.challenge().await.unwrap();
    let phone_member = chosen.member_id();

    // Another device's invitation, sealed to the same mailbox, arrives
    // under the phone's request id.
    let tablet = waiting(&relay.url()).await;
    let invitation = now(tablet.invitation());
    let (_, record) = crate::mailbox::follow(&laptop.lock()).unwrap();
    let record = MailboxRecord::decode(&record).unwrap();
    let sealed = core::seal_request(&record, &invitation.bytes()).unwrap();
    crate::mailbox::live(
        &mut laptop.lock(),
        Answer::PairingRequest {
            id: chosen.id(),
            member: invitation.member().0.0,
            posted_at: 1,
            until: u64::MAX / 2,
            sealed: sealed.to_vec(),
        },
    );

    let list = laptop.account().pairing_requests().unwrap().current();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].member_id(), phone_member);
    // accept checks against the invitation kept at the challenge: the
    // phone's words pair the phone.
    let words = shown(&request).await;
    list[0].accept(words).await.unwrap();
    let notices = tokio::time::timeout(Duration::from_secs(10), request.completed())
        .await
        .expect("completed in time")
        .unwrap();
    assert_eq!(notices[0].code, NoticeCode::DevicePaired);
}

/// The laptop at `dir`, on disk with its keys in a key file there, so that
/// it can restart; on its first open it creates an app space.
pub(super) async fn laptop_on_disk(dir: &TempDir, url: &str, first: bool) -> Db {
    let key_file = dir.0.join("laptop.keys");
    if !key_file.exists() {
        let keys = Keys::of_account(Secrets::new([LAPTOP; 32], [LAPTOP ^ 0x80; 32]), account());
        std::fs::write(&key_file, keys.encode()).unwrap();
    }
    let options = OpenOptions::new(LOCK)
        .path(dir.0.join("laptop"))
        .key_file(key_file)
        .relay(url);
    let laptop = Db::open(options).await.expect("the test lock opens");
    if first {
        now(laptop.spaces().create()).unwrap();
    }
    synced(&laptop).await;
    laptop
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_restart_the_laptop_still_checks_against_the_kept_invitation() {
    let relay = LocalRelay::server(None).await;
    let dir = TempDir::new();
    let laptop = laptop_on_disk(&dir, &relay.url(), true).await;
    let identity = laptop.account().identity().unwrap();
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    let phone = waiting(&relay.url()).await;
    let request = posted(&phone, &identity).await;
    let chosen = requests(&mut followed, 1).await.remove(0);
    let positions = chosen.challenge().await.unwrap();
    let words = shown(&request).await;
    drop((chosen, followed));
    drop(laptop);

    let laptop = laptop_on_disk(&dir, &relay.url(), false).await;
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    let restored = requests(&mut followed, 1).await.remove(0);
    // It keeps the positions: the request is challenged already.
    let again = restored.challenge().await.unwrap_err();
    assert_eq!(again.code(), ErrorCode::NotAllowed);
    assert_eq!(request.challenged().await.unwrap().positions(), positions);
    restored.accept(words).await.unwrap();
    let notices = tokio::time::timeout(Duration::from_secs(10), request.completed())
        .await
        .expect("completed in time")
        .unwrap();
    assert_eq!(notices[0].code, NoticeCode::DevicePaired);
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_restart_the_laptop_declines_a_request_it_cannot_restore() {
    let relay = LocalRelay::server(None).await;
    let dir = TempDir::new();
    let laptop = laptop_on_disk(&dir, &relay.url(), true).await;
    let identity = laptop.account().identity().unwrap();
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    let phone = waiting(&relay.url()).await;
    let request = posted(&phone, &identity).await;
    let chosen = requests(&mut followed, 1).await.remove(0);
    chosen.challenge().await.unwrap();
    drop((chosen, followed));
    drop(laptop);

    rusqlite::Connection::open(dir.0.join("laptop").join(crate::db::DATABASE_FILE))
        .unwrap()
        .execute_batch("UPDATE pairing_challenges SET first = 300")
        .unwrap();
    let laptop = laptop_on_disk(&dir, &relay.url(), false).await;
    let _followed = laptop.account().pairing_requests().unwrap().subscribe();
    let declined = tokio::time::timeout(Duration::from_secs(10), request.completed())
        .await
        .expect("in time")
        .unwrap_err();
    assert_eq!(declined.code(), ErrorCode::PairingDeclined);
}
