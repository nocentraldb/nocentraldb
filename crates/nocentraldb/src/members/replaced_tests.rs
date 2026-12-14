//! `members.add` refuses an invitation whose certificate a newer account
//! key statement replaced, wherever this database holds that statement
//! (RFC 0010, "Losing a device"; NOC-977): in the target space, in any
//! other space it holds, or for its own account. The refusal is
//! `InvalidCertificate` with the text `certificateUnderReplacedKey`.

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so these tests run on both targets (NOC-175).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ed25519_dalek::SigningKey;
use ncdb_core::keys::RecoveryKey;
use ncdb_core::membership::{AccountKeyStatement, Certificate, MemberKind};

use super::tests::{copy, now, of_account, space};
use super::{AddMember, Invitation, Role};
use crate::db::Db;
use crate::error::ErrorCode;
use crate::space::Space;

/// The recovery code of the other person's account.
const CODE: u8 = 0x52;

fn statement(account: &SigningKey, number: u64) -> AccountKeyStatement {
    let recovery = RecoveryKey::from_code(&[CODE; 16]);
    AccountKeyStatement::sign(&recovery, account.verifying_key().to_bytes(), number)
}

/// The invitation of a fresh database `who` of the other person's
/// account, certified by `account` under statement `number`.
fn invitation(who: u8, account: &SigningKey, number: u64) -> Invitation {
    let db = of_account(who, account);
    let mut invitation = now(db.invitation());
    invitation.form = crate::members::invitation::Form::Certified(
        Certificate::sign(account, invitation.key.id(), MemberKind::Device)
            .with_statement(statement(account, number)),
    );
    invitation
}

fn add(space: &Space, invitation: &Invitation) -> Result<super::Notice, crate::Error> {
    let options = AddMember {
        role: Role::Writer,
        fingerprint: Some(invitation.fingerprint()),
    };
    now(space.members().add(invitation, options))
}

/// An admin with two spaces. Into the project, the admin adds a device of
/// the other person's account, certified under statement 1; that device
/// then carries `carried`, when given, of the same recovery key into the
/// project, and the admin pulls it. The admin's second space holds no
/// statement of that account. The admin and the second space.
fn admin_with(carried: Option<AccountKeyStatement>) -> (Db, Space) {
    let old = SigningKey::from_bytes(&[9; 32]);
    let admin = of_account(1, &SigningKey::from_bytes(&[7; 32]));
    let project = space(&admin);
    let device = of_account(2, &old);
    let mut joining = now(device.invitation());
    joining.form = crate::members::invitation::Form::Certified(
        Certificate::sign(&old, joining.key.id(), MemberKind::Device)
            .with_statement(statement(&old, 1)),
    );
    add(&project, &joining).unwrap();
    if let Some(carried) = carried {
        copy(&admin, &device, &project);
        assert_eq!(now(device.carry_statement(&carried)).unwrap().len(), 1);
        copy(&device, &admin, &project);
    }
    let other = space(&admin);
    (admin, other)
}

#[test]
fn a_certificate_replaced_by_a_statement_held_only_in_another_space_is_refused() {
    let newer = statement(&SigningKey::from_bytes(&[10; 32]), 2);
    let (_admin, other) = admin_with(Some(newer));

    // A database that still holds the old key offers a member certified
    // by it, for the space that holds no statement of the account.
    let stale = invitation(3, &SigningKey::from_bytes(&[9; 32]), 1);
    let refused = add(&other, &stale).unwrap_err();

    assert_eq!(refused.code(), ErrorCode::InvalidCertificate);
    assert_eq!(
        refused.to_string(),
        crate::texts::error::CERTIFICATE_UNDER_REPLACED_KEY
    );
}

#[test]
fn a_certificate_under_the_newest_statement_held_in_another_space_is_added() {
    let newer = SigningKey::from_bytes(&[10; 32]);
    let (_admin, other) = admin_with(Some(statement(&newer, 2)));

    let current = invitation(3, &newer, 2);

    add(&other, &current).unwrap();
}

/// The invitation of a fresh database `who` of the other person's
/// account, certified by `account` without a statement.
fn bare(who: u8, account: &SigningKey) -> Invitation {
    let db = of_account(who, account);
    let mut invitation = now(db.invitation());
    invitation.form = crate::members::invitation::Form::Certified(Certificate::sign(
        account,
        invitation.key.id(),
        MemberKind::Device,
    ));
    invitation
}

#[test]
fn a_certificate_without_a_statement_under_a_key_a_held_statement_replaced_is_refused() {
    let newer = statement(&SigningKey::from_bytes(&[10; 32]), 2);
    let (_admin, other) = admin_with(Some(newer));

    // The admin holds statement 1 for the old key and statement 2 for the
    // newer one, both in the project; the invitation carries neither.
    let stale = bare(3, &SigningKey::from_bytes(&[9; 32]));
    let refused = add(&other, &stale).unwrap_err();

    assert_eq!(refused.code(), ErrorCode::InvalidCertificate);
    assert_eq!(
        refused.to_string(),
        crate::texts::error::CERTIFICATE_UNDER_REPLACED_KEY
    );
}

#[test]
fn a_certificate_without_a_statement_under_the_newest_held_key_is_added() {
    let newer = SigningKey::from_bytes(&[10; 32]);
    let (_admin, other) = admin_with(Some(statement(&newer, 2)));

    add(&other, &bare(3, &newer)).unwrap();
}

#[test]
fn a_certificate_without_a_statement_under_a_key_no_newer_statement_replaced_is_added() {
    let old = SigningKey::from_bytes(&[9; 32]);
    // The admin holds statement 1 for the old key, and nothing newer.
    let (_admin, other) = admin_with(None);

    add(&other, &bare(3, &old)).unwrap();
}

#[test]
fn a_higher_statement_of_another_recovery_key_replaces_no_key() {
    let old = SigningKey::from_bytes(&[9; 32]);
    let (_admin, other) = admin_with(None);

    // A device of a third account, whose recovery key is another, joins
    // the second space under that account's statement 2.
    let third = SigningKey::from_bytes(&[11; 32]);
    let recovery = RecoveryKey::from_code(&[0x53; 16]);
    let higher = AccountKeyStatement::sign(&recovery, third.verifying_key().to_bytes(), 2);
    let device = of_account(4, &third);
    let mut joining = now(device.invitation());
    joining.form = crate::members::invitation::Form::Certified(
        Certificate::sign(&third, joining.key.id(), MemberKind::Device).with_statement(higher),
    );
    add(&other, &joining).unwrap();

    // The other person's old key stays current, with or without a
    // statement in the certificate.
    add(&other, &bare(3, &old)).unwrap();
    add(&other, &invitation(5, &old, 1)).unwrap();
}
