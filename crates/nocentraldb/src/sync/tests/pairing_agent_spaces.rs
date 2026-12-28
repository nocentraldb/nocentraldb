//! Pairing an agent into the spaces the person chose for it, in the same
//! call (RFC 0010, "Which spaces an agent joins"; RFC 0019, "In the SDK";
//! RFC 0009, "Accounts and devices"; Carsten, 2026-12-12, NOC-925;
//! 2026-12-13, NOC-929): the device that pairs the agent adds it to each
//! chosen space with its role once the relay took the answer, and returns
//! one `AgentAdded` notice per space. Every chosen space must be one this
//! device holds and administers, or the pairing is refused before anything
//! is added or answered.

use std::time::Duration;

use super::pairing_challenge::{laptop_on_disk, posted, requests, shown, waiting};
use super::support::*;
use crate::db::{Db, OpenOptions};
use crate::error::ErrorCode;
use crate::id::SpaceId;
use crate::members::{AddMember, NoticeCode, Role};
use crate::value::Value;

/// The laptop, the account's first device.
const LAPTOP: Who = 1;

/// A database waiting to be paired as an agent, syncing with the relay at
/// `url`.
async fn agent(url: &str) -> Db {
    Db::open(
        OpenOptions::new(LOCK)
            .in_memory()
            .relay(url)
            .pairing()
            .agent(),
    )
    .await
    .expect("the test lock opens")
}

/// The laptop with two app spaces, each holding one task, which the relay
/// holds; the spaces and their tasks' ids.
async fn laptop(relay: &LocalRelay) -> (Db, [(crate::Space, crate::ObjectId); 2]) {
    let laptop = open(LAPTOP, &relay.url()).await;
    let mut spaces = Vec::new();
    for title in ["project", "notes"] {
        let space = now(laptop.spaces().create()).unwrap();
        let task = now(space.write(|tx| {
            tx.create("tasks", [("title", Value::from(title))])?;
            Ok(())
        }))
        .unwrap()
        .ids[0];
        spaces.push((space, task));
    }
    synced(&laptop).await;
    let [first, second] = <[_; 2]>::try_from(spaces).ok().unwrap();
    (laptop, [first, second])
}

/// The role of `member` in `space` as `db` holds it, if it is a member.
async fn role(db: &Db, space: SpaceId, member: crate::MemberId) -> Option<Role> {
    let members = handle(db, space.0).members().list().await.unwrap();
    members
        .into_iter()
        .find(|info| info.id == member)
        .and_then(|info| info.role)
}

/// Waits until `db` holds the object `task` of `space`.
async fn holds(db: &Db, space: SpaceId, task: crate::ObjectId) {
    eventually("the agent holds the space's task", || {
        now(db.spaces().get(space))
            .ok()
            .is_some_and(|space| now(space.get("tasks", task)).unwrap().is_some())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_paired_through_the_mailbox_with_the_typed_words_joins_two_spaces_with_their_roles_and_syncs()
 {
    let relay = LocalRelay::server(None).await;
    let (laptop, [(project, in_project), (notes, in_notes)]) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    let agent = agent(&relay.url()).await;
    let request = posted(&agent, &identity).await;
    let chosen = requests(&mut followed, 1).await.remove(0);
    chosen.challenge().await.unwrap();
    let words = shown(&request).await;

    let spaces = [(project.id(), Role::Writer), (notes.id(), Role::Reader)];
    let accepted = chosen.accept_agent(words, &spaces).await.unwrap();
    let added: Vec<_> = accepted
        .added
        .iter()
        .map(|(space, notice)| (*space, notice.code))
        .collect();
    assert_eq!(
        added,
        [
            (project.id(), NoticeCode::AgentAdded),
            (notes.id(), NoticeCode::AgentAdded)
        ]
    );
    assert_eq!(
        accepted.added[0].1.text,
        "This agent was added to this space and reads its whole history."
    );
    assert!(accepted.ask_admins.is_empty());
    assert_eq!(
        role(&laptop, project.id(), agent.member()).await,
        Some(Role::Writer)
    );
    assert_eq!(
        role(&laptop, notes.id(), agent.member()).await,
        Some(Role::Reader)
    );

    let notices = tokio::time::timeout(Duration::from_secs(10), request.completed())
        .await
        .expect("completed in time")
        .unwrap();
    assert_eq!(notices[0].code, NoticeCode::AgentPaired);
    // The agent syncs both spaces, and writes where it is a writer.
    holds(&agent, project.id(), in_project).await;
    holds(&agent, notes.id(), in_notes).await;
    let joined = now(agent.spaces().get(project.id())).unwrap();
    let written = now(joined.write(|tx| {
        tx.create("tasks", [("title", Value::from("from the agent"))])?;
        Ok(())
    }))
    .unwrap()
    .ids[0];
    holds(&laptop, project.id(), written).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_paired_with_one_scan_joins_the_chosen_space_once_the_relay_took_the_answer() {
    let relay = LocalRelay::server(None).await;
    let (laptop, [(project, in_project), (notes, _)]) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let agent = agent(&relay.url()).await;
    let wait = agent.account().wait_for_pairing(&identity).await.unwrap();
    let scanned = now(agent.invitation());
    let paired = laptop
        .account()
        .pair_agent_through_relay(&scanned, &[(project.id(), Role::Reader)])
        .await
        .unwrap();
    let added: Vec<_> = paired
        .added
        .iter()
        .map(|(space, notice)| (*space, notice.code))
        .collect();
    assert_eq!(added, [(project.id(), NoticeCode::AgentAdded)]);
    assert_eq!(
        role(&laptop, project.id(), agent.member()).await,
        Some(Role::Reader)
    );
    assert_eq!(role(&laptop, notes.id(), agent.member()).await, None);
    let notices = wait.completed().await.unwrap();
    assert_eq!(notices[0].code, NoticeCode::AgentPaired);
    holds(&agent, project.id(), in_project).await;
}

/// A space of another member where the laptop is a writer, not an admin,
/// which the laptop holds.
async fn shared_with(laptop: &Db, relay: &LocalRelay) -> SpaceId {
    let friend = open(3, &relay.url()).await;
    let shared = now(friend.spaces().create()).unwrap();
    let invitation = now(laptop.invitation());
    let writer = AddMember {
        role: Role::Writer,
        fingerprint: None,
    };
    now(shared.members().add(&invitation, writer)).unwrap();
    synced(&friend).await;
    eventually("the laptop holds the shared space", || {
        now(laptop.spaces().get(shared.id())).is_ok()
    })
    .await;
    assert_eq!(
        role(laptop, shared.id(), laptop.member()).await,
        Some(Role::Writer)
    );
    shared.id()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_space_the_device_does_not_administer_refuses_the_pairing_before_anything_is_added_or_answered()
 {
    let relay = LocalRelay::server(None).await;
    let (laptop, [(project, _), _]) = laptop(&relay).await;
    let shared = shared_with(&laptop, &relay).await;
    let identity = laptop.account().identity().unwrap();

    // With one scan: nothing reaches the relay, so the agent keeps waiting.
    let agent = agent(&relay.url()).await;
    let _wait = agent.account().wait_for_pairing(&identity).await.unwrap();
    let scanned = now(agent.invitation());
    let spaces = [(project.id(), Role::Writer), (shared, Role::Writer)];
    let refused = laptop
        .account()
        .pair_agent_through_relay(&scanned, &spaces)
        .await
        .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::NotAllowed);
    assert_eq!(role(&laptop, project.id(), agent.member()).await, None);
    assert_eq!(agent.account().identity(), None, "no answer sent");

    // Through the mailbox: the request stays open, unanswered.
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    let asking = self::agent(&relay.url()).await;
    let request = posted(&asking, &identity).await;
    let chosen = requests(&mut followed, 1).await.remove(0);
    chosen.challenge().await.unwrap();
    let words = shown(&request).await;
    let refused = chosen.accept_agent(words, &spaces).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::NotAllowed);
    assert_eq!(role(&laptop, project.id(), asking.member()).await, None);
    assert!(laptop.lock().view.answered_pairings().unwrap().is_empty());
    assert_eq!(
        laptop.account().pairing_requests().unwrap().current().len(),
        1,
        "the request stays open"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_request_accepted_with_spaces_is_invalid_and_stays_open() {
    let relay = LocalRelay::server(None).await;
    let (laptop, [(project, _), _]) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    let phone = waiting(&relay.url()).await;
    let request = posted(&phone, &identity).await;
    let chosen = requests(&mut followed, 1).await.remove(0);
    chosen.challenge().await.unwrap();
    let words = shown(&request).await;
    let refused = chosen
        .accept_agent(words, &[(project.id(), Role::Writer)])
        .await
        .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::InvalidValue);
    assert_eq!(role(&laptop, project.id(), phone.member()).await, None);
    assert_eq!(phone.account().identity(), None, "no answer sent");
    // The person can still pair it as a device.
    chosen.accept(words).await.unwrap();
}

fn failed_add() -> crate::error::Error {
    crate::error::Error::new(ErrorCode::StorageFailed, "an add the test made fail")
}

#[tokio::test(flavor = "multi_thread")]
async fn an_owed_add_through_the_mailbox_adds_the_agent_to_its_spaces_with_their_roles_on_the_next_connection()
 {
    let relay = LocalRelay::server(None).await;
    let (laptop, [(project, _), (notes, _)]) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    let agent = agent(&relay.url()).await;
    let request = posted(&agent, &identity).await;
    let chosen = requests(&mut followed, 1).await.remove(0);
    chosen.challenge().await.unwrap();
    let words = shown(&request).await;
    crate::pairing::fail_next_adds(agent.member(), u32::MAX, failed_add());
    let spaces = [(project.id(), Role::Reader), (notes.id(), Role::Writer)];
    let failed = chosen.accept_agent(words, &spaces).await.unwrap_err();
    assert_eq!(failed.code(), ErrorCode::StorageFailed);
    assert_eq!(role(&laptop, project.id(), agent.member()).await, None);

    // The next connection to the relay tries the adds again, with the
    // spaces and roles the person chose.
    crate::pairing::fail_next_adds(agent.member(), 0, failed_add());
    laptop.sync().pause().await;
    laptop.sync().resume().await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while role(&laptop, notes.id(), agent.member()).await.is_none() {
        assert!(tokio::time::Instant::now() < deadline, "added in time");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        role(&laptop, project.id(), agent.member()).await,
        Some(Role::Reader)
    );
    assert_eq!(
        role(&laptop, notes.id(), agent.member()).await,
        Some(Role::Writer)
    );
    assert!(laptop.lock().view.answered_pairings().unwrap().is_empty());
    assert!(
        laptop
            .lock()
            .view
            .pairing_spaces(chosen.id())
            .unwrap()
            .is_empty()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_owed_add_through_the_mailbox_adds_the_agent_to_its_spaces_with_their_roles_when_the_database_opens_again()
 {
    let relay = LocalRelay::server(None).await;
    let dir = TempDir::new();
    let laptop = laptop_on_disk(&dir, &relay.url(), true).await;
    let project = laptop.spaces().list().await.unwrap()[0].id;
    let notes = now(laptop.spaces().create()).unwrap().id();
    synced(&laptop).await;
    let identity = laptop.account().identity().unwrap();
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    let agent = agent(&relay.url()).await;
    let request = posted(&agent, &identity).await;
    let chosen = requests(&mut followed, 1).await.remove(0);
    chosen.challenge().await.unwrap();
    let words = shown(&request).await;
    // Every add fails, as when the device stops after the relay took the
    // answer and before it added the agent anywhere.
    crate::pairing::fail_next_adds(agent.member(), u32::MAX, failed_add());
    let spaces = [(project, Role::Reader), (notes, Role::Writer)];
    let failed = chosen.accept_agent(words, &spaces).await.unwrap_err();
    assert_eq!(failed.code(), ErrorCode::StorageFailed);
    assert_eq!(laptop.lock().view.answered_pairings().unwrap().len(), 1);
    let id = chosen.id();
    drop((chosen, followed));
    drop(laptop);

    // The database closed with the adds owed; opening it again, offline so
    // that no connection adds them, adds the agent to both spaces with the
    // roles the person chose.
    crate::pairing::fail_next_adds(agent.member(), 0, failed_add());
    let offline = OpenOptions::new(LOCK)
        .path(dir.0.join("laptop"))
        .key_file(dir.0.join("laptop.keys"));
    let laptop = Db::open(offline).await.expect("the test lock opens");
    assert_eq!(
        role(&laptop, project, agent.member()).await,
        Some(Role::Reader)
    );
    assert_eq!(
        role(&laptop, notes, agent.member()).await,
        Some(Role::Writer)
    );
    assert!(laptop.lock().view.answered_pairings().unwrap().is_empty());
    assert!(laptop.lock().view.pairing_spaces(id).unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_word_for_an_agent_names_its_position_and_the_tries_left_and_adds_nothing() {
    let relay = LocalRelay::server(None).await;
    let (laptop, [(project, _), _]) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    let agent = agent(&relay.url()).await;
    let request = posted(&agent, &identity).await;
    let chosen = requests(&mut followed, 1).await.remove(0);
    chosen.challenge().await.unwrap();
    let words = shown(&request).await;
    let spaces = [(project.id(), Role::Writer)];

    // NOC-1039: the second word is wrong, then the first.
    let wrong = chosen
        .accept_agent([words[0], "wrong"], &spaces)
        .await
        .unwrap_err();
    assert_eq!(wrong.code(), ErrorCode::InvalidValue);
    assert_eq!((wrong.position(), wrong.tries_left()), (Some(2), Some(2)));
    let wrong = chosen
        .accept_agent(["wrong", words[1]], &spaces)
        .await
        .unwrap_err();
    assert_eq!((wrong.position(), wrong.tries_left()), (Some(1), Some(1)));
    assert_eq!(role(&laptop, project.id(), agent.member()).await, None);
    chosen.accept_agent(words, &spaces).await.unwrap();
    assert_eq!(
        role(&laptop, project.id(), agent.member()).await,
        Some(Role::Writer)
    );
}
