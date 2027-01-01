//! The SDK's one error, with a code and the ids it concerns, never content,
//! a key or a personal field; `UnknownAccount` also carries the account's
//! public fingerprint (RFC 0009, "Errors"; RFC 0003, "Keys never
//! reach logs, errors or telemetry").

use std::fmt;

use crate::members::Fingerprint;

/// What the SDK refused, or why a call failed. Its message names the call
/// and the ids it concerns, never a value.
#[derive(Clone, PartialEq, Eq)]
pub struct Error {
    code: ErrorCode,
    message: String,
    fingerprint: Option<Fingerprint>,
    position: Option<u8>,
    tries_left: Option<u8>,
    reason: Option<&'static str>,
}

/// The codes of [`Error`], RFC 0009's codes in Rust case. Only the codes
/// of the calls this SDK has are listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorCode {
    /// The lock cannot be read, or breaks the rules RFC 0005 gives a lock,
    /// or is refused against the lock the database was last opened with:
    /// another `model.id`, or a change that is not additive (RFC 0005,
    /// "Two checks: at build and on the device"). The message names each refused change.
    ModelRefused,
    /// The disk or the quota is full: freeing space may help.
    StorageFull,
    /// The database could not store or read what a call asked for another
    /// reason than a full disk, such as SQLite failing or a corrupt file.
    StorageFailed,
    /// The copy holds no such object, or the model no such collection,
    /// field or index.
    NotFound,
    /// A value does not fit the field's kind.
    InvalidValue,
    /// A personal field's person link is unset, so the value has no person
    /// to be sealed for (RFC 0009, "Personal fields").
    NoPerson,
    /// A personal field's person has a person key this device does not
    /// hold yet; retry once syncing has fetched it (Carsten, 2026-11-12,
    /// NOC-255).
    PersonKeyNotHeld,
    /// The space's genesis names another `model.id` than the lock's; the
    /// message names both.
    SpaceOfAnotherModel,
    /// The cursor was made under another model, index or equality prefix.
    CursorOfAnotherModel,
    /// No platform keystore is reachable and the app named no key file;
    /// the message names `key_file` (RFC 0009, "Open and close").
    KeyStoreUnavailable,
    /// The browser window offers no storage that outlives its tabs, as a
    /// private window of Safari or Firefox has no OPFS: the database does
    /// not open there, since its copy could live only in one tab's memory
    /// (Carsten, 2026-11-16, NOC-347).
    StorageUnavailable,
    /// The invitation's account is new to this database, and no
    /// fingerprint of it was passed to `members().add`. The error's
    /// [`fingerprint`](Error::fingerprint) is the account's.
    UnknownAccount,
    /// The member's role does not allow the call.
    NotAllowed,
    /// The member is no longer a member of the space.
    NotMember,
    /// The invitation's certificate does not hold: its account did not
    /// sign it, it certifies another member than the invitation's keys, or
    /// it is a sub-agent's. It can mean a forged invitation, which a person
    /// may need to see.
    InvalidCertificate,
    /// The invitation's member is a member of the space already.
    AlreadyMember,
    /// The call would leave the space without an admin: its last admin
    /// may not lower its own role (RFC 0008, "Roles and rights").
    LastAdmin,
    /// A write to a plugin field whose type and rule no plugin given to
    /// `OpenOptions::plugin` implements; the message names the type id and
    /// the rule (RFC 0011, "A type that is not registered").
    UnknownType,
    /// A write to an object this copy reads as moved to another space; the
    /// message names that space, where the object lives on (RFC 0016,
    /// "The SDK call and its notice").
    Moved,
    /// One operation of a write, or the operations of one object together,
    /// do not fit into one change under the relay's change limit, 16 MiB
    /// (RFC 0007, "Large changes"). A write above the limit is split into
    /// several changes, but only between objects, so one object must fit
    /// into one change; the message names the object, its size and the
    /// limit (NOC-431, B′).
    TooLarge,
    /// A first document from Markdown, `RichText::from_markdown`, written
    /// into a rich-text field that holds content in the copy: it would
    /// overwrite what others may be editing (RFC 0013, "The first
    /// content").
    #[cfg(ncdb_rich_text)]
    RichTextNotEmpty,
    /// An anchored edit, [`crate::RichTextEdit`], whose quote does not
    /// occur in the version read: the agent quotes the Markdown as it read
    /// it (RFC 0013, "An agent: anchored edits").
    #[cfg(ncdb_rich_text)]
    AnchorNotFound,
    /// An anchored edit whose quote occurs more than once in the version
    /// read; the message names the number of matches, and the agent quotes
    /// more.
    #[cfg(ncdb_rich_text)]
    AnchorAmbiguous,
    /// An anchored edit whose quote occurs in the version read, but with an
    /// end inside markup, such as between `**` and the text it makes bold:
    /// the agent quotes the markup whole (Carsten, 2026-11-27, NOC-565).
    #[cfg(ncdb_rich_text)]
    AnchorInsideMarkup,
    /// An anchored edit whose version the database no longer holds: it
    /// holds one for 10 minutes from its last use, its read or an edit made
    /// with it, and never across an open (Carsten, 2026-11-27, NOC-566).
    /// The agent reads the field again.
    #[cfg(ncdb_rich_text)]
    VersionExpired,
    /// An anchored edit that touches or writes a part the core does not
    /// edit from Markdown yet, such as text inside an HTML tag, HTML in a
    /// replacement, or a mention in the middle of a run of text.
    #[cfg(ncdb_rich_text)]
    EditNotSupported,
    /// A rich-text write by a member of another account than the space's
    /// creating account: until a dependency update, only that account's
    /// members write a space's rich text, and every member parks an update
    /// by another account (RFC 0013, "A member of another account").
    /// Refused before anything is written; a move or copy of a written
    /// rich-text field into a space whose creating account is not the
    /// mover's is refused alike. It is no role: an admin cannot grant it,
    /// and the rule ends with the update.
    #[cfg(ncdb_rich_text)]
    RichTextOtherAccount,
    /// A device of the account declined the pairing request this database
    /// posted through the relay (RFC 0019, "In the SDK").
    PairingDeclined,
    /// A pairing request or wait is no longer open at the relay: it lapsed
    /// after 10 minutes, or was answered, declined or withdrawn (RFC 0019,
    /// "In the SDK"); [`Error::reason`] says which. The new device may post
    /// again.
    PairingExpired,
    /// The relay holds no pairing mailbox for the account: it does not
    /// serve the account, or no device of the account followed the mailbox
    /// yet. The app pairs with one scan or with the two codes (RFC 0019,
    /// "In the protocol").
    UnknownMailbox,
    /// An inline file larger than 256 KiB, from `InlineFile::new` or a
    /// write that sets one, or a stored file larger than 1 GiB, from
    /// `space.files().add`; nothing is written (RFC 0022, "The inline
    /// file", "On a member"). The message names the limit.
    FileTooLarge,
    /// `remove_member` found a newer account key the account space records
    /// and could not take it in time: the app retries on its own after the
    /// next sync, without asking the user (NOC-938).
    AccountKeyNotTaken,
    /// `remove_member` still could not take a newer account key, 2 minutes
    /// after it first refused the member with `AccountKeyNotTaken` on this
    /// open database: the app tells the user plainly that the member is
    /// not removed yet (NOC-938).
    RemovalOverdue,
    /// In a browser: the browser dropped the database's files on OPFS
    /// while IndexedDB kept its keys, as Chromium does with a private
    /// window's OPFS. Nothing opens; the app deletes the database with
    /// `delete_browser_database` and opens a new one, a new device
    /// (RFC 0009, "The Rust SDK"; NOC-891).
    StorageLost,
    /// The keystore holds the database's entry but refuses it to this
    /// build, as the macOS keychain refuses a build it does not admit; the
    /// message names the path and the entry and says what to do (RFC 0003,
    /// "The member key"; NOC-987).
    KeyStoreAccessDenied,
    /// A stored file this device does not hold whole, from
    /// `space.files().reader` (RFC 0022, "What a member sees before the
    /// bytes arrive").
    FileNotLocal,
    /// A stored file whose bytes do not open with its reference, from
    /// `space.files().reader`; the store keeps them (RFC 0022, "What a
    /// member sees before the bytes arrive").
    FileDamaged,
    /// A call that needs the relay found none it can reach: `keep` or
    /// `save` of a stored file this device does not hold, on a database
    /// opened without a relay or closed while it waited (RFC 0009,
    /// "Errors").
    Unavailable,
    /// The relay refused a stored file for the quota of the space that was
    /// to take it: the copy a move of an object asks for (RFC 0022, "Cost
    /// and quota", "Moving and copying an object").
    FileQuota,
    /// In a browser: a stored file above the cache limit, `fileCacheLimit`,
    /// which `space.files().keep` refuses to load; the app opens it with
    /// `save` (RFC 0022, "Large files in a browser").
    NotCacheable,
}

impl Error {
    pub(crate) fn new(code: ErrorCode, message: impl Into<String>) -> Error {
        Error {
            code,
            message: message.into(),
            fingerprint: None,
            position: None,
            tries_left: None,
            reason: None,
        }
    }

    /// The error with the fingerprint of the account it concerns.
    pub(crate) fn with_fingerprint(self, fingerprint: Fingerprint) -> Error {
        Error {
            fingerprint: Some(fingerprint),
            ..self
        }
    }

    /// The error with the first typed word that does not match, 1 or 2,
    /// and the pairs of words still allowed before the request is
    /// declined.
    pub(crate) fn with_wrong_word(self, position: u8, tries_left: u8) -> Error {
        Error {
            position: Some(position),
            tries_left: Some(tries_left),
            ..self
        }
    }

    /// The error with why the pairing request is no longer open.
    pub(crate) fn with_reason(self, reason: &'static str) -> Error {
        Error {
            reason: Some(reason),
            ..self
        }
    }

    /// The error's code.
    pub fn code(&self) -> ErrorCode {
        self.code
    }

    /// The fingerprint of the account the error concerns: set on
    /// `UnknownAccount`, for a person to compare before the app passes it
    /// to `members().add` (RFC 0009, "Invitations and members").
    pub fn fingerprint(&self) -> Option<&Fingerprint> {
        self.fingerprint.as_ref()
    }

    /// The first typed word that does not match, 1 or 2: set on the
    /// `InvalidValue` that accepting a pairing request with the typed words
    /// gives when a word is wrong, and on no other error (RFC 0019, "The
    /// challenge"; Carsten, 2026-12-23, NOC-1039).
    pub fn position(&self) -> Option<u8> {
        self.position
    }

    /// The pairs of typed words still allowed before the request is
    /// declined, 2 and then 1: set beside [`position`](Error::position).
    pub fn tries_left(&self) -> Option<u8> {
        self.tries_left
    }

    /// Why the pairing request or wait is no longer open: set on every
    /// `PairingExpired`, and on no other error (RFC 0019, "In the
    /// protocol"; Carsten, 2026-12-23, NOC-1035). One of five:
    ///
    /// - `"lapsed"`: it lapsed after 10 minutes, or this device does not
    ///   know why it closed; the new device starts pairing again.
    /// - `"withdrawn"`: the new device withdrew it.
    /// - `"answered"`: a device of the account already answered, declined
    ///   or challenged it; there is nothing to do on this device.
    /// - `"notWaiting"`: the device scanned for `pair_through_relay` waits
    ///   for no answer from this account.
    /// - `"replaced"`: the new device posted another request or a wait,
    ///   which took this one's place; answer the newer request or scan the
    ///   new device.
    pub fn reason(&self) -> Option<&'static str> {
        self.reason
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Error({:?}: {})", self.code, self.message)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

/// A failure of the view, which only the database itself can cause:
/// `StorageFull` when the disk or the quota is full, `StorageFailed`
/// otherwise (NOC-95, 4 B).
pub(crate) fn storage(error: ncdb_core::view::Error) -> Error {
    let code = match error.is_full() {
        true => ErrorCode::StorageFull,
        false => ErrorCode::StorageFailed,
    };
    Error::new(code, crate::texts::error::view_failed(error))
}

#[cfg(test)]
mod tests {
    #[cfg(target_arch = "wasm32")]
    use wasm_bindgen_test::wasm_bindgen_test as test;

    use super::*;

    /// Only a full disk tells the app to free space (NOC-95, 4 B); the
    /// core's own test holds which SQLite errors are full.
    #[test]
    fn a_failure_of_the_view_that_is_not_a_full_disk_is_storage_failed() {
        let error = storage(ncdb_core::view::Error::Corrupt("log"));

        assert_eq!(error.code(), ErrorCode::StorageFailed);
    }
}
