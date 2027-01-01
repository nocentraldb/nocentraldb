//! NoCentralDB's Rust SDK (RFC 0009, `docs/rfc/0009-sdk-api.md`): the calls
//! of the TypeScript SDK in snake case, fields read and written by name
//! with [`Value`] (decision S18).
//!
//! ```
//! # use nocentraldb::{Db, OpenOptions, Value};
//! # async fn example(lock: &str) -> Result<(), nocentraldb::Error> {
//! let db = Db::open(OpenOptions::new(lock).in_memory()).await?;
//! let project = db.spaces().create().await?;
//! let written = project.write(|tx| {
//!     tx.create("tasks", [("title", Value::from("Ship the SDK"))])?;
//!     Ok(())
//! }).await?;
//! let task = project.get("tasks", written.ids[0]).await?;
//! # Ok(())
//! # }
//! ```
//!
//! A database lives in the directory [`OpenOptions::path`] names, with its
//! keys in the platform keystore or the file [`OpenOptions::key_file`]
//! names, and is found again when it is reopened; [`OpenOptions::in_memory`]
//! keeps both in memory, for tests (RFC 0009, "The Rust SDK", **Where the
//! database lives.**).
//!
//! Every call runs on the device and never waits for the network (RFC
//! 0006, "Reads never touch the network"). A database opened with
//! [`OpenOptions::relay`] syncs with that relay in the background (RFC
//! 0007), and [`Db::sync`] reports how far; see [`Db`] for what the SDK
//! leaves out.
//!
//! A rich-text field (RFC 0013, "The Rust SDK") reads as [`RichText`]:
//! its Markdown, its plain text, its tree and its mentions. A first
//! document is written with [`RichText::from_markdown`], and an agent
//! edits the field with [`RichTextEdit`] at the version
//! [`Space::read_rich_text`] gave, a focused edit that merges with what
//! others wrote since. Every build of this crate holds rich text, as the
//! npm package `@nocentraldb/sdk` does; no Cargo feature turns it on or
//! off. The SDK has no editor binding; that is the TypeScript SDK's.
//!
//! ```
//! # use nocentraldb::{ObjectId, RichText, RichTextEdit, Space, Value};
//! # async fn example(space: &Space, task: ObjectId) -> Result<(), nocentraldb::Error> {
//! let reading = space.read_rich_text("tasks", task, "body").await?;
//! let edit = RichTextEdit::at(reading.version()).replace("about it", "about the plan");
//! space.write(|tx| {
//!     tx.update("tasks", task, [("body", Value::from(edit))])?;
//!     Ok(())
//! }).await?;
//! # Ok(())
//! # }
//! ```
//!
//! As hardening, until a dependency update, only members of the account
//! that created a space write its rich text. A member of another account
//! reads the field, and its rich-text writes, anchored edits, first
//! documents, and moves or copies of a written rich-text field into a
//! space of another creating account are refused with
//! [`ErrorCode::RichTextOtherAccount`]. A linked per-database account
//! counts as another account. An update such a member writes outside the
//! SDK is parked on every copy, counted in [`Space::status`] under
//! [`ParkReason::RichTextOtherAccount`], and folds once the rule is lifted
//! (RFC 0013, "A member of another account").

mod account;
mod ad_hoc;
mod admission;
#[cfg(target_arch = "wasm32")]
mod browser;
// The worker's side of the TypeScript SDK (NOC-176): public only with the
// feature `bridge`, which only the crate `nocentraldb-wasm` turns on, and
// hidden from the docs, so the SDK's browser calls stay crate-internal
// (Carsten, 2026-11-12, NOC-274, point 1; NOC-176, A).
#[cfg(any(test, feature = "bridge"))]
#[doc(hidden)]
pub mod bridge;
mod causal;
mod changes;
mod choice;
mod clock;
mod date;
mod db;
mod delete;
mod durability;
mod edge;
mod elsewhere;
mod encode;
mod erase;
mod erasures;
mod error;
mod file_adds;
mod file_copies;
mod file_loads;
mod handle;
mod id;
mod inline_file;
mod keys;
mod list;
mod lock;
mod mailbox;
mod members;
mod move_back;
mod moves;
mod moving;
mod moving_files;
mod next;
mod object;
mod options;
mod pairing;
mod person_key_entry;
mod personal;
mod query;
mod references;
mod relay;
mod space_state;
mod stored_file;
// What the TypeScript SDK's rich-text editor binding asks through the
// bridge (NOC-461), and the rich-text update a move or an ad-hoc copy
// writes (NOC-539), built only with the compiler cfg `ncdb_rich_text`.
#[cfg(ncdb_rich_text)]
#[cfg_attr(not(any(test, feature = "bridge")), allow(dead_code))]
mod rich_text;
// The refusal of a rich-text write by a member of another account than the
// space's creating account, until a dependency update (NOC-606).
#[cfg(ncdb_rich_text)]
mod rich_text_account;
// Re-creating a rich-text document in another space, for a move and an
// ad-hoc copy (NOC-539).
#[cfg(ncdb_rich_text)]
mod rich_text_copy;
// An agent's anchored edits of a rich-text field (RFC 0013, "An agent:
// anchored edits"; NOC-464), built only with the compiler cfg
// `ncdb_rich_text`.
#[cfg(ncdb_rich_text)]
mod rich_text_agent;
// A rich-text field as the Rust SDK reads and writes it (RFC 0013, "The
// Rust SDK"; NOC-463), built only with the compiler cfg `ncdb_rich_text`.
#[cfg(ncdb_rich_text)]
mod rich_text_field;
mod space;
mod split;
mod status;
mod subscribe;
mod sync;
// Generated from texts/ by scripts/texts.mjs, which the gate
// compares byte for byte, so rustfmt leaves it as written.
#[rustfmt::skip]
mod texts;
mod tx;
mod value;
mod view_report;
mod vocabulary;

pub use account::{
    AccountOrigin, AccountSpace, AccountSpaceList, AccountSpaces, Removed, verify_account_signature,
};
pub use ad_hoc::{AdHoc, AdHocCreated};
pub use causal::{Order, Version};
pub use changes::{Change, Changes};
pub use choice::Choice;
pub use date::{Date, Timestamp};
pub use db::{Db, OpenOptions};
pub use delete::{DeleteDatabase, delete_database, delete_database_with};
#[cfg(target_arch = "wasm32")]
pub use delete::{delete_browser_database, delete_browser_database_with};
pub use file_loads::FileEvent;
pub use inline_file::InlineFile;
pub use options::FilePolicy;
pub use stored_file::{DbFiles, File, FileInfo, FileMeta, FileReader, FileState, SpaceFiles};

// The Rust snippets of docs/getting-started.md, compiled by the doc tests,
// so the guide cannot drift from the SDK.
#[cfg(doctest)]
#[doc = include_str!("../../../docs/getting-started.md")]
pub struct GettingStarted;

// The Rust snippet of docs/bulk-import.md, compiled the same way (NOC-414).
#[cfg(doctest)]
#[doc = include_str!("../../../docs/bulk-import.md")]
pub struct BulkImport;

// The Rust snippets of docs/pairing.md, compiled the same way (NOC-1036).
#[cfg(doctest)]
#[doc = include_str!("../../../docs/pairing.md")]
pub struct PairingGuide;

// The Rust code of the landing page's code section, compiled the same way, so
// the page cannot drift from the SDK either.
#[cfg(doctest)]
#[doc = include_str!("../../../site/src/components/code-rust.md")]
pub struct LandingPage;

// The Rust snippets of the docs page "How NoCentralDB works", compiled the
// same way.
#[cfg(doctest)]
#[doc = include_str!("../../../site/src/content/docs/docs/how-it-works.md")]
pub struct HowItWorks;

#[cfg(test)]
mod agent_tests;
#[cfg(test)]
mod causal_tests;
#[cfg(test)]
mod clear_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod delete_tests;
#[cfg(test)]
mod durability_tests;
#[cfg(test)]
mod edge_tests;
#[cfg(test)]
mod erasure_waiting_tests;
#[cfg(test)]
mod fold_feed_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod handle_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod moving_files_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod moving_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod older_lock_tests;
#[cfg(test)]
mod page_limit_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod personal_reopen_tests;
#[cfg(test)]
mod personal_write_tests;
#[cfg(test)]
mod read_cost_tests;
#[cfg(all(test, ncdb_rich_text))]
mod references_rich_text_tests;
#[cfg(test)]
mod restore_tests;
#[cfg(all(test, ncdb_rich_text))]
mod rich_text_account_tests;
#[cfg(all(test, ncdb_rich_text))]
mod rich_text_edit_tests;
#[cfg(all(test, ncdb_rich_text))]
mod rich_text_field_tests;
#[cfg(all(test, ncdb_rich_text))]
mod rich_text_from_markdown_html_tests;
#[cfg(all(test, ncdb_rich_text))]
mod rich_text_from_markdown_tests;
#[cfg(all(test, ncdb_rich_text))]
mod rich_text_move_tests;
#[cfg(all(test, ncdb_rich_text))]
mod rich_text_nodes_tests;
#[cfg(test)]
mod shorthand_tests;
#[cfg(test)]
mod shred_gap_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod split_sync_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod split_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod status_age_tests;
#[cfg(test)]
mod through_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod unknown_option_tests;
#[cfg(all(test, target_arch = "wasm32"))]
mod wasm_tests;
#[cfg(test)]
mod writer_model_tests;
pub use erase::{Erased, ErasedIn, ErasureRequest, SignOffs, Signed, Skipped};
pub use erasures::{Acknowledged, Erasure, ErasureMember, ErasureState, Erasures};
pub use error::{Error, ErrorCode};
pub use id::{ChangeId, ObjectId, SpaceId};
pub use list::{SpaceInfo, SpaceModel};
pub use mailbox::{
    IncomingPairing, PairedThroughRelay, PairingChallenge, PairingRequest, PairingRequests,
    PairingWait, fingerprint_word_list,
};
pub use members::{
    AddMember, Fingerprint, Invitation, MemberId, MemberInfo, MemberKind, Members, Notice,
    NoticeCode, Role,
};
pub use moves::{Edit, LaterEdit, LaterEdits, MoveConflict, Moves};
pub use moving::Moved;
pub use ncdb_plugin::Data;
pub use object::Object;
pub use pairing::{Account, PairKind, Paired, PairingAnswer, RecoveryCode};
pub use query::{Cursor, Page, Query};
pub use references::{References, StaleReference};
#[cfg(ncdb_rich_text)]
pub use rich_text_agent::{RichTextEdit, RichTextReading, RichTextVersion};
#[cfg(ncdb_rich_text)]
pub use rich_text_field::RichText;
pub use space::{Space, Spaces, Written};
pub use status::{
    ParkReason, ProvisionalErasure, Refused, RejectReason, SpaceStatus, SpaceStatusReport,
};
pub use subscribe::Origin;
pub use sync::{Connection, SyncReport, SyncStatus};
pub use tx::Create;
pub use tx::Transaction;
pub use value::{Reference, Value};
pub use view_report::{RebuildProgress, ViewReport, ViewStatus};
