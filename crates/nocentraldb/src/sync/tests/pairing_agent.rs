//! `Account::pair_agent` on a device that stores nothing (RFC 0009,
//! "Accounts and devices"; RFC 0010, "Which spaces an agent joins" and
//! "Pairing the same member again"; Carsten, 2026-12-12, NOC-925;
//! 2026-12-13, NOC-929): the agent joins each chosen space with its role
//! before the answer is returned, with one `AgentAdded` notice per space,
//! and a choice this device cannot add it to refuses the whole pairing
//! before anything is added.

use super::support::{LOCK, now};
use crate::db::{Db, OpenOptions, lock};
use crate::error::ErrorCode;
use crate::id::SpaceId;
use crate::members::{Invitation, NoticeCode, Role};
use crate::pairing::PairKind;

fn open(options: OpenOptions) -> Db {
    now(Db::open(options)).expect("the database opens")
}

/// The laptop, which holds the account key, with two app spaces.
fn laptop() -> (Db, SpaceId, SpaceId) {
    let laptop = open(OpenOptions::new(LOCK).in_memory());
    let project = now(laptop.spaces().create()).unwrap().id();
    let notes = now(laptop.spaces().create()).unwrap().id();
    (laptop, project, notes)
}

/// The invitation of a database waiting to be paired as an agent.
fn agent() -> (Db, Invitation) {
    let agent = open(OpenOptions::new(LOCK).in_memory().pairing().agent());
    let invitation = now(agent.invitation());
    (agent, invitation)
}

fn role(db: &Db, space: SpaceId, member: crate::MemberId) -> Option<Role> {
    let space = now(db.spaces().get(space)).unwrap();
    now(space.members().list())
        .unwrap()
        .into_iter()
        .find(|info| info.id == member)
        .and_then(|info| info.role)
}

#[test]
fn an_agent_joins_each_chosen_space_with_its_role_before_the_answer() {
    let (laptop, project, notes) = laptop();
    let (agent, invitation) = agent();
    let spaces = [(project, Role::Reader), (notes, Role::Admin)];
    let paired = now(laptop.account().pair_agent(&invitation, &spaces)).unwrap();
    let added: Vec<_> = paired
        .added
        .iter()
        .map(|(space, notice)| (*space, notice.code))
        .collect();
    assert_eq!(
        added,
        [
            (project, NoticeCode::AgentAdded),
            (notes, NoticeCode::AgentAdded)
        ]
    );
    assert!(paired.ask_admins.is_empty());
    assert_eq!(role(&laptop, project, agent.member()), Some(Role::Reader));
    assert_eq!(role(&laptop, notes, agent.member()), Some(Role::Admin));
    let notices = now(agent.account().complete_pairing(&paired.answer)).unwrap();
    assert_eq!(notices[0].code, NoticeCode::AgentPaired);
}

#[test]
fn pair_with_the_agent_kind_and_pair_agent_without_spaces_add_it_nowhere() {
    let (laptop, project, _) = laptop();
    let (agent, invitation) = agent();
    let paired = now(laptop.account().pair_agent(&invitation, &[])).unwrap();
    assert!(paired.added.is_empty());
    let paired = now(laptop.account().pair(PairKind::Agent, &invitation)).unwrap();
    assert!(paired.added.is_empty());
    assert_eq!(role(&laptop, project, agent.member()), None);
}

/// Pairing the agent with `spaces` fails with `code`, and adds it to none
/// of the laptop's spaces.
fn refused(laptop: &Db, spaces: &[(SpaceId, Role)], code: ErrorCode, all: &[SpaceId]) {
    let (agent, invitation) = agent();
    let error = now(laptop.account().pair_agent(&invitation, spaces)).unwrap_err();
    assert_eq!(error.code(), code, "{error}");
    for space in all {
        assert_eq!(role(laptop, *space, agent.member()), None, "nothing added");
    }
}

#[test]
fn a_space_not_held_the_account_space_or_a_space_named_twice_is_invalid_before_any_add() {
    let (laptop, project, notes) = laptop();
    let all = [project, notes];
    let unknown = SpaceId(ncdb_core::ids::SpaceId([0x5a; 16]));
    let account = SpaceId(crate::account::space(&lock(&laptop.inner)).expect("an account space"));
    for spaces in [
        vec![(project, Role::Writer), (unknown, Role::Writer)],
        vec![(project, Role::Writer), (account, Role::Writer)],
        vec![
            (project, Role::Writer),
            (notes, Role::Reader),
            (project, Role::Reader),
        ],
    ] {
        refused(&laptop, &spaces, ErrorCode::InvalidValue, &all);
    }
}

#[test]
fn a_device_invitation_paired_as_an_agent_is_invalid() {
    let (laptop, project, _) = laptop();
    let phone = open(OpenOptions::new(LOCK).in_memory().pairing());
    let invitation = now(phone.invitation());
    let error = now(laptop
        .account()
        .pair_agent(&invitation, &[(project, Role::Writer)]))
    .unwrap_err();
    assert_eq!(error.code(), ErrorCode::InvalidValue);
    assert_eq!(role(&laptop, project, phone.member()), None);
}

#[test]
fn a_retry_counts_a_space_with_the_chosen_role_as_done_and_refuses_another_role() {
    let (laptop, project, notes) = laptop();
    let (agent, invitation) = agent();
    now(laptop
        .account()
        .pair_agent(&invitation, &[(project, Role::Writer)]))
    .unwrap();
    // The answer was lost: pairing again adds only the missing space.
    let spaces = [(project, Role::Writer), (notes, Role::Reader)];
    let again = now(laptop.account().pair_agent(&invitation, &spaces)).unwrap();
    let added: Vec<_> = again.added.iter().map(|(space, _)| *space).collect();
    assert_eq!(added, [notes]);
    // Another role for a space it is a member of refuses, before any add.
    let other = now(laptop.spaces().create()).unwrap().id();
    let error = now(laptop.account().pair_agent(
        &invitation,
        &[(other, Role::Writer), (project, Role::Admin)],
    ))
    .unwrap_err();
    assert_eq!(error.code(), ErrorCode::AlreadyMember);
    assert_eq!(role(&laptop, other, agent.member()), None);
    assert_eq!(role(&laptop, project, agent.member()), Some(Role::Writer));
}
