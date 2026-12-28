//! The bridge's account calls (NOC-316; RFC 0009, "Accounts and devices";
//! the shapes the owner decided on NOC-321, Carsten, 2026-11-15), as the
//! module docs of [`super`] list them. The recovery code's words cross the
//! bridge only in `account.recoveryCode`'s answer; no error text carries
//! them.

use std::str::FromStr;

use ncdb_core::cbor::Value;

use super::members::{member_id, notice_of, role_of};
use super::{Failed, entries, get, invalid, text};
use crate::account::AccountSpaceList;
use crate::db::Db;
use crate::id::SpaceId;
use crate::members::{Invitation, Notice, Role};
use crate::pairing::{PairKind, PairingAnswer};

/// `account.recoveryCode` `{}`: `{"words": [text; 12], "challenge": [n,
/// n]}` while the person has not confirmed they stored the code, else
/// `null`. `challenge` holds the two positions, counted from 1 and in
/// order, whose words the person types back (NOC-502).
pub(super) async fn recovery_code(db: &Db) -> Result<Value, Failed> {
    Ok(match db.account().recovery_code().await? {
        Some(code) => entries([
            (
                "words",
                Value::Array(
                    code.words()
                        .iter()
                        .map(|word| Value::Text((*word).into()))
                        .collect(),
                ),
            ),
            (
                "challenge",
                Value::Array(
                    code.challenge()
                        .iter()
                        .map(|position| Value::Unsigned(*position as u64))
                        .collect(),
                ),
            ),
        ]),
        None => Value::Null,
    })
}

/// `account.confirmRecoveryCode` `{"answers": [{"position": n, "word":
/// text}; 2]}`: when both words match the code at their positions, the
/// database forgets the code (NOC-502). Answers `null`, also when there is
/// none left to confirm. Answers that are not two words at two different
/// positions from 1 to 12 are `invalidValue`, and so is a word that does not
/// match, which names its position, never a word.
pub(super) async fn confirm_recovery_code(db: &Db, args: &Value) -> Result<Value, Failed> {
    let given = match get(args, "answers") {
        Some(Value::Array(given)) if given.len() == 2 => given,
        _ => return Err(invalid(crate::texts::bridge::RECOVERY_ANSWERS)),
    };
    let mut answers = [(0usize, ""); 2];
    for (slot, answer) in answers.iter_mut().zip(given) {
        let position = match get(answer, "position") {
            Some(Value::Unsigned(n)) if (1..=12).contains(n) => *n as usize,
            _ => return Err(invalid(crate::texts::bridge::RECOVERY_ANSWERS)),
        };
        let word = match get(answer, "word") {
            Some(Value::Text(word)) => word.as_str(),
            _ => return Err(invalid(crate::texts::bridge::RECOVERY_ANSWERS)),
        };
        *slot = (position, word);
    }
    if answers[0].0 == answers[1].0 {
        return Err(invalid(crate::texts::bridge::RECOVERY_ANSWERS));
    }
    if let Some(code) = db.account().recovery_code().await? {
        code.confirm_at(answers).await?;
    }
    Ok(Value::Null)
}

/// `account.recovered` `{}`: the notice `accountRecovered` on the open
/// that recovered the account, else `null`.
pub(super) async fn recovered(db: &Db) -> Result<Value, Failed> {
    Ok(db
        .account()
        .recovered()
        .await?
        .map_or(Value::Null, notice_of))
}

/// The kind `{"kind": "device" | "agent"}` of `account.pair` and
/// `account.pairThroughRelay`.
pub(super) fn kind(args: &Value) -> Result<PairKind, Failed> {
    match text(args, "kind")? {
        "device" => Ok(PairKind::Device),
        "agent" => Ok(PairKind::Agent),
        _ => Err(invalid(crate::texts::bridge::KIND_IS_DEVICE_OR_AGENT)),
    }
}

/// The `spaces` of a pairing, `[{"space": id, "role"?: "reader" |
/// "writer" | "admin"}]`, each a space chosen for an agent with its role, a
/// role left out making the agent a writer (RFC 0009, "Accounts and
/// devices"; Carsten, 2026-12-13, NOC-929); none when left out.
pub(super) fn spaces(args: &Value) -> Result<Vec<(SpaceId, Role)>, Failed> {
    let not_a_list = || invalid(crate::texts::bridge::SPACES_IS_ALIST);
    let chosen = match get(args, "spaces") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(chosen)) => chosen,
        Some(_) => return Err(not_a_list()),
    };
    chosen
        .iter()
        .map(|entry| {
            if !matches!(entry, Value::Map(_)) {
                return Err(not_a_list());
            }
            let role = match get(entry, "role") {
                None | Some(Value::Null) => Role::Writer,
                Some(Value::Text(name)) => role_of(name)?,
                Some(_) => return Err(not_a_list()),
            };
            Ok((super::space_id(entry)?, role))
        })
        .collect()
}

/// `account.pair` `{"kind": "device" | "agent", "invitation": text,
/// "spaces"?: spaces}`, on a device of the account: `{"answer": text,
/// "added": [{"space": id, "notice": notice}], "askAdmins": [id]}` (NOC-321
/// points 3 and 4). An agent joins the `spaces` given, as [`spaces`] reads
/// them, each with an `agentAdded` notice; a device given spaces is
/// `invalidValue` (NOC-929).
pub(super) async fn pair(db: &Db, args: &Value) -> Result<Value, Failed> {
    let kind = kind(args)?;
    let invitation = Invitation::from_str(text(args, "invitation")?)?;
    let spaces = spaces(args)?;
    let paired = db.account().pair_with(kind, &invitation, &spaces).await?;
    Ok(entries([
        ("answer", Value::Text(paired.answer.to_string())),
        ("added", spaces_with_notices(paired.added)),
        ("askAdmins", space_ids(&paired.ask_admins)),
    ]))
}

/// `account.pairingFingerprint` `{"invitation": text}`, on the device that
/// pairs: the invitation's fingerprint as twelve blocks of five digits, for a
/// person to compare with the one the new device shows (RFC 0010, "Adding a
/// device or an agent to an account", step 2; Carsten, 2026-11-27, NOC-583).
/// It is [`Invitation::fingerprint`]: the member's own for a member waiting
/// to be paired, the account's for a certified one. A text that is no
/// invitation is `invalidValue`.
pub(super) fn pairing_fingerprint(args: &Value) -> Result<Value, Failed> {
    let invitation = Invitation::from_str(text(args, "invitation")?)?;
    Ok(Value::Text(invitation.fingerprint().to_string()))
}

/// `account.pairingFingerprintWords` `{"invitation": text}`, on the device
/// that pairs: the same fingerprint as `account.pairingFingerprint`, as its
/// 32 words, an array of texts (RFC 0019, "Where it shows"; NOC-729). A
/// text that is no invitation is `invalidValue`.
pub(super) fn pairing_fingerprint_words(args: &Value) -> Result<Value, Failed> {
    let invitation = Invitation::from_str(text(args, "invitation")?)?;
    Ok(super::words(&invitation.fingerprint()))
}

/// `account.completePairing` `{"answer": text}`, on the new database:
/// `{"notices": [notice], "identity": text, "origin": "paired"}` (NOC-321
/// point 5; NOC-586). A text that is no answer is `invalidValue`, naming
/// what is wrong, never a byte.
pub(super) async fn complete_pairing(db: &Db, args: &Value) -> Result<Value, Failed> {
    let answer = PairingAnswer::from_str(text(args, "answer")?)?;
    let notices = db.account().complete_pairing(&answer).await?;
    Ok(entries([
        (
            "notices",
            Value::Array(notices.into_iter().map(notice_of).collect()),
        ),
        ("identity", identity(db)),
        ("origin", origin(db)),
    ]))
}

/// The account's identity, as `open` and `account.completePairing` answer
/// it: its recovery key in hex, or `null` while the database waits to be
/// paired (RFC 0015, "In the SDK").
pub(super) fn identity(db: &Db) -> Value {
    db.account().identity().map_or(Value::Null, Value::Text)
}

/// How the database came to its account, as `open` and
/// `account.completePairing` answer it: `"created"`, `"paired"` or
/// `"recovered"`, or `null` while it waits to be paired (NOC-586).
pub(super) fn origin(db: &Db) -> Value {
    db.account()
        .origin()
        .map_or(Value::Null, |origin| Value::Text(origin.as_str().into()))
}

/// `account.removeMember` `{"member": id, "recover": words}`, on a device
/// of the account: `{"removed": [{"space": id, "notice": notice}],
/// "askAdmins": [id], "notice": notice}` (NOC-321 point 6). Words that are
/// no recovery code are `invalidValue`, and no error names them.
pub(super) async fn remove_member(db: &Db, args: &Value) -> Result<Value, Failed> {
    let member = member_id(args)?;
    let removed = db
        .account()
        .remove_member(member, text(args, "recover")?)
        .await?;
    Ok(entries([
        ("removed", spaces_with_notices(removed.removed)),
        ("askAdmins", space_ids(&removed.ask_admins)),
        ("notice", notice_of(removed.notice)),
    ]))
}

/// `[{"space": id, "notice": notice}]`, objects as the TypeScript SDK
/// returns them (NOC-321 point 4).
pub(super) fn spaces_with_notices(spaces: Vec<(SpaceId, Notice)>) -> Value {
    Value::Array(
        spaces
            .into_iter()
            .map(|(space, notice)| {
                entries([
                    ("space", Value::Text(space.to_string())),
                    ("notice", notice_of(notice)),
                ])
            })
            .collect(),
    )
}

/// `[id]`.
pub(super) fn space_ids(spaces: &[SpaceId]) -> Value {
    Value::Array(
        spaces
            .iter()
            .map(|space| Value::Text(space.to_string()))
            .collect(),
    )
}

/// `account.sign` `{"context": text, "bytes": bytes}`: the account
/// signature's bytes (RFC 0009, "Accounts and devices"; NOC-862). The
/// bytes cross the bridge only in the request; no error text carries them.
pub(super) fn sign(db: &Db, args: &Value) -> Result<Value, Failed> {
    let context = text(args, "context")?;
    let bytes = match get(args, "bytes") {
        Some(Value::Bytes(bytes)) => bytes,
        _ => return Err(invalid(crate::texts::bridge::argument_is_bytes("bytes"))),
    };
    Ok(Value::Bytes(db.account().sign(context, bytes)?))
}

/// `account.spaces` `{}`: the account's spaces (NOC-1048), as
/// [`account_spaces`] writes them.
pub(super) fn account_spaces_now(db: &Db) -> Result<Value, Failed> {
    Ok(account_spaces(&db.account().spaces().current()?))
}

/// `{"spaces": [{"id": id, "held": bool}], "caughtUp": bool}`.
pub(super) fn account_spaces(list: &AccountSpaceList) -> Value {
    entries([
        (
            "spaces",
            Value::Array(
                list.spaces
                    .iter()
                    .map(|space| {
                        entries([
                            ("id", Value::Text(space.id.to_string())),
                            ("held", Value::Bool(space.held)),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("caughtUp", Value::Bool(list.caught_up)),
    ])
}
