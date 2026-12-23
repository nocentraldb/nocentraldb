//! The bridge between the TypeScript SDK and this SDK in a dedicated worker
//! (NOC-176). Public only with the feature `bridge` and hidden from the
//! docs: the crate `nocentraldb-wasm` exports it to JavaScript (Carsten,
//! 2026-11-12, NOC-274, point 1), and no other crate turns the feature on.
//! Its API is one call, [`Bridge::handle`], bytes in and bytes out; the
//! message protocol below is what the TypeScript side mirrors.
//!
//! The protocol is not versioned: `@nocentraldb/sdk` ships the worker, the
//! wasm module and the TypeScript that speaks to it in one build, so both
//! sides are always of the same version.
//!
//! Each message is CBOR (`ncdb_core::cbor`), so the bridge adds no
//! dependency and its dispatch runs natively in tests, on a database in
//! memory, as well as in the worker.
//!
//! A request is a map `{"id": u64, "call": text, "args": map}`. Its
//! answer is `{"id": u64, "ok": value}`, or `{"id": u64, "error": {"code":
//! text, "message": text}}` with RFC 0009's error code (`notFound`,
//! `invalidValue`, ...) and the fields the error sets beside them:
//! `"fingerprint": text` for `unknownAccount`, and `"position": 1 | 2` and
//! `"triesLeft": u64` for a wrong typed pairing word, and `"reason":
//! "lapsed" | "withdrawn" | "answered" | "notWaiting"` for
//! `pairingExpired`. Calls are answered one at a time, in order.
//!
//! The calls of slice 1:
//!
//! - `open` `{"lock": text, "inMemory": bool, "name": text?, "relay":
//!   text | true?}`: opens the database, in memory or, in the browser, at a name
//!   on OPFS. Answers `{"sync": status}`, the first sync status (below).
//!   A second `open` fails with `invalidValue`.
//! - `close` `{}`: drops the database; any later call but `open` fails
//!   with `closed`. Answers `null`.
//! - `spaces.create` `{}`: answers the new space's id, 32 hex digits.
//! - `spaces.get` `{"space": id}`: answers the id, or fails with `notFound`.
//! - `spaces.list` `{}`: answers `[{"id": id, "role": text|null,
//!   "model": "ours" | "another"}]`.
//! - `write` `{"space": id, "ops": [op]}`, each op one of `{"op":
//!   "create", "collection": text, "values": map}`, `{"op": "update",
//!   "collection": text, "id": id, "values": map}`, `{"op": "delete",
//!   "collection": text, "id": id}` or `{"op": "restore", "collection":
//!   text, "id": id}`: answers `{"change": id, "ids": [id]}`.
//! - `get` `{"space": id, "collection": text, "id": id}`: answers `null`
//!   or `{"$id": id, "$space": id, "$deleted": bool, "fields": map}`.
//!
//! The calls of slice 4b, members (RFC 0009, "Invitations and members"),
//! in `members.rs`: `invitation`, `members.add`, `members.list`,
//! `members.remove` and `members.setRole`.
//!
//! The calls of slice 4, sync (RFC 0009, "Sync and status"):
//!
//! - `sync.pause` `{}` and `sync.resume` `{}`: stop and restart syncing.
//!   Answer `null`.
//! - `sync.isConfirmed` `{"change": id}`: whether the relay holds the
//!   change. Answers a bool. Waiting for a confirmation is the SDK's: a
//!   call that waits would hold back every call after it.
//! - `space.status` `{"space": id}`: the space's status (see
//!   [`space_status`]), and from then on a `spaceStatus` event whenever
//!   it changes, until the database closes.
//!
//! The calls of NOC-315, slice 1 (RFC 0009, "Spaces"):
//!
//! - `spaces.follow` `{}`: answers the list as `spaces.list` does, and
//!   from then on a `spaces` event whenever it changes, until the
//!   database closes.
//! - `space.leave` `{"space": id}`: writes this member's removal of
//!   itself. Answers `{"notice": notice}`; the last admin is refused with
//!   `lastAdmin`.
//!
//! The calls of NOC-318 S4, ad-hoc spaces (RFC 0009, "Sub-agents and
//! ad-hoc spaces"), in `ad_hoc.rs`: `spaces.createAdHoc`,
//! `space.sourceOf` and `space.copyOf`.
//!
//! The calls of NOC-476, moving objects (RFC 0016), in `moves.rs`:
//! `space.move` and `space.moves.laterEdits`, `.carryOver` and
//! `.conflicts`; a `get` of a trace also answers `"$moved": {"space": id}`.
//!
//! The calls of NOC-827, the causal version of objects (RFC 0009), in
//! `causal.rs`: `space.version` and `space.compare`.
//!
//! The call of NOC-315, slice 2, in `erasures.rs`: `erasures.list`
//! `{"space": id}`, the audit of the space's erasures (RFC 0009,
//! "Erasures").
//!
//! The calls of NOC-406, erasing a person (RFC 0009, "The Rust SDK",
//! "Erasing a person"), in `erase.rs`: `erasureRequest` `{"space": id,
//! "collection": text, "id": id}` answers the request's text;
//! `account.signOff` `{"request": text}` answers `{"signOffs": text,
//! "notSigned": [id]}`; `erase` `{"request": text, "signOffs": text}`
//! answers `{"shreds": [{"space": id, "shred": id, "provisional": bool}],
//! "skipped": [{"space": id, "reason": text}], "notice": notice}`. In
//! `erasures.rs`: `erasures.takeBack` `{"space": id, "shred": id}` answers
//! the notice `takenBack`.
//!
//! The calls of NOC-315, slice 3 (RFC 0006, "What the SDK reports"; RFC
//! 0009, "Sync and status"), in `reports.rs`: `open` also answers
//! `"durability"` and `"view"`; `durability` `{}` reads again whether the
//! browser keeps the copy persistent and answers the durability; `view`
//! `{}` answers the view's report. A `durability` or `view` event follows
//! each change.
//!
//! The calls of NOC-316, slice 1 (RFC 0009, "Accounts and devices"), in
//! `account.rs`: `open` also takes `"pairing": true` and `"recover":
//! words`; `account.recoveryCode` `{}` answers `{"words": [text],
//! "challenge": [n, n]}` or `null`; `account.confirmRecoveryCode`
//! `{"answers": [{"position": n, "word": text}]}` forgets the code when
//! both words match (NOC-502);
//! `account.recovered` `{}` answers a notice or `null`.
//!
//! For RFC 0015's `admission` option (NOC-469), `open` takes
//! `"admission": true`; the worker then sends `{"event": "admission",
//! "request": n, "identity": hex}` when the sync needs an admission, and
//! `admission.answer` `{"request": n, "admission": text | null}` answers
//! it (`asks.rs`).
//!
//! For a relay URL the app's function gives (NOC-496), `open` takes
//! `"relay": true`; the worker then sends `{"event": "relay", "request":
//! n}` before each connect, and `relay.answer` `{"request": n, "relay":
//! text | null}` answers it with the URL, or with null when the function
//! failed (`asks.rs`).
//!
//! `open` also answers `"richText"`: whether this core holds rich text,
//! which every build does, as build.rs sets the compiler cfg
//! `ncdb_rich_text` (NOC-640). `richText.read` reads a field for an agent's anchored edits, which
//! a write sends as `{"$edit": ...}` (`rich_text.rs`; NOC-464).
//!
//! The calls of NOC-316, slice 2, in `account.rs`: `account.pair` `{"kind":
//! "device" | "agent", "invitation": text}` answers `{"answer": text,
//! "added": [{"space": id, "notice": notice}], "askAdmins": [id]}`;
//! `account.completePairing` `{"answer": text}` answers `{"notices":
//! [notice], "identity": text, "origin": "paired"}`. `open` answers
//! `"identity"` and `"origin"` too, each `null` while the database waits
//! to be paired (`db.account.identity` and `.origin`; NOC-469, NOC-586).
//!
//! The call of NOC-316, slice 3, in `account.rs`: `account.removeMember`
//! `{"member": id, "recover": words}` answers `{"removed": [{"space": id,
//! "notice": notice}], "askAdmins": [id], "notice": notice}`.
//!
//! The call of NOC-862, in `account.rs`: `account.sign` `{"context": text,
//! "bytes": bytes}` answers the account signature's bytes.
//!
//! The call of NOC-582, in `account.rs`: `account.pairingFingerprint`
//! `{"invitation": text}` answers the invitation's fingerprint as text,
//! the member's own while it waits to be paired (Carsten, 2026-11-27,
//! NOC-583).
//!
//! The call of NOC-729, in `account.rs`: `account.pairingFingerprintWords`
//! `{"invitation": text}` answers the same fingerprint as its 32 words, an
//! array of texts (RFC 0019, "Where it shows"), as `invitation` answers
//! `"fingerprintWords"` beside `"fingerprint"`.
//!
//! The calls of NOC-994, in `fingerprint.rs`: `account.fingerprint` `{}`
//! answers `{"fingerprint": text, "fingerprintWords": [text; 32]}` for
//! this database's own account, or `null` while it waits to be paired;
//! `account.fingerprintWordsMatch` `{"words": [{"position": n, "word":
//! text}]}` answers whether each word matches at its position.
//!
//! Under the compiler cfg `ncdb_rich_text`, which every build sets
//! (NOC-640), the calls of the rich-text editor binding (RFC 0013, "An editor: the binding"; NOC-461),
//! in `rich_text.rs`: `richText.open` `{"space": id, "collection": text,
//! "id": id, "field": text}` leases a client id and answers `{"lease": n,
//! "client": n, "clock": n, "writable": bool, "state": bytes}`;
//! `richText.pull` `{"lease": n, "stateVector": bytes}` answers the Yjs
//! update a binding with that state vector lacks; `richText.write`
//! `{"lease": n, "update": bytes}` writes the update as one change and
//! answers `{"change": id}`; `richText.close` `{"lease": n}` gives the
//! client id back with its clock; `richText.replay` writes a page's outbox
//! (NOC-655). `richText.open` takes `"avoid": [n]` and `"client": n` to ask
//! for that client id while no writer holds it, and the other three take
//! `"client": n` beside `"lease"`: a handle whose binding holds another
//! client id takes nothing: a tab's new worker leases afresh, since the old
//! one gave every lease back (NOC-332, NOC-647). `close`
//! gives back every lease still open. A binding learns that a field may have changed from
//! the `folded` event of its collection. A read gives a rich-text field as
//! its Markdown, a text, or `null` while nothing was written to it; a
//! write of `{"$markdown": text}` to one writes a first document (RFC
//! 0013, "Reading" and "The first content").
//!
//! A sync status is `{"connection": "connected" | "connecting" |
//! "offline" | "paused" | "none", "unconfirmed": u64, "refused": u64,
//! "epochChanged": bool, "error": text | null}`.
//!
//! Events, which the worker sends unasked: `{"event": "folded", ..}`
//! after folds (see [`Events::take`]), `{"event": "sync", "status":
//! status}` whenever the sync status changed, and `{"event":
//! "spaceStatus", "space": id, "status": status}` whenever the status of
//! a space `space.status` asked for changed, and `{"event": "spaces",
//! "spaces": list}` whenever the list `spaces.follow` asked for changed.
//!
//! A value is text, an integer, a float, a boolean, an array,
//! `{"$add": [..]}` / `{"$remove": [..]}` for a set or a link list,
//! `{"space": id, "id": id}` for a reference, or `null`, which clears a
//! basic field, a link or a reference (`Value::clear`).

mod account;
mod ad_hoc;
mod asks;
mod causal;
mod delete;
mod erase;
mod erasures;
mod events;
mod find;
mod fingerprint;
mod members;
mod moves;
mod pairing;
// The databases of a native host, such as the Tauri plugin (RFC 0020).
#[cfg(not(target_arch = "wasm32"))]
mod native;
mod references;
mod reports;
// The editor binding's calls (NOC-461), built only with the compiler cfg
// `ncdb_rich_text`.
#[cfg(ncdb_rich_text)]
mod rich_text;
#[cfg(test)]
mod tests;
mod values;
mod write;

pub use events::Events;
use events::{space_list, space_status, sync_status};
#[cfg(not(target_arch = "wasm32"))]
pub use native::{Databases, VERSION};
use values::read;
use write::write;

use std::collections::BTreeMap;
use std::str::FromStr;
use std::sync::{Arc, Mutex};

pub use ncdb_core::cbor;
use ncdb_core::cbor::{Key, Value};

use crate::db::{Db, OpenOptions};
use crate::error::{Error, ErrorCode};
use crate::id::{ChangeId, ObjectId, SpaceId};
use crate::members::Role;
use crate::query::Cursor;

/// One session of the bridge, the worker's side of one page: at most one
/// open database, which a native host shares between sessions
/// ([`Databases`]).
pub struct Bridge {
    db: Option<Db>,
    /// This session's number, by which the database's asks reach it.
    session: u64,
    /// Where a native session opens its database (RFC 0020).
    #[cfg(not(target_arch = "wasm32"))]
    home: Option<native::Home>,
    /// The fold events of the open database.
    events: Option<Events>,
    /// The cursors of the pages `find` answered, by the handle the SDK
    /// holds: a cursor holds plaintext field values and never leaves the
    /// worker (RFC 0009, "Queries and indexes").
    cursors: BTreeMap<u64, Cursor>,
    next_cursor: u64,
    /// The rich-text bindings open in the worker (NOC-461).
    #[cfg(ncdb_rich_text)]
    rich_text: rich_text::Bindings,
}

/// Why a call failed: RFC 0009's code, a message and the fields the
/// error carries beside them (RFC 0009, "Errors").
pub(super) struct Failed(String, String, Fields);

/// The fields of an error beside its code and message, each only where
/// the error sets it: for `unknownAccount`, the account's fingerprint as
/// twelve blocks (Carsten, 2026-11-12, NOC-274); for a wrong typed
/// pairing word, its position and the tries left (Carsten, 2026-12-23,
/// NOC-1039); for `pairingExpired`, its reason (NOC-1035).
#[derive(Default)]
pub(super) struct Fields {
    fingerprint: Option<String>,
    position: Option<u8>,
    tries_left: Option<u8>,
    reason: Option<&'static str>,
}

impl Failed {
    /// A failure with RFC 0009's `code` and `message`, and no other field.
    pub(super) fn new(code: impl Into<String>, message: impl Into<String>) -> Failed {
        Failed(code.into(), message.into(), Fields::default())
    }
}

impl From<Error> for Failed {
    fn from(error: Error) -> Failed {
        let fields = Fields {
            fingerprint: error.fingerprint().map(ToString::to_string),
            position: error.position(),
            tries_left: error.tries_left(),
            reason: error.reason(),
        };
        Failed(code_name(error.code()), error.to_string(), fields)
    }
}

fn invalid(message: impl Into<String>) -> Failed {
    Failed::new("invalidValue", message)
}

/// RFC 0009's name of an error code: the variant's name in lower camel
/// case, as `NotFound` is `notFound`.
fn code_name(code: ErrorCode) -> String {
    lower_camel(&format!("{code:?}"))
}

/// A Rust variant's name in lower camel case, as `NotFound` is `notFound`.
fn lower_camel(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

impl Default for Bridge {
    fn default() -> Bridge {
        Bridge::new()
    }
}

/// A native session that ends without `close` ends as `close` ends it: a
/// page that reloads or a window that closes (RFC 0020, "A session per
/// page").
#[cfg(not(target_arch = "wasm32"))]
impl Drop for Bridge {
    fn drop(&mut self) {
        if self.home.is_some() {
            self.close();
        }
    }
}

impl Bridge {
    /// A bridge with no database open.
    pub fn new() -> Bridge {
        Bridge {
            db: None,
            session: 0,
            #[cfg(not(target_arch = "wasm32"))]
            home: None,
            events: None,
            cursors: BTreeMap::new(),
            next_cursor: 0,
            #[cfg(ncdb_rich_text)]
            rich_text: rich_text::Bindings::default(),
        }
    }

    /// Answers one request, given and answered as CBOR.
    pub async fn handle(&mut self, request: &[u8]) -> Vec<u8> {
        let Ok(mut request) = cbor::decode(request) else {
            return cbor::encode(&failure(0, "invalidValue", "the request is not CBOR"));
        };
        let id = match get(&request, "id") {
            Some(Value::Unsigned(id)) => *id,
            _ => 0,
        };
        // The call takes its arguments: a write frees each record's tree as
        // it reads it (NOC-422).
        let args = match &mut request {
            Value::Map(map) => map.remove(&Key::Text("args".into())),
            _ => None,
        };
        let answer = match (get(&request, "call"), args) {
            (Some(Value::Text(call)), Some(args)) if id > 0 => self.call(call, args).await,
            _ => Err(invalid(crate::texts::bridge::NOT_AREQUEST)),
        };
        cbor::encode(&match answer {
            Ok(value) => entries([("id", Value::Unsigned(id)), ("ok", value)]),
            Err(failed) => failure_of(id, &failed),
        })
    }

    /// The fold events of the open database; `None` before `open`.
    pub fn events(&self) -> Option<Events> {
        self.events.clone()
    }

    /// Closes the open database, as `close` does, and gives its OPFS
    /// handles back, before the worker ends (NOC-352): the next tab's
    /// worker can then open the database at once, even while the page of
    /// this one is frozen. Whether the handles are free: with the database
    /// still in use elsewhere, they are not, and they go with the worker.
    #[cfg(target_arch = "wasm32")]
    pub fn release(&mut self) -> bool {
        self.close();
        crate::browser::release()
    }

    async fn call(&mut self, call: &str, owned: Value) -> Result<Value, Failed> {
        let args = &owned;
        if call == "open" {
            return self.open(args).await;
        }
        if call == "deleteDatabase" {
            return delete::delete(self, args).await;
        }
        let Some(db) = self.db.clone() else {
            return Err(Failed::new("closed", "the database is not open"));
        };
        match call {
            "close" => {
                self.close();
                Ok(Value::Null)
            }
            "erasures.list" => erasures::list(&db, args).await,
            "erasures.takeBack" => erasures::take_back(&db, args).await,
            "erasureRequest" => erase::request(&db, args).await,
            "account.signOff" => erase::sign_off(&db, args).await,
            "erase" => erase::erase(&db, args).await,
            "spaces.createAdHoc" => ad_hoc::create(&db, args).await,
            "space.sourceOf" => ad_hoc::source_of(&db, args).await,
            "space.copyOf" => ad_hoc::copy_of(&db, args).await,
            "references.throughTraces" => references::through_traces(&db, args).await,
            "references.follow" => references::follow(&db, args).await,
            name if name.starts_with("space.move") => moves::call(&db, name, args).await,
            "space.version" => causal::version(&db, args).await,
            "space.compare" => causal::compare(&db, args).await,
            "account.recoveryCode" => account::recovery_code(&db).await,
            "account.confirmRecoveryCode" => account::confirm_recovery_code(&db, args).await,
            "account.recovered" => account::recovered(&db).await,
            "account.pair" => account::pair(&db, args).await,
            "account.pairingFingerprint" => account::pairing_fingerprint(args),
            "account.pairingFingerprintWords" => account::pairing_fingerprint_words(args),
            "account.completePairing" => account::complete_pairing(&db, args).await,
            "account.removeMember" => account::remove_member(&db, args).await,
            "account.sign" => account::sign(&db, args),
            "account.fingerprint" => Ok(fingerprint::fingerprint(&db)),
            "account.fingerprintWordsMatch" => fingerprint::fingerprint_words_match(&db, args),
            name if pairing::CALLS.contains(&name) => match &self.events {
                Some(events) => pairing::call(&db, &events.pairing, name, args),
                None => Ok(Value::Null),
            },
            "admission.answer" => match &self.events {
                Some(events) => events.asks.answer(
                    self.session,
                    args,
                    "admission",
                    crate::texts::bridge::ADMISSION_ANSWER_TAKES_AREQUEST,
                ),
                None => Ok(Value::Null),
            },
            "relay.answer" => match &self.events {
                Some(events) => events.asks.answer(
                    self.session,
                    args,
                    "relay",
                    crate::texts::bridge::RELAY_ANSWER_TAKES_AREQUEST,
                ),
                None => Ok(Value::Null),
            },
            "durability" => {
                db.refresh_storage().await;
                Ok(reports::durability(&db.durability()))
            }
            "view" => Ok(reports::view(&db.view().current())),
            "find" => self.find(&db, args).await,
            "invitation" => members::invitation(&db).await,
            "members.add" => members::add(&db, args).await,
            "members.list" => members::list(&db, args).await,
            "members.remove" => members::remove(&db, args).await,
            "members.setRole" => members::set_role(&db, args).await,
            "sync.pause" => {
                db.sync().pause().await;
                Ok(Value::Null)
            }
            "sync.resume" => {
                db.sync().resume().await;
                Ok(Value::Null)
            }
            // The page's `online`, or the page becoming visible again
            // (NOC-757).
            "sync.networkReturned" => {
                db.sync().network_returned();
                Ok(Value::Null)
            }
            "space.status" => {
                let space = db.spaces().get(space_id(args)?).await?;
                let (status, watch) = space.status().watch();
                if let Some(events) = &self.events {
                    events.spaces().insert(space.id(), watch);
                }
                Ok(space_status(&status))
            }
            "sync.isConfirmed" => {
                let change = ChangeId::from_str(text(args, "change")?)
                    .map_err(|_| invalid(crate::texts::bridge::NOT_ACHANGE_ID))?;
                Ok(Value::Bool(db.sync().is_confirmed(change)))
            }
            "spaces.create" => Ok(Value::Text(db.spaces().create().await?.id().to_string())),
            "spaces.get" => {
                let space = db.spaces().get(space_id(args)?).await?;
                Ok(Value::Text(space.id().to_string()))
            }
            "spaces.list" => Ok(space_list(&db.spaces().list().await?)),
            "spaces.follow" => {
                let (list, watch) = db.spaces().watch();
                if let Some(events) = &self.events {
                    *events.list.lock().unwrap_or_else(|p| p.into_inner()) = Some(watch);
                }
                Ok(space_list(&list))
            }
            "space.leave" => {
                let space = db.spaces().get(space_id(args)?).await?;
                Ok(entries([(
                    "notice",
                    members::notice_of(space.leave().await?),
                )]))
            }
            "write" => write(&db, owned).await,
            #[cfg(ncdb_rich_text)]
            "richText.open" => self.rich_text.open(&db, args),
            #[cfg(ncdb_rich_text)]
            "richText.pull" => self.rich_text.pull(&db, args),
            #[cfg(ncdb_rich_text)]
            "richText.write" => self.rich_text.write(&db, args).await,
            #[cfg(ncdb_rich_text)]
            "richText.close" => self.rich_text.close(&db, args),
            #[cfg(ncdb_rich_text)]
            "richText.replay" => self.rich_text.replay(&db, args).await,
            #[cfg(ncdb_rich_text)]
            "richText.read" => rich_text::read(&db, args).await,
            "get" => {
                let space = db.spaces().get(space_id(args)?).await?;
                let collection = text(args, "collection")?;
                let object = space.get(collection, object_id(args, "id")?).await?;
                Ok(object.map_or(Value::Null, |object| read(&object)))
            }
            other => Err(invalid(crate::texts::bridge::no_such_call(other))),
        }
    }

    /// Drops the open database, its events and its cursors.
    fn close(&mut self) {
        #[cfg(ncdb_rich_text)]
        if let Some(db) = &self.db {
            self.rich_text.close_all(db);
        }
        self.db = None;
        if let Some(events) = self.events.take() {
            events.feed.close();
        }
        self.cursors.clear();
        #[cfg(not(target_arch = "wasm32"))]
        native::leave(self);
    }

    async fn open(&mut self, args: &Value) -> Result<Value, Failed> {
        if self.db.is_some() {
            return Err(invalid(crate::texts::bridge::OPEN_ALREADY));
        }
        #[cfg(not(target_arch = "wasm32"))]
        let (db, asks) = match self.home {
            Some(_) => native::open(self, args).await?,
            None => self.open_alone(args).await?,
        };
        #[cfg(target_arch = "wasm32")]
        let (db, asks) = self.open_alone(args).await?;
        Ok(self.adopt(db, asks))
    }

    /// Takes `db` as this session's open database, with its events: what
    /// `open` answers.
    fn adopt(&mut self, db: Db, asks: asks::Asks) -> Value {
        let (status, sync) = db.sync().watch();
        let (durability, durability_watch) = db.durability_watch();
        let (view, view_watch) = db.view().watch();
        self.events = Some(Events {
            feed: db.folds(),
            sync: Arc::new(Mutex::new(sync)),
            spaces: Arc::new(Mutex::new(BTreeMap::new())),
            list: Arc::new(Mutex::new(None)),
            durability: Arc::new(Mutex::new(durability_watch)),
            view: Arc::new(Mutex::new(view_watch)),
            asks,
            session: self.session,
            pairing: pairing::Pairing::default(),
        });
        let (identity, origin) = (account::identity(&db), account::origin(&db));
        ncdb_core::open_marks::mark("bridge.open");
        self.db = Some(db);
        entries([
            ("identity", identity),
            ("origin", origin),
            ("sync", sync_status(&status)),
            ("durability", reports::durability(&durability)),
            ("view", reports::view(&view)),
            // A core holds rich text under the cfg `ncdb_rich_text`, which
            // every build sets (NOC-640); a core without it would answer
            // `space.richText` with `notSupported` (NOC-538, Q5).
            ("richText", Value::Bool(cfg!(ncdb_rich_text))),
        ])
    }

    /// Opens a database of this session alone: in memory, or in the
    /// browser at a name on OPFS.
    async fn open_alone(&mut self, args: &Value) -> Result<(Db, asks::Asks), Failed> {
        let mut options = OpenOptions::new(text(args, "lock")?);
        match (get(args, "inMemory"), get(args, "name")) {
            (Some(Value::Bool(true)), None) => options = options.in_memory(),
            #[cfg(target_arch = "wasm32")]
            (None | Some(Value::Bool(false)), Some(Value::Text(name))) => {
                options = options.browser(name)
            }
            _ => {
                return Err(invalid(crate::texts::bridge::OPEN_TAKES_IN_MEMORY_OR_NAME));
            }
        }
        let asks = asks::Asks::default();
        // A page opens every database the bridge opens (NOC-757).
        options.page = true;
        match get(args, "relay") {
            Some(Value::Text(relay)) => options = options.relay(relay),
            Some(Value::Bool(true)) => {
                options.relay = Some(crate::relay::Relay::given(asks.relay()));
                asks.hold(self.session, asks::RELAY);
            }
            _ => {}
        }
        if let Some(Value::Bool(true)) = get(args, "pairing") {
            options = options.pairing();
        }
        if let Some(Value::Text(words)) = get(args, "recover") {
            options = options.recover(words);
        }
        if let Some(Value::Bool(true)) = get(args, "admission") {
            options.admission = Some(asks.fetch());
            asks.hold(self.session, asks::ADMISSION);
        }
        Ok((Db::open(options).await?, asks))
    }
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::Reader => "reader",
        Role::Writer => "writer",
        Role::Admin => "admin",
    }
}

fn get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Map(map) => map.get(&Key::Text(key.into())),
        _ => None,
    }
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str, Failed> {
    match get(value, key) {
        Some(Value::Text(text)) => Ok(text),
        _ => Err(invalid(crate::texts::bridge::argument_is_text(key))),
    }
}

fn space_id(args: &Value) -> Result<SpaceId, Failed> {
    SpaceId::from_str(text(args, "space")?)
        .map_err(|_| invalid(crate::texts::bridge::NOT_ASPACE_ID))
}

fn object_id(args: &Value, key: &str) -> Result<ObjectId, Failed> {
    ObjectId::from_str(text(args, key)?)
        .map_err(|_| invalid(crate::texts::bridge::NOT_AN_OBJECT_ID))
}

/// A fingerprint's 32 words as an array of texts (RFC 0019, NOC-729).
fn words(fingerprint: &crate::members::Fingerprint) -> Value {
    Value::Array(
        fingerprint
            .words()
            .iter()
            .map(|word| Value::Text((*word).into()))
            .collect(),
    )
}

fn entries<'a>(pairs: impl IntoIterator<Item = (&'a str, Value)>) -> Value {
    Value::Map(
        pairs
            .into_iter()
            .map(|(key, value)| (Key::Text(key.into()), value))
            .collect(),
    )
}

/// An error answer to the request `id`.
fn failure(id: u64, code: &str, message: &str) -> Value {
    failure_of(id, &Failed::new(code, message))
}

/// The answer to request `id` that failed with `failed`.
pub(super) fn failure_of(id: u64, failed: &Failed) -> Value {
    entries([("id", Value::Unsigned(id)), ("error", error_of(failed))])
}

/// The map an answer or event gives for `failed`: `code`, `message`, and
/// each field the error sets.
pub(super) fn error_of(failed: &Failed) -> Value {
    let Failed(code, message, fields) = failed;
    let mut error = vec![
        ("code", Value::Text(code.clone())),
        ("message", Value::Text(message.clone())),
    ];
    if let Some(fingerprint) = &fields.fingerprint {
        error.push(("fingerprint", Value::Text(fingerprint.clone())));
    }
    if let Some(position) = fields.position {
        error.push(("position", Value::Unsigned(position.into())));
    }
    if let Some(tries_left) = fields.tries_left {
        error.push(("triesLeft", Value::Unsigned(tries_left.into())));
    }
    if let Some(reason) = fields.reason {
        error.push(("reason", Value::Text(reason.into())));
    }
    entries(error)
}
