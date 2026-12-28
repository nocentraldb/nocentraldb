//! The NoCentralDB relay core, as RFC 0007 (`docs/rfc/0007-relay.md`)
//! defines it.
//!
//! All checks live here, the same for every deployment; a backend only
//! stores. [`Relay`] runs "What the relay checks" on every pushed frame and
//! on every read, with RFC 0008's `resolve` from `ncdb-core` for
//! membership, and answers with the codes of "The errors" ([`ErrorCode`]).
//! [`Relay::admit`] takes an admission token (RFC 0015, "Admission
//! tokens"). [`auth`] verifies the signed challenge that opens a connection. The
//! backend interface is [`store::RelayStore`], the membership table's rows
//! are [`record`], the one test suite every backend passes is
//! [`conformance`], and the first backend, SQLite, is [`sqlite`].
//!
//! RFC 0007's messages as bytes are [`wire`], and one `entries` message of
//! a pull or a subscription is [`page`]: every deployment speaks them, the
//! WebSocket server of the crate `ncdb-relay-server` and the Lambda
//! function on AWS alike.
//!
//! The `keys`, `person-keys` and `put-person-keys` requests of "Keys and the
//! person-key store" are [`Relay::keys`], [`Relay::person_keys`] and
//! [`Relay::put_person_keys`].
//!
//! When the relay accepts a shred, it deletes the shredded key's record at
//! once (RFC 0008, "A shred is final when accepted"): no later change can
//! reject an accepted shred. No new record of a shredded id is accepted.
//!
//! A frame too large for one message goes up through an upload and comes
//! down through a download token (RFC 0007, "Large changes"):
//! [`Relay::begin_upload`], [`Relay::fill_upload`], [`Relay::push_frames`],
//! [`Relay::begin_download`] and [`Relay::download`].
//!
//! A space's file store (RFC 0007, "Stored files") is [`Relay::file_upload`],
//! [`Relay::file_commit`], [`Relay::file_fetch`] and [`Relay::file_copy`],
//! with the file limit of RFC 0015; its backend interface is
//! [`store::file::FileStore`], apart from [`store::RelayStore`], and
//! [`store::file::FileTokenUrls`] where a deployment serves the URLs
//! itself.
//!
//! An account's pairing mailbox (RFC 0019, "R1. A pairing mailbox per
//! account") is [`pairing`]: who follows it, who posts to it and who
//! answers, its limits and its lifetime. Its backend interface is
//! [`store::pairing::PairingStore`], apart from [`store::RelayStore`].
//!
//! A restore ends with [`Relay::end_restore`] (RFC 0007, "Restores and the
//! relay epoch"): it re-applies every accepted shred in the restored log
//! and then draws a new epoch. The relay does not refuse requests by itself
//! until then; the operator keeps it closed while a restore runs.

mod admission;
pub mod auth;
pub mod conformance;
mod error;
mod file;
mod keys;
mod keys_page;
mod known;
mod large;
pub mod page;
pub mod pairing;
pub mod record;
mod relay;
mod removal;
mod restore;
mod shred;
pub mod sqlite;
pub mod store;
pub mod wire;

pub use error::ErrorCode;
pub use file::{
    FILE_UPLOAD_KEPT_FOR, FILE_UPLOAD_PAUSE, FILE_URL_VALID_FOR, FilePut, Granted, GrantedPart,
    PART_URL_VALID_FOR,
};
pub use keys::PersonKeys;
pub use keys_page::Keys;
pub use large::{DOWNLOAD_URL_VALID_FOR, Filled, PushFrame, UPLOAD_URL_VALID_FOR};
pub use relay::{Config, FINALIZE_AFTER, MAX_FRAME, PAGE_BYTES, Pulled, Push, Pushed, Relay};
pub use restore::EndRestore;
