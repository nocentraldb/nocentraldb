//! The local view on SQLite (RFC 0006,
//! `docs/rfc/0006-local-view.md`): one database per member, holding the
//! member's log (RFC 0002, "The log on disk") and the view folded from it.
//!
//! A received change is appended to the log, taken through the checks of
//! RFC 0002 by [`Log::receive`], and folded into the tables of
//! its collections, in one SQLite transaction ([`View::receive`]): after a
//! crash a change is in both the log and the view or in neither. The view
//! keeps each space's [`Log`] in memory too, read back from the `log` table
//! when it opens, so the steps of [`crate::receive`] run unchanged. Each
//! log releases a sealed change's bytes once the `log` table holds its
//! frame, and reads it back from there when a pass needs it (NOC-452).
//!
//! The same code runs natively and on wasm32 (RFC 0006, "The same fold
//! code on every target"): only the SQLite under `rusqlite` differs.

mod accounts;
mod ad_hoc;
mod batch;
#[cfg(target_arch = "wasm32")]
pub mod browser;
mod changes_elsewhere;
mod clear;
mod columns;
mod derive;
mod file_references;
pub use file_references::ReferencedFile;
mod fold;
mod fold_field;
mod fold_statements;
mod from_lock;
mod joined;
mod kept;
mod known;
mod lift;
mod log_table;
mod logs;
pub use log_table::StoredFrames;
mod migrate;
pub mod model;
mod on_disk;
mod origin;
mod pairing_challenges;
mod pairing_spaces;
mod pending_links;
mod pending_moves;
mod person_key_records;
mod person_keys;
mod plugin;
mod query;
mod read;
mod rebuild;
mod receive_changes;
mod refold;
mod relay;
mod relay_elsewhere;
#[cfg(ncdb_rich_text)]
mod rich_text_fold;
#[cfg(ncdb_rich_text)]
mod rich_text_lease;
mod schema;
mod shreds_held;
mod stored_files;
pub use pairing_challenges::{AnsweredPairing, PairingChallengeRecord};
pub use pairing_spaces::PairingSpace;
pub use stored_files::StoredFileRecord;
mod state;
mod stored_lock;
mod through;
mod trace;
mod upgrade;
mod write;

use crate::plugins::Registry;
use crate::texts;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

use rusqlite::Connection;

use crate::change::Change;
use crate::checks::SealChecks;
use crate::ids::{ObjectId, SpaceId};
use crate::keys::PersonKey;
use crate::log::{Appended, Log};
use crate::model_lock::{ModelLock, Refusal};
use crate::receive::{Checks, ReceiveError};

pub use ad_hoc::AdHocCopy;
#[doc(hidden)]
pub use fold_statements::FoldWork;
pub use model::{
    Direction, Field, FieldState, Index, Invalid, Model, PluginField, RESERVED, Reserved, Scope,
    reserved_name,
};
pub use on_disk::{RelayState, relay_state_at};
pub use origin::Origin;
pub use pending_moves::PendingMove;
pub use person_key_records::PersonKeyRecord;
pub use query::{Cursor, Page, QueryError};
pub use read::Row;
pub use rebuild::RebuildProgress;
#[cfg(ncdb_rich_text)]
pub use rich_text_lease::Lease;

/// A member's local view: its database, its model and the log of each of
/// its spaces.
pub struct View {
    conn: Connection,
    /// The model the view's tables were folded by, which reads and new
    /// changes use; during a rebuild, the old one.
    model: Model,
    logs: BTreeMap<SpaceId, Log>,
    /// A full rebuild under way (RFC 0006, "How").
    rebuild: Option<rebuild::Rebuild>,
    /// The person keys each space's personal fields open with, in memory
    /// only (RFC 0009, "Personal fields").
    person_keys: BTreeMap<SpaceId, fold::PersonKeys>,
    /// What the committed folds touched since [`View::take_touched`] last
    /// handed it out, per space: `(collection, object)` (RFC 0006,
    /// "Folding", step 6).
    touched: BTreeMap<SpaceId, BTreeSet<(String, ObjectId)>>,
    /// What the folds of the last call that received changes did.
    fold_work: FoldWork,
    /// The rich-text fields kept decoded between folds (NOC-646).
    kept: kept::Kept,
    /// Where a push of each space starts reading, in memory only: the
    /// local position up to which the relay confirmed or refused every
    /// change of the space (NOC-819). A space missing here starts at 0.
    unconfirmed_after: BTreeMap<SpaceId, u64>,
    /// SQLite's data version when the view last read the relay's answers
    /// that other connections to its file committed (NOC-913); none
    /// before the first read.
    answers_seen_at: Option<i64>,
    /// The relay epoch the view's relay positions belong to, as the view
    /// last read or kept it. When another connection keeps a new one, it
    /// forgot every position first (NOC-915).
    epoch_seen: Option<[u8; 16]>,
    /// SQLite's data version when the view last loaded or checked its
    /// logs against what other connections to its file committed
    /// (NOC-1080); none before the first look.
    changes_seen_at: Option<i64>,
    /// How often the view loaded its logs again for another connection's
    /// commits.
    reloads: u64,
}

impl fmt::Debug for View {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("View")
            .field("spaces", &self.logs.len())
            .finish()
    }
}

/// Why the view could not be opened, or a change not received.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// SQLite failed.
    Sqlite(rusqlite::Error),
    /// The change was not appended.
    Receive(ReceiveError),
    /// The database holds a view of another format version, which a
    /// rebuild would replace (a later ticket).
    Format {
        /// The version the database holds.
        found: u64,
    },
    /// The database holds a view folded by another model, which this call
    /// cannot fold again: [`View::open`] has no checks to fold with, or
    /// the database holds no lock to check the new one against.
    Model,
    /// The lock is not a successor of the lock the database was last
    /// opened with, nor that lock one of it (RFC 0005, "Two checks: at
    /// build and on the device"): each refused change.
    Refused(Vec<Refusal>),
    /// The model cannot be folded into a view.
    Invalid(Invalid),
    /// The database holds something this core did not write.
    Corrupt(&'static str),
    /// A lookup was refused.
    Query(QueryError),
    /// The lookup of this declared index, `<collection>.<index>`, would
    /// not run through it, or
    /// would sort in a temporary B-tree (RFC 0006, "The check").
    Plan(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Sqlite(error) => f.write_str(&texts::view_sqlite(error)),
            Error::Receive(error) => error.fmt(f),
            Error::Format { found } => f.write_str(&texts::view_format(found, View::FORMAT)),
            Error::Model => f.write_str(texts::VIEW_MODEL),
            Error::Refused(refused) => {
                f.write_str(texts::VIEW_REFUSED)?;
                for line in refused.iter().flat_map(Refusal::lines) {
                    write!(f, "\n  {line}")?;
                }
                Ok(())
            }
            Error::Invalid(invalid) => f.write_str(&texts::view_invalid(invalid)),
            Error::Corrupt(what) => f.write_str(&texts::view_corrupt(what)),
            Error::Query(error) => f.write_str(&texts::view_query(error)),
            Error::Plan(index) => f.write_str(&texts::view_plan(index)),
        }
    }
}

impl std::error::Error for Error {}

impl Error {
    /// Whether SQLite failed because the disk or the quota is full: the one
    /// failure that freeing space can mend.
    pub fn is_full(&self) -> bool {
        matches!(
            self,
            Error::Sqlite(rusqlite::Error::SqliteFailure(error, _))
                if error.code == rusqlite::ErrorCode::DiskFull
        )
    }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Error {
        Error::Sqlite(error)
    }
}

impl View {
    /// The version of the view's layout. A core that lays out the view
    /// differently writes another version.
    pub const FORMAT: u64 = 2;

    /// Opens the view in the database file at `path`, creating it when it
    /// does not exist: WAL mode, `synchronous = FULL` and `secure_delete`
    /// on (RFC 0006, "Desktop and mobile" and "What the view stores in
    /// plaintext"). The view folds by the model of
    /// `lock`, the member's `model.lock.json` (RFC 0005), which is checked
    /// against the lock the database was last opened with (RFC 0005, "Two
    /// checks: at build and on the device"):
    /// a lock that is not a successor of it, nor it a successor of the
    /// lock, is [`Error::Refused`], and nothing is written. A change the
    /// check accepts that changes the view's model is [`Error::Model`]
    /// here, since folding the log again needs the member's checks: see
    /// [`View::open_with`].
    pub fn open(path: &Path, lock: &ModelLock) -> Result<View, Error> {
        View::with(
            Connection::open(path)?,
            lock,
            &Registry::default(),
            None::<fn(SpaceId) -> SealChecks>,
        )
    }

    /// Opens the view as [`View::open`] does, and when the lock check
    /// accepts a change of the view's model, brings the view to the new
    /// model with the checks `checks` gives for each space (RFC 0006,
    /// "Rebuilding the view"). An additive change migrates the view in
    /// place. A full rebuild starts in the background when the model the
    /// view was folded by is known: the view then keeps serving by it, and
    /// [`View::rebuild_step`] runs the rebuild. Otherwise the whole log is
    /// folded again before it returns. If anything fails, the database
    /// stays as it was.
    pub fn open_with<C: Checks + Send + 'static>(
        path: &Path,
        lock: &ModelLock,
        checks: impl FnMut(SpaceId) -> C + Send + 'static,
    ) -> Result<View, Error> {
        View::open_with_plugins(path, lock, &Registry::default(), checks)
    }

    /// Opens the view as [`View::open_with`] does, with the plugin field
    /// types `registry` holds (RFC 0011): the lock's plugin fields get
    /// their code before the view folds anything, and one whose type and
    /// rule the registry does not hold parks as an unknown type.
    pub fn open_with_plugins<C: Checks + Send + 'static>(
        path: &Path,
        lock: &ModelLock,
        registry: &Registry,
        checks: impl FnMut(SpaceId) -> C + Send + 'static,
    ) -> Result<View, Error> {
        View::with(Connection::open(path)?, lock, registry, Some(checks))
    }

    /// Opens a view in a new database in memory, which nothing keeps.
    pub fn open_in_memory(lock: &ModelLock) -> Result<View, Error> {
        View::open_in_memory_with_plugins(lock, &Registry::default())
    }

    /// Opens a view in memory, as [`View::open_in_memory`] does, with the
    /// plugin field types `registry` holds.
    pub fn open_in_memory_with_plugins(
        lock: &ModelLock,
        registry: &Registry,
    ) -> Result<View, Error> {
        View::with(
            Connection::open_in_memory()?,
            lock,
            registry,
            None::<fn(SpaceId) -> SealChecks>,
        )
    }

    fn with<C: Checks + Send + 'static>(
        conn: Connection,
        lock: &ModelLock,
        registry: &Registry,
        checks: Option<impl FnMut(SpaceId) -> C + Send + 'static>,
    ) -> Result<View, Error> {
        let model = Model::from_lock_with(lock, registry).map_err(Error::Invalid)?;
        write::prepare(&conn)?;
        let tx = write::begin_open(&conn)?;
        crate::open_marks::mark("view.pragmas");
        // A rebuild cut off by a close starts again (NOC-227).
        schema::drop_staging(&tx)?;
        let mut serving = model;
        let mut rebuild = None;
        let mut checks = checks;
        let fit = schema::open(&tx, &serving, lock, registry)?;
        crate::open_marks::mark("view.schema");
        match fit {
            schema::Fit::Current => {}
            schema::Fit::Migrate(additions) => {
                let logs = log_table::load(&tx)?;
                migrate::run(&tx, &serving, &additions, logs, checks.as_mut())?;
            }
            schema::Fit::Refold(Some(old)) if checks.is_some() => {
                let mut checks = checks.take().expect("checked above");
                let factory: rebuild::Factory = Box::new(move |space| Box::new(checks(space)));
                rebuild = Some(rebuild::Rebuild::start(&tx, serving, factory)?);
                serving = *old;
            }
            schema::Fit::Refold(_) => {
                let checks = checks.as_mut().ok_or(Error::Model)?;
                refold::run(&tx, &serving, &log_table::load(&tx)?, checks)?;
            }
        }
        // A rebuild folds every change afresh; the tables that serve until
        // it ends wait for a later open. Each pass reads the log only when
        // it has work, so that an open with nothing to upgrade or lift
        // reads it once, below (NOC-693).
        if rebuild.is_none() {
            upgrade::run(&tx, &serving, || log_table::load(&tx), checks.as_mut())?;
            crate::open_marks::mark("view.upgrade");
            lift::run(&tx, &serving, || log_table::load(&tx), checks.as_mut())?;
            crate::open_marks::mark("view.lift");
            known::run(&tx, &serving, || log_table::load(&tx), checks.as_mut())?;
            crate::open_marks::mark("view.known");
        }
        // What a core that does not know `file_references` folded.
        file_references::catch_up(&tx, &serving)?;
        query::check(&tx, &serving.indexes)?;
        crate::open_marks::mark("view.check");
        let logs = log_table::load(&tx)?;
        // Read under the open's write lock: no other connection commits
        // between the logs just loaded and this mark (NOC-1080).
        let seen: i64 = tx.query_row("PRAGMA data_version", [], |row| row.get(0))?;
        crate::open_marks::mark("view.load");
        tx.commit()?;
        crate::open_marks::mark("view.commit");
        let mut view = View {
            conn,
            model: serving,
            logs,
            rebuild,
            person_keys: BTreeMap::new(),
            touched: BTreeMap::new(),
            fold_work: FoldWork::default(),
            kept: kept::Kept::default(),
            unconfirmed_after: BTreeMap::new(),
            answers_seen_at: None,
            epoch_seen: None,
            changes_seen_at: Some(seen),
            reloads: 0,
        };
        // An epoch the view cannot read is a corrupt file that the sync
        // reports when it reads the epoch; the view opens all the same.
        view.epoch_seen = view.relay_epoch().ok().flatten();
        Ok(view)
    }

    /// The model the view folds by: during a rebuild, the one its tables
    /// were folded by, until the rebuild swaps in the new ones.
    pub fn model(&self) -> &Model {
        &self.model
    }

    /// The model an app reads and queries the view by: the model the view
    /// folds by, and during a rebuild that of the tables that serve until
    /// the swap, as far as the model the view was opened with names it
    /// (`Model::named_by`; NOC-719).
    pub fn read_model(&self) -> Model {
        match &self.rebuild {
            Some(rebuild) => self.model.named_by(rebuild.model()),
            None => self.model.clone(),
        }
    }

    /// How far a rebuild is, or `None` when none runs.
    pub fn rebuild_progress(&self) -> Option<RebuildProgress> {
        Some(self.rebuild.as_ref()?.progress(&self.logs))
    }

    /// Folds up to `frames` more frames of the log into a rebuild's staging
    /// tables, in a transaction of their own, and says how far it is then.
    /// When the rebuild has reached the end of every space's log, the same
    /// transaction swaps the new tables in; the view then folds by the new
    /// model, and this gives `None`, as it does when no rebuild runs.
    pub fn rebuild_step(&mut self, frames: usize) -> Result<Option<RebuildProgress>, Error> {
        if self.rebuild.is_none() {
            return Ok(None);
        }
        // Alone, the step is a batch of its own: it folds and swaps in what
        // the file holds, with the changes another connection committed
        // before it, and the view takes the new tables only once they are
        // committed (NOC-1080).
        let opened = self.begin_batch()?;
        let step = self.rebuild_step_in_batch(frames);
        let step = match step {
            Ok(progress) if opened => self.end_batch().map(|()| progress),
            step => {
                if opened {
                    self.roll_back_batch()?;
                }
                step
            }
        };
        match step {
            Ok(Some(progress)) => Ok(Some(progress)),
            Ok(None) => {
                let rebuild = self.rebuild.take().expect("a rebuild runs");
                self.model = rebuild.into_model();
                self.logs = log_table::load(&self.conn)?;
                Ok(None)
            }
            Err(error) => {
                // What the step folded rolled back; the rebuild starts again.
                let rebuild = self.rebuild.as_mut().expect("a rebuild runs");
                rebuild.restart(&self.conn)?;
                Err(error)
            }
        }
    }

    /// One step of [`View::rebuild_step`], in a savepoint of the batch:
    /// `None` when it swapped the new tables in.
    fn rebuild_step_in_batch(&mut self, frames: usize) -> Result<Option<RebuildProgress>, Error> {
        let rebuild = self.rebuild.as_mut().expect("a rebuild runs");
        // The swap replaces the tables the kept fields were read from.
        self.kept.clear();
        let tx = write::begin(&mut self.conn)?;
        rebuild.fold(&tx, &self.logs, frames)?;
        let progress = rebuild.progress(&self.logs);
        if progress.folded < progress.total {
            tx.commit()?;
            return Ok(Some(progress));
        }
        rebuild.swap(&tx)?;
        // The new tables were folded without keys.
        for (space, keys) in &self.person_keys {
            fold::open_personal(&tx, rebuild.model(), *space, keys)?;
            derive::fill_resolved_in(&tx, rebuild.model(), *space)?;
        }
        tx.commit()?;
        Ok(None)
    }

    /// Gives the view the person keys of `space` its personal fields open
    /// with, replacing those it had, and opens or empties every personal
    /// field of the space at once (RFC 0006, "What the view stores in
    /// plaintext"; RFC 0009, "How a personal field reads"). The caller
    /// gives the keys it holds of persons that are not erased: a field
    /// whose key is left out reads as unset, so leaving out the key of an
    /// erased person, provisionally or for good, erases its fields from
    /// the view. The keys stay in memory, never in the database.
    pub fn set_person_keys(
        &mut self,
        space: SpaceId,
        keys: BTreeMap<[u8; 16], PersonKey>,
    ) -> Result<(), Error> {
        // A field's keys change: what the view keeps of fields goes.
        self.kept.clear();
        let tx = write::begin(&mut self.conn)?;
        fold::open_personal(&tx, &self.model, space, &keys)?;
        derive::fill_resolved_in(&tx, &self.model, space)?;
        tx.commit()?;
        if keys.is_empty() {
            self.person_keys.remove(&space);
        } else {
            self.person_keys.insert(space, keys);
        }
        Ok(())
    }

    /// Gives the view one more person key of `space`, one the member has
    /// just drawn (NOC-424). Nothing the view holds is sealed under a key
    /// drawn this moment, so unlike [`View::set_person_keys`] it opens no
    /// field again; a value folded after it opens with it. The key stays in
    /// memory, never in the database.
    pub fn add_person_key(
        &mut self,
        space: SpaceId,
        id: [u8; 16],
        key: PersonKey,
    ) -> Result<(), Error> {
        self.person_keys.entry(space).or_default().insert(id, key);
        Ok(())
    }

    /// Drops a person key of `space` from the keys the view opens personal
    /// fields with, in memory only: another connection's fold erased what
    /// the key opened, in the tables both read (NOC-1080). A value folded
    /// after it no longer opens with it.
    pub fn drop_person_key(&mut self, space: SpaceId, id: [u8; 16]) {
        if let Some(keys) = self.person_keys.get_mut(&space) {
            keys.remove(&id);
        }
    }

    /// The ids of the person keys of `space` the view opens personal
    /// fields with, for the tests (NOC-1080).
    #[doc(hidden)]
    pub fn person_keys_opened(&self, space: SpaceId) -> BTreeSet<[u8; 16]> {
        self.person_keys
            .get(&space)
            .map(|keys| keys.keys().copied().collect())
            .unwrap_or_default()
    }

    /// Keeps what a committed fold of `space` touched.
    fn add_touched(&mut self, space: SpaceId, touched: BTreeSet<(String, ObjectId)>) {
        if !touched.is_empty() {
            self.touched.entry(space).or_default().extend(touched);
        }
    }

    /// What the folds of the last call that received changes did to the
    /// view's tables, for the cost tests (NOC-542).
    #[doc(hidden)]
    pub fn fold_work(&self) -> FoldWork {
        self.fold_work
    }

    /// What the committed folds of `space` touched since the last call:
    /// the `(collection, object id)` of each object a fold wrote or
    /// cleared, in order, each once, by the view's name of its collection
    /// (RFC 0006, "Folding", step 6). Names objects, never values. A fold
    /// that rolled back touched nothing.
    pub fn take_touched(&mut self, space: SpaceId) -> Vec<(String, ObjectId)> {
        self.touched
            .remove(&space)
            .map(|touched| touched.into_iter().collect())
            .unwrap_or_default()
    }

    /// The spaces whose committed folds touched something not taken yet:
    /// a fold in one space touches rows of another when Derive fills their
    /// columns through a reference (RFC 0018, "Subscriptions").
    pub fn touched_spaces(&self) -> Vec<SpaceId> {
        self.touched.keys().copied().collect()
    }
}
