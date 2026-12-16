//! Accounts in the Rust SDK (RFC 0010, "Adding a device or an agent to an
//! account" and "The recovery code"; RFC 0009, "Accounts and devices"; the
//! owner's NOC-273 A, Carsten, 2026-11-12): the recovery code the app shows
//! until the person stored it, and the pairing answer a device of the
//! account hands a new device or an agent.
//!
//! The database keeps its account state and the code in its key record
//! (`crate::keys`), and keeps it again when the person confirms the code
//! and when a pairing completes.
//!
//! `pair` for a device adds it to every space where this device is an
//! admin, the account space too, and lists the account's other spaces for
//! the app to ask their admins. From then on, the reconcile of each device
//! of the account adds it to the spaces that device administers
//! (`crate::account`, NOC-979).
//!
//! **What this does not do yet.** Pairing a database that has an account
//! of its own, which links its account, and recovery.

use std::fmt;
use std::str::FromStr;

use ncdb_core::membership::{Certificate, MemberKind, Role as CoreRole};
use ncdb_core::pairing::{self as core, CheckError, LinkStatement};
use ncdb_core::recovery::{RecoveryCode as CoreCode, WORD_LIST};
use ncdb_core::view::Origin;
use zeroize::Zeroizing;

use crate::db::{Db, Inner, lock};
use crate::error::{Error, ErrorCode, storage};
use crate::handle::Shared;
use crate::id::SpaceId;
use crate::keys::{self, Keys};
use crate::members::invitation::Form;
use crate::members::{AddMember, Invitation, Notice, Role};
use crate::space::Space;

/// The account of a database, from [`Db::account`]: a handle, as
/// [`Db::spaces`] is.
pub struct Account<'a> {
    pub(crate) db: &'a Db,
}

impl Account<'_> {
    /// The account's identity, its recovery key in lowercase hexadecimal:
    /// public, the same on every device and agent of the account, and kept
    /// by a recovery and by removing a lost device (RFC 0015, "In the SDK";
    /// RFC 0010, "The account's identity"). The app's backend signs its
    /// admission for it. `None` while the database waits to be paired.
    pub fn identity(&self) -> Option<String> {
        crate::admission::identity(&self.db.lock())
    }

    /// The account's recovery code while the person has not confirmed they
    /// stored it, and `None` after (RFC 0009, "Accounts and devices"). The
    /// first open that creates an account creates its code, as does the
    /// next open of a database from before accounts; a database opened for
    /// pairing has none.
    pub async fn recovery_code(&self) -> Result<Option<RecoveryCode>, Error> {
        let inner = self.db.lock();
        Ok(inner
            .code
            .clone()
            .map(|code| RecoveryCode::new(code, Some(self.db.inner.clone()))))
    }

    /// `AccountRecovered` when this open recovered the account from its
    /// recovery code ([`OpenOptions::recover`](crate::OpenOptions::recover)),
    /// and `None` on every other open (Carsten, 2026-11-13, NOC-289).
    pub async fn recovered(&self) -> Result<Option<Notice>, Error> {
        Ok(self.db.lock().recovered)
    }

    /// Answers the invitation of a database waiting to be paired, as a
    /// device or an agent of this account, on a device that holds the
    /// account key (RFC 0010, "Adding a device or an agent to an
    /// account"). Pair a device only after a person scanned its code or
    /// compared its fingerprint on both screens: the answer carries the
    /// account key. A database that holds no account key, an agent or one
    /// waiting to be paired itself, is refused with `NotAllowed`, as is an
    /// invitation whose member already has an account; an invitation that
    /// asks to be paired as the other kind is `InvalidValue`.
    ///
    /// Pairing the same member again, when its answer was lost or a space
    /// failed, counts each space where the member already is a member
    /// under a certificate of this account's key as done, adds it to the
    /// spaces it is still missing from and returns a fresh answer; `added`
    /// lists only the spaces this call added. A member of one of the
    /// spaces under another account's certificate is refused with
    /// `AlreadyMember` before anything is added (RFC 0010, "Adding a device
    /// or an agent to an account"; NOC-907).
    pub async fn pair(&self, kind: PairKind, invitation: &Invitation) -> Result<Paired, Error> {
        let Prepared {
            answer,
            certified,
            plan,
            followed,
        } = self.prepare(kind, invitation)?;
        let (added, ask_admins) = self.add(&certified, plan, followed).await?;
        Ok(Paired {
            answer,
            added,
            ask_admins,
        })
    }

    /// Everything [`Account::pair`] checks and builds before it adds the
    /// member anywhere: the answer and the spaces to add it to. Every
    /// refusal of `pair` comes from here, so a caller that sends the answer
    /// first, as [`Account::pair_through_relay`] does, sends none that
    /// would be refused (NOC-927).
    pub(crate) fn prepare(
        &self,
        kind: PairKind,
        invitation: &Invitation,
    ) -> Result<Prepared, Error> {
        let (answer, certified, plan, followed) = {
            let mut inner = self.db.lock();
            let keys::Account::Holds { key, statement } = &inner.account else {
                return Err(Error::new(
                    ErrorCode::NotAllowed,
                    crate::texts::error::PAIR_NEEDS_ACCOUNT_KEY,
                ));
            };
            let kind = kind.member_kind();
            // A database with an account of its own is linked into this
            // one: its device's answer carries the account key's half of
            // the link statement (RFC 0010, "Linking accounts drawn per
            // database"). An agent's is not built yet: it has no place to
            // keep the statement (pm, NOC-267).
            let (asked, old) = match &invitation.form {
                Form::Waiting(asked) => (*asked, None),
                // A sub-agent is not paired into an account: its parent
                // adds it to the spaces it works in (NOC-320 Q1).
                Form::SubAgent => {
                    return Err(Error::new(
                        ErrorCode::NotAllowed,
                        crate::texts::error::SUB_AGENT_NOT_PAIRED,
                    ));
                }
                Form::Certified(certificate) => {
                    if certificate.kind != MemberKind::Device || kind != MemberKind::Device {
                        return Err(Error::new(
                            ErrorCode::NotAllowed,
                            crate::texts::error::AGENT_HAS_ACCOUNT,
                        ));
                    }
                    if certificate.member != invitation.key.id()
                        || !certificate.verify(&certificate.account_key)
                    {
                        return Err(Error::new(
                            ErrorCode::InvalidCertificate,
                            crate::texts::error::CERTIFICATE_DOES_NOT_HOLD,
                        ));
                    }
                    if crate::members::Fingerprint::of(certificate)
                        == Invitation::of(&inner).fingerprint()
                    {
                        return Err(Error::new(
                            ErrorCode::NotAllowed,
                            crate::texts::error::ALREADY_ADEVICE,
                        ));
                    }
                    (certificate.kind, Some(certificate.account_key))
                }
            };
            if asked != kind {
                return Err(Error::new(
                    ErrorCode::InvalidValue,
                    crate::texts::error::PAIRED_AS_OTHER_KIND,
                ));
            }
            let account_key = key.verifying_key().to_bytes();
            let answer = core::PairingAnswer::build(key, statement, &invitation.key, kind, old)
                .map_err(|_| {
                    Error::new(
                        ErrorCode::InvalidValue,
                        crate::texts::error::ACCOUNT_KEY_NOT_SEALABLE,
                    )
                })?;
            // The new member's certificate, as its pairing answer carries
            // it, with which this device adds it to spaces.
            let certificate =
                Certificate::sign(key, invitation.key.id(), kind).with_statement(statement.clone());
            let certified = Invitation {
                key: invitation.key,
                form: Form::Certified(certificate),
            };
            let (plan, followed) = match kind {
                MemberKind::Device => {
                    // A device of an account that has no account space
                    // yet, as a guest that joined only others' spaces,
                    // creates it now: the new device joins it, and the
                    // relay admits it for an account that is a member of
                    // an admitted space (NOC-283).
                    crate::account::create(&mut inner)?;
                    // A member paired before is a device of the account
                    // space already, which the reconcile adds to the
                    // spaces it is missing from (NOC-979): this call added
                    // it there.
                    let followed: Vec<SpaceId> = crate::account::reconcile(&mut inner)?
                        .into_iter()
                        .filter(|(_, member)| *member == invitation.key.id())
                        .map(|(space, _)| space)
                        .collect();
                    let mut plan = spaces_to_join(&inner)?;
                    plan.add = missing(&inner, plan.add, &invitation.key, account_key, kind)?;
                    // The account space last: once the new device is a
                    // member there, every reconcile of this device adds it
                    // to the spaces it administers, which would refuse this
                    // call's own add of a later one with `AlreadyMember`.
                    plan.add.sort_by_key(|(_, app)| !app);
                    (plan, followed)
                }
                MemberKind::Agent | MemberKind::SubAgent => (Plan::default(), Vec::new()),
            };
            (PairingAnswer(answer), certified, plan, followed)
        };
        Ok(Prepared {
            answer,
            certified,
            plan,
            followed,
        })
    }

    /// Adds the member of a prepared pairing to its spaces: the spaces it
    /// added it to that the app sees, each with its notice, and those whose
    /// admins the app asks.
    pub(crate) async fn commit(&self, prepared: Prepared) -> Result<Added, Error> {
        self.add(&prepared.certified, prepared.plan, prepared.followed)
            .await
    }

    /// Adds the certified member to the spaces of `plan`; `followed` are the
    /// app spaces the reconcile of [`Account::prepare`] added it to already.
    async fn add(
        &self,
        certified: &Invitation,
        plan: Plan,
        followed: Vec<SpaceId>,
    ) -> Result<Added, Error> {
        let options = || AddMember {
            role: Role::Admin,
            fingerprint: None,
        };
        let mut added: Vec<_> = followed
            .into_iter()
            .map(|space| (space, Notice::DEVICE_ADDED))
            .collect();
        for (space, app) in plan.add {
            let handle = Space::handle(self.db.inner.clone(), space);
            if let Err(error) = handle.members().add(certified, options()).await {
                // A reconcile of this device may have added the member
                // since the plan was made (NOC-979): under this account's
                // certificate, the space is done, as `missing` counts it.
                if error.code() != ErrorCode::AlreadyMember || !done(self.db, space, certified)? {
                    return Err(error);
                }
            }
            if app {
                added.push((space, Notice::DEVICE_ADDED));
            }
        }
        Ok((added, plan.ask_admins))
    }

    /// Completes the pairing of this database with the answer a device of
    /// the account gave: it checks that the answer is this member's and
    /// that the account's statement and certificate hold, keeps the
    /// certificate and, for a device, the account key, and returns
    /// `DevicePaired` or `AgentPaired`. An answer that does not hold is
    /// `InvalidCertificate` and changes nothing; a database that is not
    /// waiting to be paired is `NotAllowed`.
    pub async fn complete_pairing(&self, answer: &PairingAnswer) -> Result<Vec<Notice>, Error> {
        let (keys, home, notices, link, joined) = {
            let mut inner = self.db.lock();
            // A database with an account of its own is linked: its old key
            // signs its half of the link statement, then is deleted.
            let old = match &inner.account {
                keys::Account::None => None,
                keys::Account::Holds { key, .. } if inner.kind == MemberKind::Device => {
                    Some(key.clone())
                }
                _ => {
                    return Err(Error::new(
                        ErrorCode::NotAllowed,
                        crate::texts::error::NOT_WAITING_TO_BE_PAIRED,
                    ));
                }
            };
            if answer.0.kind() != inner.kind {
                return Err(check_error(CheckError::Certificate));
            }
            let old_key = old.as_ref().map(|old| old.verifying_key().to_bytes());
            let paired = answer
                .0
                .complete(&inner.member.key(), old_key.as_ref())
                .map_err(check_error)?;
            let statement = *paired
                .certificate
                .statement
                .clone()
                .expect("a completed answer carries the statement");
            let (account, notice) = match paired.account {
                Some(key) => (
                    keys::Account::Holds { key, statement },
                    Notice::DEVICE_PAIRED,
                ),
                None => (
                    keys::Account::Agent {
                        certificate_signature: paired.certificate.signature,
                        statement,
                    },
                    Notice::AGENT_PAIRED,
                ),
            };
            // The whole link statement is kept beside the log before the
            // old key is deleted, so that it reaches the account space.
            let link = match (&old, paired.link) {
                (Some(old), Some(half)) => {
                    let statement = paired
                        .certificate
                        .statement
                        .as_deref()
                        .expect("a statement");
                    let bytes = LinkStatement::sign(old, statement, half).encode();
                    inner.view.put_pending_link(&bytes).map_err(storage)?;
                    Some(bytes)
                }
                _ => None,
            };
            // A device keeps beside its log that it joined an account
            // another device created, before its key record says so, so
            // that once it is opened again it still creates no account
            // space of its own before the account's reaches it (the
            // owner's NOC-312 C3). An agent keeps no account space.
            let joined = inner.kind == MemberKind::Device;
            if joined {
                inner.view.set_joined().map_err(storage)?;
            }
            // The database keeps that it paired into the account, before
            // its key record says so (NOC-586).
            if let Err(error) = inner.view.set_origin(Origin::Paired) {
                if joined {
                    let _ = inner.view.clear_joined();
                }
                return Err(storage(error));
            }
            let keys = Keys {
                member: inner.member.clone(),
                account,
                code: None,
                upgraded: false,
            };
            let mut notices = vec![notice];
            if link.is_some() {
                notices.push(Notice::ACCOUNT_LINKED);
            }
            (keys, inner.home.clone(), notices, link, joined)
        };
        if let Err(error) = home.save(&keys).await {
            let mut inner = lock(&self.db.inner);
            if let Some(bytes) = link {
                let _ = inner.view.delete_pending_link(&bytes);
            }
            if joined {
                let _ = inner.view.clear_joined();
            }
            let _ = match inner.origin {
                Some(origin) => inner.view.set_origin(origin),
                None => inner.view.clear_origin(),
            };
            return Err(error);
        }
        let mut inner = lock(&self.db.inner);
        inner.account = keys.account;
        inner.code = None;
        inner.origin = Some(Origin::Paired);
        if link.is_some() {
            // It joined the account: a device of it added it to the account
            // space, so it creates none of its own.
            inner.joins_account = true;
        }
        // A database that synced while it waited may already hold the
        // account space and the spaces the pairing added it to; no fold
        // follows to write its records there, so they are written now, and
        // the write wakes the sync, which pushes them (NOC-337). A failed
        // write is made again by the next fold or open.
        let _ = crate::account::reconcile(&mut inner);
        Ok(notices)
    }
}

/// The spaces a new device of the account joins when this device pairs
/// it, and those whose admins the app asks (RFC 0010, "Which spaces a new
/// device joins").
/// A pairing [`Account::prepare`] checked and built, which
/// [`Account::commit`] adds to the spaces.
pub(crate) struct Prepared {
    /// The answer for the new member.
    pub(crate) answer: PairingAnswer,
    /// The new member's invitation, with the certificate the answer carries.
    certified: Invitation,
    /// The spaces to add it to and those whose admins the app asks.
    plan: Plan,
    /// The app spaces the reconcile added a member paired before to
    /// (NOC-979).
    followed: Vec<SpaceId>,
}

/// The spaces a pairing added the member to, each with its notice, and
/// those whose admins the app asks.
pub(crate) type Added = (Vec<(SpaceId, Notice)>, Vec<SpaceId>);

#[derive(Default)]
struct Plan {
    /// Each space where this device is an admin, and whether it is an app
    /// space: the account space joins too, without a notice.
    add: Vec<(SpaceId, bool)>,
    /// The app spaces of the account where this device is no admin: the
    /// ones it holds, and those the account space records for the
    /// account's other devices that it does not hold.
    ask_admins: Vec<SpaceId>,
}

fn spaces_to_join(inner: &Inner) -> Result<Plan, Error> {
    let me = inner.member.key().id();
    let account_space = crate::account::space(inner);
    // The spaces where a device of the account other than this one is an
    // admin, by the account space's `memberships` records (RFC 0010, "The
    // account space"): that device adds the new one, so the app asks no
    // one. A space with no record of an admin falls back to being listed.
    let records = match account_space {
        Some(_) => crate::account::memberships(inner)?,
        None => Vec::new(),
    };
    let administered = |space: &ncdb_core::ids::SpaceId| {
        records.iter().any(|record| {
            record.space == space.0 && record.member != me.0 && record.role == Role::Admin
        })
    };
    let mut plan = Plan::default();
    for (space, state) in &inner.spaces {
        let account = Some(*space) == account_space;
        if !account && state.checks.model_id() != Some(inner.model_id) {
            continue;
        }
        let role = state.checks.resolved().role(me);
        if role == Some(CoreRole::Admin) {
            plan.add.push((SpaceId(*space), !account));
        } else if role.is_some() && !account && !administered(space) {
            plan.ask_admins.push(SpaceId(*space));
        }
    }
    for record in &records {
        let space = ncdb_core::ids::SpaceId(record.space);
        if record.member != me.0 && !inner.spaces.contains_key(&space) && !administered(&space) {
            plan.ask_admins.push(SpaceId(space));
        }
    }
    plan.ask_admins.sort();
    plan.ask_admins.dedup();
    Ok(plan)
}

/// Whether the member of `certified` is now a member of `space` under a
/// certificate of the account that signed `certified`, of its kind, as
/// [`missing`] counts a space as done; `AlreadyMember` when it is a
/// member under another certificate.
fn done(db: &Db, space: SpaceId, certified: &Invitation) -> Result<bool, Error> {
    let certificate = certified
        .certificate()
        .expect("pairing certifies the member");
    let inner = db.lock();
    let left = missing(
        &inner,
        vec![(space, true)],
        &certified.key,
        certificate.account_key,
        certificate.kind,
    )?;
    Ok(left.is_empty())
}

/// The spaces of `add` the member of `key` is still missing from. A
/// space where it is a member under a certificate of this account's key
/// `account_key`, of the kind it is paired as, is done; one where it is a
/// member under any other certificate refuses the whole pairing with
/// `AlreadyMember`, before any space is added (RFC 0010, "Adding a device
/// or an agent to an account"; NOC-907).
fn missing(
    inner: &Inner,
    add: Vec<(SpaceId, bool)>,
    key: &ncdb_core::keys::MemberPublicKey,
    account_key: [u8; 32],
    kind: MemberKind,
) -> Result<Vec<(SpaceId, bool)>, Error> {
    let mut missing = Vec::with_capacity(add.len());
    for (space, app) in add {
        let resolved = inner.spaces[&space.0].checks.resolved();
        match resolved.member(key.id()) {
            Some(state) if state.role.is_some() => {
                let ours = state.certificate.account_key == account_key
                    && state.certificate.kind == kind
                    && state.key == *key;
                if !ours {
                    return Err(Error::new(
                        ErrorCode::AlreadyMember,
                        crate::texts::error::ALREADY_MEMBER,
                    ));
                }
            }
            _ => missing.push((space, app)),
        }
    }
    Ok(missing)
}

impl PairKind {
    fn member_kind(self) -> MemberKind {
        match self {
            PairKind::Device => MemberKind::Device,
            PairKind::Agent => MemberKind::Agent,
        }
    }
}

/// What a device of the account pairs: a person's device, which receives
/// the account key, or an agent, which receives a certificate only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PairKind {
    /// A person's device.
    Device,
    /// An agent.
    Agent,
}

/// What pairing returns on the device of the account: the answer to show
/// the new device, one notice per space the SDK added the new device to,
/// and the spaces where no device of the account is an admin, whose admins
/// the app asks. For an agent, `added` and `ask_admins` are empty.
#[derive(Clone, Debug)]
pub struct Paired {
    /// The answer, to show as a QR code or text.
    pub answer: PairingAnswer,
    /// The spaces the new device was added to, each with its notice.
    pub added: Vec<(SpaceId, Notice)>,
    /// The spaces whose admins the app asks to add the new device.
    pub ask_admins: Vec<SpaceId>,
}

/// A pairing answer (RFC 0010, "The pairing answer"): public data with a
/// text form, as an invitation is. `Display` writes `ncdb-pair-1:` and
/// unpadded base64url of its layout, and `FromStr` reads it, failing with
/// `InvalidValue`. It carries the account key sealed to one device, which
/// only that device opens, so it is not redacted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairingAnswer(pub(crate) core::PairingAnswer);

impl fmt::Display for PairingAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Reads an answer's text. A text off the layout is refused with
/// `InvalidValue`, and nothing is read from it; the message names what is
/// wrong, never a byte.
impl FromStr for PairingAnswer {
    type Err = Error;

    fn from_str(text: &str) -> Result<PairingAnswer, Error> {
        text.parse()
            .map(PairingAnswer)
            .map_err(|why: core::ReadError| {
                Error::new(
                    ErrorCode::InvalidValue,
                    crate::texts::error::not_apairing_answer(why),
                )
            })
    }
}

/// The error of an answer that does not hold for this member:
/// `InvalidCertificate`, which may mean a forged or swapped answer.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn check_error(why: CheckError) -> Error {
    Error::new(
        ErrorCode::InvalidCertificate,
        crate::texts::error::pairing_answer_does_not_hold(why),
    )
}

/// The account's recovery code, held until the person stored it (RFC
/// 0010, "The recovery code"). `Display` and `Debug` print
/// `RecoveryCode(redacted)`, and it implements no serde trait, so no
/// serializer can put it into a log. [`RecoveryCode::words`] is the one way
/// to read it. Before the database forgets it, the person types two of its
/// words back, at the positions of [`RecoveryCode::challenge`] (NOC-502).
pub struct RecoveryCode {
    code: CoreCode,
    /// The two positions, counted from 1, whose words `confirm` asks for.
    challenge: [usize; 2],
    /// The database that keeps the code, which `confirm` tells to forget
    /// it.
    db: Option<Shared>,
}

/// Two different positions from 1 to 12, in order, picked uniformly from
/// the platform's secure random generator.
///
/// # Panics
///
/// When the platform has no secure generator, as making the code does.
fn pick_challenge() -> [usize; 2] {
    let mut picked = Vec::with_capacity(2);
    while picked.len() < 2 {
        let mut byte = [0u8; 1];
        getrandom::fill(&mut byte).expect("the platform's secure random generator failed");
        // The low four bits, kept only below 12, so that every position is
        // as likely.
        let position = usize::from(byte[0] & 0x0f) + 1;
        if position <= 12 && !picked.contains(&position) {
            picked.push(position);
        }
    }
    picked.sort_unstable();
    [picked[0], picked[1]]
}

impl RecoveryCode {
    pub(crate) fn new(code: CoreCode, db: Option<Shared>) -> RecoveryCode {
        RecoveryCode {
            code,
            challenge: pick_challenge(),
            db,
        }
    }

    /// The twelve words, from the BIP-39 English list, for the person to
    /// write down or store in a password manager.
    pub fn words(&self) -> [&'static str; 12] {
        let words = self.code.words();
        let mut out = [""; 12];
        for (slot, word) in out.iter_mut().zip(words.split(' ')) {
            *slot = WORD_LIST
                .lines()
                .find(|listed| *listed == word)
                .expect("a recovery code's words are on the list");
        }
        out
    }

    /// The two positions, counted from 1 and in order, whose words the
    /// person types back to [`RecoveryCode::confirm`]. The SDK picks them at
    /// random when it hands out the code, so they stay the same for this
    /// object, and the next `recovery_code()` picks new ones.
    pub fn challenge(&self) -> [usize; 2] {
        self.challenge
    }

    /// Confirms that the person stored the code, with the words they typed
    /// back at the positions of [`RecoveryCode::challenge`], in that order.
    /// Letter case and the spacing around a word do not matter, as for
    /// [`OpenOptions::recover`](crate::OpenOptions::recover). When both
    /// match, the database forgets the code and keeps only the recovery
    /// key's public half, in its statement (RFC 0010, "The recovery code"),
    /// and every later open returns no code. A word that does not match
    /// fails with `InvalidValue`, naming its position, never a word, and the
    /// database keeps the code, so the person may try again.
    pub async fn confirm(&self, answers: [&str; 2]) -> Result<(), Error> {
        let [first, second] = self.challenge;
        self.confirm_at([(first, answers[0]), (second, answers[1])])
            .await
    }

    /// [`RecoveryCode::confirm`] with the positions given beside the
    /// words, as the bridge receives them; each position counts from 1.
    pub(crate) async fn confirm_at(&self, answers: [(usize, &str); 2]) -> Result<(), Error> {
        let words = self.code.words();
        let words: Vec<&str> = words.split(' ').collect();
        for (position, answer) in answers {
            let typed = Zeroizing::new(answer.trim().to_lowercase());
            let expected = position.checked_sub(1).and_then(|i| words.get(i));
            if expected != Some(&typed.as_str()) {
                return Err(Error::new(
                    ErrorCode::InvalidValue,
                    crate::texts::error::recovery_word_wrong(position),
                ));
            }
        }
        let Some(db) = &self.db else {
            return Ok(());
        };
        let (keys, home) = {
            let inner = lock(db);
            let keys = Keys {
                member: inner.member.clone(),
                account: inner.account.clone(),
                code: None,
                upgraded: false,
            };
            (keys, inner.home.clone())
        };
        home.save(&keys).await?;
        lock(db).code = None;
        Ok(())
    }
}

impl fmt::Display for RecoveryCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecoveryCode(redacted)")
    }
}

impl fmt::Debug for RecoveryCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecoveryCode(redacted)")
    }
}

#[cfg(test)]
#[path = "pairing_tests.rs"]
mod tests;
