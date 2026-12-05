//! A member's invitation (RFC 0009, "Invitations and members"): its public
//! identity, which the app carries to an admin of a space. Nothing in it is
//! secret, and no key bytes reach the app (RFC 0003, "How the SDK hides keys").
//!
//! Its text form is `ncdb-invite-1:` and unpadded base64url of a fixed
//! binary layout that starts with a version byte (RFC 0003, "Invitation";
//! the owner's NOC-141 A, Carsten, 2026-11-10). The layout holds only what
//! a reader cannot rebuild: the member id, certificate key 4 and the
//! statement's account key are derived, so no two fields can disagree.
//!
//! A database waiting to be paired has no certificate yet: its invitation
//! is version 2, its two public keys and the kind it asks to be paired as,
//! 66 bytes, which only pairing accepts (RFC 0003, "Invitation"; Carsten,
//! 2026-11-12, NOC-285).

use std::str::FromStr;

use data_encoding::BASE64URL_NOPAD;
use ncdb_core::keys::MemberPublicKey;
use ncdb_core::membership::{AccountKeyStatement, Certificate, MemberKind};
use sha2::{Digest, Sha256};

use crate::db::Inner;
use crate::error::{Error, ErrorCode};

/// What every invitation's text starts with.
const PREFIX: &str = "ncdb-invite-1:";
/// The layout's version byte.
const VERSION: u8 = 1;
/// The version of the invitation of a member waiting to be paired, and
/// its length.
const WAITING_VERSION: u8 = 2;
const WAITING: usize = 66;
/// The version of a sub-agent's invitation, before its parent adds it,
/// and its length: the version byte and the two public keys (Carsten,
/// 2026-11-15, NOC-320 Q1).
const SUB_AGENT_VERSION: u8 = 3;
const SUB_AGENT: usize = 65;
/// The length of the layout without a statement, and with one.
const PLAIN: usize = 163;
const WITH_STATEMENT: usize = 267;

/// The public identity of a member, from [`Db::invitation`](crate::Db::invitation):
/// its member id, its two public keys, the certificate its account signed,
/// and its account's [`Fingerprint`]. An admin adds it to a space with
/// [`Members::add`](crate::Members::add).
///
/// Its text form, to carry it between devices, is what `Display` writes
/// and `FromStr` reads: `text.parse::<Invitation>()` checks only the
/// layout, and [`Members::add`](crate::Members::add) checks the certificate.
#[derive(Clone, PartialEq, Eq)]
pub struct Invitation {
    pub(crate) key: MemberPublicKey,
    pub(crate) form: Form,
}

/// What an invitation carries besides the member's keys.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Form {
    /// The certificate its account signed: version 1.
    Certified(Certificate),
    /// No certificate yet: a member waiting to be paired as this kind,
    /// version 2.
    Waiting(MemberKind),
    /// No certificate yet: a sub-agent, whose parent signs its
    /// certificate when it adds it, version 3.
    SubAgent,
}

/// The fingerprint of an account, which a person compares once before an
/// admin adds a member of an account new to its database, the way
/// messaging apps compare safety numbers (RFC 0003, "Sharing a space key
/// with a new member").
///
/// It shows as 60 digits in twelve blocks of five, as RFC 0010 gives it
/// ("The fingerprint"), and as 32 words of its full digest
/// ([`Fingerprint::words`], RFC 0019), for a person to compare one form on
/// both screens; two fingerprints also compare with `==`. An account's is over its recovery key, or over its
/// account key while its certificates carry no statement. A member waiting
/// to be paired has no account yet: its invitation's fingerprint is the
/// member's own, over its member id under a context of its own, so it can
/// never equal an account's.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fingerprint(pub(crate) [u8; 32], pub(crate) &'static [u8]);

impl Fingerprint {
    /// The context string in front of an account's key (RFC 0010, "The
    /// fingerprint").
    const ACCOUNT: &'static [u8] = b"nocentraldb/account-fingerprint";
    /// The context string in front of the member id of a member waiting to
    /// be paired (Carsten, 2026-11-13, NOC-288).
    const MEMBER: &'static [u8] = b"nocentraldb/member-fingerprint";

    /// The fingerprint of the account whose identity is `key`: its
    /// recovery key, or its account key while it has no statement.
    pub(crate) fn account(key: [u8; 32]) -> Fingerprint {
        Fingerprint(key, Fingerprint::ACCOUNT)
    }

    /// The fingerprint of a member waiting to be paired, over its member id.
    pub(crate) fn member(id: [u8; 32]) -> Fingerprint {
        Fingerprint(id, Fingerprint::MEMBER)
    }

    /// The fingerprint's 32 words, one per byte of its digest, from the PGP
    /// word list: a second way to show the same full digest that the digits
    /// show, for a person to compare or read aloud (RFC 0019, "R2. The
    /// fingerprint as words"). The byte at an even offset reads from the
    /// list's two-syllable words, the one at an odd offset from its
    /// three-syllable words, each written with the list's own capitals; an
    /// app shows them in eight blocks of four. [`Display`](std::fmt::Display)
    /// keeps the digits.
    pub fn words(&self) -> [&'static str; 32] {
        ncdb_core::fingerprint_words::words(&self.digest())
    }

    /// `SHA-256(context || key)`, the digest both forms show.
    fn digest(&self) -> [u8; 32] {
        Sha256::new()
            .chain_update(self.1)
            .chain_update(self.0)
            .finalize()
            .into()
    }

    /// The fingerprint's twelve blocks of five digits, the most significant
    /// first: the digest read as a big-endian integer, mod 10^60. Each
    /// division by 10^5 gives the next block from the end.
    fn blocks(&self) -> [u32; 12] {
        let mut hash = self.digest();
        let mut blocks = [0; 12];
        for block in blocks.iter_mut().rev() {
            let mut remainder = 0u64;
            for byte in hash.iter_mut() {
                let current = (remainder << 8) | u64::from(*byte);
                *byte = (current / 100_000) as u8;
                remainder = current % 100_000;
            }
            *block = remainder as u32;
        }
        blocks
    }
}

impl std::fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, block) in self.blocks().iter().enumerate() {
            if i > 0 {
                f.write_str(" ")?;
            }
            write!(f, "{block:05}")?;
        }
        Ok(())
    }
}

impl Invitation {
    /// The invitation of the database's own member: version 2 while it
    /// waits to be paired.
    pub(crate) fn of(inner: &Inner) -> Invitation {
        let member = inner.member.key();
        let form = match inner.account.certificate(member.id(), inner.kind) {
            _ if inner.kind == MemberKind::SubAgent => Form::SubAgent,
            Some(certificate) => Form::Certified(certificate),
            None => Form::Waiting(inner.kind),
        };
        Invitation {
            key: member.public(),
            form,
        }
    }

    /// The id of the invitation's member: what an admin's
    /// [`Members::list`](crate::Members::list) shows for it once it added
    /// it, and what [`Db::member`](crate::Db::member) gives on the member's
    /// own database. It is a hash of the two public keys the invitation
    /// carries, so it is known before any space holds the member, and it
    /// shows no secret (Carsten, 2026-11-29, NOC-661).
    pub fn member(&self) -> crate::MemberId {
        crate::MemberId(self.key.id())
    }

    /// The fingerprint of the account that certified the member. An
    /// invitation of a member waiting to be paired has no account yet: its
    /// fingerprint is the member's own, over its member id under the context
    /// `"nocentraldb/member-fingerprint"`, which a person may compare on
    /// both screens before pairing it.
    pub fn fingerprint(&self) -> Fingerprint {
        match &self.form {
            Form::Certified(certificate) => Fingerprint::of(certificate),
            Form::Waiting(_) | Form::SubAgent => Fingerprint::member(self.key.id().0),
        }
    }

    /// The certificate of a certified invitation, for the tests that spoil
    /// one.
    #[cfg(test)]
    pub(crate) fn certificate_mut(&mut self) -> &mut Certificate {
        match &mut self.form {
            Form::Certified(certificate) => certificate,
            Form::Waiting(_) | Form::SubAgent => panic!("the invitation has no certificate"),
        }
    }

    /// The certificate, unless the member waits to be paired.
    pub(crate) fn certificate(&self) -> Option<&Certificate> {
        match &self.form {
            Form::Certified(certificate) => Some(certificate),
            Form::Waiting(_) | Form::SubAgent => None,
        }
    }
}

impl Fingerprint {
    /// The fingerprint of the account that signed `certificate`: over its
    /// statement's recovery key, the account's identity, or over the
    /// account key of a certificate without a statement (RFC 0003,
    /// "Account fingerprint").
    pub(crate) fn of(certificate: &Certificate) -> Fingerprint {
        match certificate.statement.as_deref() {
            Some(statement) => Fingerprint::account(statement.recovery_key),
            None => Fingerprint::account(certificate.account_key),
        }
    }
}

impl Invitation {
    /// The layout of RFC 0003, "Invitation".
    pub(crate) fn bytes(&self) -> Vec<u8> {
        let kind = |kind: MemberKind| match kind {
            MemberKind::Device => 1,
            MemberKind::Agent => 2,
            MemberKind::SubAgent => unreachable!("a database's member is a device or an agent"),
        };
        let certificate = match &self.form {
            Form::Certified(certificate) => certificate,
            Form::SubAgent => {
                let mut bytes = Vec::with_capacity(SUB_AGENT);
                bytes.push(SUB_AGENT_VERSION);
                bytes.extend_from_slice(&self.key.signing);
                bytes.extend_from_slice(&self.key.agreement);
                return bytes;
            }
            Form::Waiting(waiting) => {
                let mut bytes = Vec::with_capacity(WAITING);
                bytes.push(WAITING_VERSION);
                bytes.extend_from_slice(&self.key.signing);
                bytes.extend_from_slice(&self.key.agreement);
                bytes.push(kind(*waiting));
                return bytes;
            }
        };
        let mut bytes = Vec::with_capacity(WITH_STATEMENT);
        bytes.push(VERSION);
        bytes.extend_from_slice(&self.key.signing);
        bytes.extend_from_slice(&self.key.agreement);
        bytes.extend_from_slice(&certificate.account_key);
        bytes.push(kind(certificate.kind));
        bytes.extend_from_slice(&certificate.signature);
        match certificate.statement.as_deref() {
            None => bytes.push(0),
            Some(statement) => {
                bytes.push(1);
                bytes.extend_from_slice(&statement.recovery_key);
                bytes.extend_from_slice(&statement.number.to_be_bytes());
                bytes.extend_from_slice(&statement.signature);
            }
        }
        bytes
    }

    /// Reads the layout: its shape, not its signatures.
    pub(crate) fn read(bytes: &[u8]) -> Result<Invitation, &'static str> {
        let version = *bytes.first().ok_or("it is empty")?;
        let at = |offset: usize| -> [u8; 32] { bytes[offset..offset + 32].try_into().unwrap() };
        let kind = |byte: u8| match byte {
            1 => Ok(MemberKind::Device),
            2 => Ok(MemberKind::Agent),
            _ => Err(crate::texts::part::INVITATION_KIND),
        };
        if version == WAITING_VERSION {
            if bytes.len() != WAITING {
                return Err(crate::texts::part::INVITATION_LENGTH_V2);
            }
            return Ok(Invitation {
                key: MemberPublicKey {
                    signing: at(1),
                    agreement: at(33),
                },
                form: Form::Waiting(kind(bytes[65])?),
            });
        }
        if version == SUB_AGENT_VERSION {
            if bytes.len() != SUB_AGENT {
                return Err(crate::texts::part::INVITATION_LENGTH_V3);
            }
            return Ok(Invitation {
                key: MemberPublicKey {
                    signing: at(1),
                    agreement: at(33),
                },
                form: Form::SubAgent,
            });
        }
        if version != VERSION {
            return Err(crate::texts::part::INVITATION_VERSION);
        }
        if bytes.len() < PLAIN {
            return Err(crate::texts::part::INVITATION_TOO_SHORT);
        }
        let kind = kind(bytes[97])?;
        let account_key = at(65);
        let statement = match (bytes[162], bytes.len()) {
            (0, PLAIN) => None,
            (1, WITH_STATEMENT) => {
                let number = u64::from_be_bytes(bytes[195..203].try_into().unwrap());
                if number == 0 {
                    return Err(crate::texts::part::INVITATION_NUMBER_ZERO);
                }
                Some(Box::new(AccountKeyStatement {
                    recovery_key: at(163),
                    account_key,
                    number,
                    signature: bytes[203..267].try_into().unwrap(),
                }))
            }
            (0 | 1, _) => return Err(crate::texts::part::INVITATION_LENGTH),
            _ => return Err(crate::texts::part::INVITATION_STATEMENT_BYTE),
        };
        let key = MemberPublicKey {
            signing: at(1),
            agreement: at(33),
        };
        let certificate = Certificate {
            account_key,
            member: key.id(),
            kind,
            parent: None,
            signature: bytes[98..162].try_into().unwrap(),
            statement,
        };
        Ok(Invitation {
            key,
            form: Form::Certified(certificate),
        })
    }
}

/// `ncdb-invite-1:` and unpadded base64url of the layout.
impl std::fmt::Display for Invitation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{PREFIX}{}", BASE64URL_NOPAD.encode(&self.bytes()))
    }
}

/// Reads an invitation's text. A text that does not follow the layout is
/// refused with `InvalidValue`: another prefix, anything but unpadded
/// base64url, an unknown version, a kind other than a device or an agent,
/// a statement byte other than 0 or 1, a length that does not match it, or
/// account key number 0. Version 2, of a member waiting to be paired, is
/// read too; only pairing accepts it.
impl FromStr for Invitation {
    type Err = Error;

    fn from_str(text: &str) -> Result<Invitation, Error> {
        let invalid = |why: &str| {
            Error::new(
                ErrorCode::InvalidValue,
                crate::texts::error::not_an_invitation(why),
            )
        };
        let body = text
            .strip_prefix(PREFIX)
            .ok_or_else(|| invalid(crate::texts::part::INVITATION_PREFIX))?;
        let bytes = BASE64URL_NOPAD
            .decode(body.as_bytes())
            .map_err(|_| invalid(crate::texts::part::INVITATION_BASE64))?;
        Invitation::read(&bytes).map_err(invalid)
    }
}

impl std::fmt::Debug for Invitation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Invitation").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fingerprint").finish_non_exhaustive()
    }
}
