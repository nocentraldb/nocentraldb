//! The errors of RFC 0007 ("The errors"). An error never carries a frame,
//! a payload or any content: it names the code.

use std::fmt;

/// An error code of RFC 0007.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    /// The relay speaks none of the member's protocol versions.
    UnsupportedVersion,
    /// A request arrived before a valid `auth`, or the signature was wrong.
    Unauthenticated,
    /// The connection's member id is not a current member of the space.
    NotMember,
    /// The member was removed from the space.
    RemovedMember,
    /// The relay holds no log for this space id.
    UnknownSpace,
    /// A space-creating change names a space the relay already holds.
    SpaceExists,
    /// The member may not create spaces on this relay.
    NotAllowed,
    /// The frame is not well-formed or not canonical CBOR.
    Malformed,
    /// The frame exceeds the largest frame the relay accepts.
    TooLarge,
    /// The relay cannot check the change: it does not know its suite.
    UnsupportedSuite,
    /// The signature does not verify against the author's signing key.
    BadSignature,
    /// The author may not write the change.
    AuthorNotMember,
    /// A control change breaks the membership rules.
    MembershipRule,
    /// An erasure decision that finalizes a provisional shred arrived less
    /// than 7 days, by the relay's clock, after the relay accepted that
    /// shred (RFC 0008, "A provisional erasure in a space with one
    /// account"; Carsten, 2026-11-11, NOC-230). The member pushes it again
    /// later.
    TooEarly,
    /// The cursor belongs to an earlier relay epoch.
    EpochChanged,
    /// A person-key record the relay does not accept.
    BadRecord,
    /// The cursor points before a range moved into the archive.
    Compacted,
    /// The cursor is above the head.
    BadCursor,
    /// The member or the space exceeded its quota.
    RateLimited,
    /// The relay holds no mailbox record for the identity, so no device of
    /// the account could open a pairing request, or it does not serve the
    /// account (RFC 0019, "In the protocol").
    UnknownMailbox,
    /// The request id names no open pairing request or wait this connection
    /// may answer or ask about, or the member id no open wait for the
    /// account (RFC 0019, "In the protocol").
    UnknownRequest,
    /// The space's store holds no committed file under that id (RFC 0007,
    /// "Stored files").
    FileMissing,
    /// The file's size is above the largest sealed file the relay accepts.
    FileTooLarge,
    /// The parts do not match the file's id or size.
    FileMismatch,
    /// A commit or a copy would take the identity's stored file bytes
    /// above its limit (RFC 0015, "Stored file bytes").
    FileQuota,
    /// The backend failed or timed out. Nothing was appended.
    Unavailable,
}

impl ErrorCode {
    /// The code as the protocol writes it.
    pub fn code(self) -> &'static str {
        match self {
            ErrorCode::UnsupportedVersion => "unsupported_version",
            ErrorCode::Unauthenticated => "unauthenticated",
            ErrorCode::NotMember => "not_member",
            ErrorCode::RemovedMember => "removed_member",
            ErrorCode::UnknownSpace => "unknown_space",
            ErrorCode::SpaceExists => "space_exists",
            ErrorCode::NotAllowed => "not_allowed",
            ErrorCode::Malformed => "malformed",
            ErrorCode::TooLarge => "too_large",
            ErrorCode::UnsupportedSuite => "unsupported_suite",
            ErrorCode::BadSignature => "bad_signature",
            ErrorCode::AuthorNotMember => "author_not_member",
            ErrorCode::MembershipRule => "membership_rule",
            ErrorCode::TooEarly => "too_early",
            ErrorCode::EpochChanged => "epoch_changed",
            ErrorCode::BadRecord => "bad_record",
            ErrorCode::Compacted => "compacted",
            ErrorCode::BadCursor => "bad_cursor",
            ErrorCode::RateLimited => "rate_limited",
            ErrorCode::UnknownMailbox => "unknown_mailbox",
            ErrorCode::UnknownRequest => "unknown_request",
            ErrorCode::FileMissing => "file_missing",
            ErrorCode::FileTooLarge => "file_too_large",
            ErrorCode::FileMismatch => "file_mismatch",
            ErrorCode::FileQuota => "file_quota",
            ErrorCode::Unavailable => "unavailable",
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for ErrorCode {}
