//! Opening a member's database (RFC 0009, "Open and close"), and what a
//! database holds while it is open: the local view, the member's keys and
//! each space it writes into.
//!
//! A database lives in a directory the app names with
//! [`OpenOptions::path`], or in memory with [`OpenOptions::in_memory`].
//! Its keys live with it in memory, or in the key file the app names with
//! [`OpenOptions::key_file`] (`crate::keys`). Reopening a database
//! rebuilds what it keeps of each space from the space's log. A database
//! opened with a relay syncs with it; see `crate::sync`.
//!
//! **What this does not do yet.** The account key that signs the member's
//! certificate is drawn per database, until the accounts RFC designs
//! accounts (RFC 0003, "The account key", **Until RFC 0010 is built.**).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) use crate::lock::lock;
use ncdb_core::change::WriterModel;
use ncdb_core::checks::SealChecks;
use ncdb_core::clock::Clock;
use ncdb_core::ids::SpaceId as CoreSpaceId;
use ncdb_core::keys::{MemberKey, PersonKey};
use ncdb_core::log::State;
use ncdb_core::membership::MemberKind;
use ncdb_core::model_lock::ModelLock;
use ncdb_core::plugins::Registry;
use ncdb_core::view::{Model, View};

use crate::durability::Storage;
use crate::error::{Error, ErrorCode, storage};
use crate::handle::{Open, Shared};
use crate::keys::{self, Keys, SecretStore, Secrets};
use crate::space::Spaces;
use crate::subscribe::Watcher;
use crate::sync;
use crate::sync::SyncState;

pub use crate::options::OpenOptions;
use crate::options::Place;

/// One member's copy of all its spaces on this device.
#[derive(Clone)]
pub struct Db {
    pub(crate) inner: Shared,
}

impl std::fmt::Debug for Db {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Db").finish_non_exhaustive()
    }
}

/// What an open database holds.
pub(crate) struct Inner {
    pub(crate) view: View,
    /// The view's [`View::reloads`] when each space's state last followed
    /// its logs (`crate::elsewhere`; NOC-1080).
    pub(crate) reloads_followed: u64,
    /// Whether a write holds the write lock (`crate::elsewhere::writing`):
    /// syncing is woken once it committed.
    pub(crate) writing: bool,
    /// Whether a write asked to wake syncing before it committed.
    pub(crate) wake_after_commit: std::cell::Cell<bool>,
    /// The person keys the write that holds the write lock drew, by space:
    /// when it is not committed, the space holds them no longer.
    pub(crate) drawn: Vec<(CoreSpaceId, [u8; 16])>,
    pub(crate) model: Arc<Model>,
    pub(crate) model_id: [u8; 16],
    /// The lock the app opened the database with, as every change it seals
    /// names it in key 64 (RFC 0002, "The writer's model"). Not `model`'s
    /// id and version: while a rebuild runs, `model` is the one the
    /// serving tables were folded by, narrowed to the app's lock (NOC-779).
    pub(crate) writer: WriterModel,
    /// The node names each rich-text field's vocabulary declares in that
    /// lock (RFC 0013, "The first content"; NOC-903).
    pub(crate) vocabularies: Arc<crate::vocabulary::Vocabularies>,
    pub(crate) member: Secrets,
    /// What the database holds of its account: the account key, an
    /// agent's certificate, or nothing while it waits to be paired.
    pub(crate) account: keys::Account,
    /// The recovery code, until the person confirmed they stored it.
    pub(crate) code: Option<ncdb_core::recovery::RecoveryCode>,
    /// `AccountRecovered`, when this open recovered the account.
    pub(crate) recovered: Option<crate::members::Notice>,
    /// How the database came to its account, as the table `origin` keeps
    /// it (NOC-586); `None` while it waits to be paired.
    pub(crate) origin: Option<ncdb_core::view::Origin>,
    /// Where the key record lives, to keep it again when it changes.
    pub(crate) home: keys::Home,
    /// What the account certifies the member as: a device or an agent.
    pub(crate) kind: MemberKind,
    /// Where the copy is stored, for the durability report.
    pub(crate) storage: crate::durability::Storage,
    /// Each space the member created or was added to.
    pub(crate) spaces: BTreeMap<CoreSpaceId, SpaceState>,
    pub(crate) watchers: Vec<Watcher>,
    /// What the database keeps of its relay, when it syncs with one.
    pub(crate) sync: Option<SyncState>,
    /// The followers of the sync status.
    pub(crate) status: crate::sync::Notify,
    /// Whether the database joins an account another device created: it
    /// then creates no account space (`crate::account`).
    pub(crate) joins_account: bool,
    /// When `Account::remove_member` first refused each member with
    /// `AccountKeyNotTaken` on this open database (NOC-938).
    pub(crate) removals_refused: BTreeMap<[u8; 32], crate::sync::time::Instant>,
    /// The app's function that fetches an admission (RFC 0015).
    pub(crate) admission: Option<crate::admission::Fetch>,
    /// An agent's read versions of rich-text fields and its leases
    /// (RFC 0013, "An agent: anchored edits"; NOC-464).
    #[cfg(ncdb_rich_text)]
    pub(crate) agent: crate::rich_text_agent::Agent,
    /// The database's directory, held open until the database closes, so
    /// that no delete takes it meanwhile (NOC-531); `None` in memory and in
    /// a browser.
    #[allow(dead_code)]
    pub(crate) held: Option<crate::delete::Held>,
    /// The member's stored files (RFC 0022, "On a member"): in
    /// `<database file>-files` natively, in memory for a database in
    /// memory; `None` in a browser, until its store is built (NOC-853).
    pub(crate) files: Option<crate::stored_file::Store>,
    /// The files `add` sealed on this handle, the quota, and the loads of
    /// stored files and what waits for them (`crate::file_loads`).
    pub(crate) loads: crate::file_loads::Loads,
}

/// What the database keeps of one space besides its log: the checks,
/// which hold the space keys its envelopes gave the member, and the
/// member's clock in the space. The rest of what a write needs comes from
/// the log (`crate::next`).
pub(crate) struct SpaceState {
    pub(crate) checks: SealChecks,
    pub(crate) clock: Clock,
    /// The person keys of the space the member holds, by person-key id,
    /// each from a record whose signature, wrap and commitment held
    /// (`crate::sync::person_keys`). The device keeps their records, so a
    /// reopened database holds them again (NOC-547).
    pub(crate) person_keys: BTreeMap<[u8; 16], PersonKey>,
    /// Whether the relay's records of the space were fetched in the
    /// current connection. Read by the session.
    pub(crate) person_keys_fetched: bool,
    /// The account keys of the writers whose records failed their checks
    /// in the last fetch, though they signed them
    /// (`crate::sync::person_keys`). In memory only, as the person keys.
    pub(crate) bad_person_key_records: BTreeSet<[u8; 32]>,
    /// The ids of the person keys the view opens the space's personal
    /// fields with (`crate::personal::refresh`). In memory only.
    pub(crate) opened: BTreeSet<[u8; 16]>,
}

impl SpaceState {
    /// Drops every person key the space's state names as destroyed: a
    /// shred is final when accepted, and a provisional one once an accepted
    /// erasure decision finalizes it, so the member destroys its copy then
    /// (RFC 0008, "A shred is final when accepted"). A provisional shred
    /// alone keeps the key. A destroyed key is never held again, since its
    /// records are not accepted (`crate::sync::person_keys`).
    ///
    /// Gives the ids of the keys it dropped, whose kept records go with
    /// them ([`SpaceState::forget_shredded`]).
    pub(crate) fn drop_shredded(&mut self) -> Vec<[u8; 16]> {
        let resolved = self.checks.resolved();
        let destroyed: Vec<[u8; 16]> = self
            .person_keys
            .keys()
            .filter(|id| resolved.person_key(**id).is_some_and(|key| key.destroyed()))
            .copied()
            .collect();
        for id in &destroyed {
            self.person_keys.remove(id);
        }
        destroyed
    }

    /// Drops every person key the space's state names as destroyed, as
    /// [`SpaceState::drop_shredded`] does, and forgets the records of
    /// `space` the device kept of them (NOC-547).
    pub(crate) fn forget_shredded(
        &mut self,
        view: &mut View,
        space: CoreSpaceId,
    ) -> Result<(), ncdb_core::view::Error> {
        for id in self.drop_shredded() {
            view.forget_person_key_records(space, id)?;
        }
        Ok(())
    }

    /// A space the database holds no change of yet.
    pub(crate) fn new(space: CoreSpaceId, member: MemberKey) -> SpaceState {
        SpaceState {
            checks: SealChecks::new(space, member),
            clock: Clock::new(),
            person_keys: BTreeMap::new(),
            person_keys_fetched: false,
            bad_person_key_records: BTreeSet::new(),
            opened: BTreeSet::new(),
        }
    }

    /// A space whose log `view` holds, as a reopened database finds it:
    /// its checks learn every folded control change of the log, and with
    /// them the membership and the space keys the envelopes give the
    /// member, all at once, so the checks resolve them once (NOC-438). The
    /// clock observes the log on the next write (`crate::next`).
    pub(crate) fn from_log(view: &View, space: CoreSpaceId, member: MemberKey) -> SpaceState {
        let mut state = SpaceState::new(space, member);
        if let Some(log) = view.log(space) {
            let controls = log
                .controls()
                .filter(|(_, state)| matches!(state, Some(State::Folded { .. })))
                .map(|(change, _)| change);
            state.checks.add_controls(controls);
        }
        state
    }

    /// Reads the state again from the log of `space` after a store that
    /// failed in SQLite, so the checks hold what the log holds (NOC-813).
    /// The person keys held in memory stay, as their records do, and so do
    /// the writers whose records failed.
    pub(crate) fn read_again(&mut self, view: &View, space: CoreSpaceId, member: MemberKey) {
        let held = std::mem::take(&mut self.person_keys);
        let bad = std::mem::take(&mut self.bad_person_key_records);
        *self = SpaceState::from_log(view, space, member);
        self.person_keys = held;
        self.bad_person_key_records = bad;
    }
}

/// The name of the database's SQLite file in the directory of
/// [`OpenOptions::path`].
pub(crate) const DATABASE_FILE: &str = "nocentraldb.sqlite";

/// A browser database `Db::open` prepared; none exists natively.
#[cfg(target_arch = "wasm32")]
pub(crate) type Placed = crate::browser::Placed;
/// A browser database `Db::open` prepared; none exists natively.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) enum Placed {}

/// What gives the keystore a database at a path keeps its keys in: the
/// platform's, or a test's.
type Store<'a> = dyn Fn() -> Result<Box<dyn SecretStore>, keyring_core::Error> + 'a;

/// Opens the view and the keys of the database in `dir`, creating the
/// directory, the database and the keys on first open. The keys come from
/// the key file when the app names one, and from the keystore otherwise;
/// without a keystore, nothing is created.
fn open_at(
    dir: PathBuf,
    key_file: Option<PathBuf>,
    store: &Store<'_>,
    lock: &ModelLock,
    registry: &Registry,
    new: impl FnOnce() -> Keys,
) -> Result<(View, Keys, keys::Home, crate::delete::Held), Error> {
    let store = match key_file {
        Some(_) => None,
        None => Some(store().map_err(keys::store::unavailable)?),
    };
    // Held open until the database closes, so that no delete takes it
    // meanwhile (NOC-531).
    let held = crate::delete::create_and_hold(&dir)?;
    let file = dir.join(DATABASE_FILE);
    let existed = exists(&file)?;
    let (keys, home) = match (key_file, store) {
        (Some(key_file), _) => (
            keys::from_file(&key_file, existed, new)?,
            keys::Home::File(key_file),
        ),
        (None, Some(store)) => {
            let keys = keys::from_store(store.as_ref(), &dir, existed, new)?;
            let user = keys::store::user(&dir)?;
            let store = std::sync::Arc::from(store);
            (keys, keys::Home::Store { store, user })
        }
        (None, None) => unreachable!("a database without a key file has a keystore"),
    };
    // The view keeps the checks while a rebuild runs (NOC-156).
    let member = keys.member.clone();
    let checks = move |space| SealChecks::new(space, member.key());
    let view = View::open_with_plugins(&file, lock, registry, checks).map_err(view_error)?;
    Ok((view, keys, home, held))
}

/// Whether the database file exists.
fn exists(file: &Path) -> Result<bool, Error> {
    file.try_exists()
        .map_err(|error| keys::io(crate::texts::part::DATABASE_FILE_NOT_FOUND, &error))
}

/// A view that does not open: a lock it cannot fold, one that is not a
/// successor of the lock the database was last opened with (RFC 0005,
/// D11), naming each refused change, a declared index whose lookup would
/// not run through it (RFC 0006, "The check"), or a database that holds no
/// lock to check it against and was folded by another model, is
/// `ModelRefused`; any other failure a failure of storage.
fn view_error(error: ncdb_core::view::Error) -> Error {
    match error {
        ncdb_core::view::Error::Invalid(invalid) => Error::new(
            ErrorCode::ModelRefused,
            crate::texts::error::lock_invalid(invalid),
        ),
        error @ (ncdb_core::view::Error::Refused(_) | ncdb_core::view::Error::Plan(_)) => {
            Error::new(ErrorCode::ModelRefused, error.to_string())
        }
        ncdb_core::view::Error::Model => Error::new(
            ErrorCode::ModelRefused,
            crate::texts::error::FOLDED_BY_ANOTHER_MODEL,
        ),
        error => storage(error),
    }
}

impl Db {
    /// Opens the member's database from the app's `model.lock.json`, at
    /// the place the options name, and creates the member key on first
    /// open. Options that name no place, or both memory and a path or a
    /// key file, are refused with `InvalidValue`; a lock that cannot be
    /// read, or breaks the rules RFC 0005 gives a lock, with
    /// `ModelRefused`. An existing database checks the lock against the one
    /// it was last opened with (RFC 0005, "Two checks: at build and on the
    /// device"): a lock of another
    /// `model.id`, or a change that is not additive, is `ModelRefused`,
    /// naming each refused change, and nothing changes; an additive change
    /// folds the database's log again by the new model before `open`
    /// returns, so that what the old model parked is read. A relay URL that is neither `wss://` nor
    /// `ws://` fails with `InvalidValue`. An existing database whose keys are gone fails with
    /// `StorageFailed`. With a relay, the database starts syncing in the
    /// background.
    pub async fn open(options: OpenOptions) -> Result<Db, Error> {
        #[cfg(target_arch = "wasm32")]
        if let Place::Browser { name } = options.place()? {
            return crate::browser::open(options, name).await;
        }
        let opened = Db::open_with(options, None, &keys::store::platform)?;
        opened.finish().await
    }

    /// Opens the database with keys from `store` in place of the
    /// platform's keystore, as the keystore's tests need it.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn open_with_store(options: OpenOptions, store: &Store<'_>) -> Result<Db, Error> {
        // A native key record is kept without waiting.
        let opened = Db::open_with(options, None, store)?;
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        match std::pin::pin!(opened.finish()).poll(&mut cx) {
            std::task::Poll::Ready(opened) => opened,
            std::task::Poll::Pending => unreachable!("a native open never waits"),
        }
    }

    /// Opens the database of the member with these secrets, of this
    /// account, as the sync tests need it. Its recovery code derives from
    /// the account key, so that databases opened with one account key are
    /// one account.
    #[cfg(test)]
    pub(crate) async fn open_as(
        options: OpenOptions,
        signing: [u8; 32],
        agreement: [u8; 32],
        account: ed25519_dalek::SigningKey,
    ) -> Result<Db, Error> {
        let keys = Keys::of_account(Secrets::new(signing, agreement), account);
        let opened = Db::open_with(options, Some(keys), &keys::store::platform)?;
        opened.finish().await
    }

    /// Opens the database with its keys in the key file the options name,
    /// without the background work [`Opened::finish`] starts: a test reads
    /// the view before a rebuild swaps it (NOC-719).
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn open_without_rebuild(options: OpenOptions) -> Result<Db, Error> {
        Ok(Db::open_with(options, None, &keys::store::platform)?.db)
    }

    /// Opens the database without waiting; the caller awaits
    /// [`Opened::finish`] in a statement of its own, so that the keystore,
    /// which is not `Sync`, is not held across it and `Db::open` stays
    /// `Send`.
    fn open_with(
        options: OpenOptions,
        given: Option<Keys>,
        store: &Store<'_>,
    ) -> Result<Opened, Error> {
        Db::open_placed(options, given, store, None)
    }

    /// Opens the database at the place the options name; a browser
    /// database comes `placed` already, since preparing it waits.
    pub(crate) fn open_placed(
        options: OpenOptions,
        given: Option<Keys>,
        store: &Store<'_>,
        placed: Option<Placed>,
    ) -> Result<Opened, Error> {
        let place = options.place()?;
        if let Some(crate::relay::Relay::Fixed(url)) = &options.relay
            && !crate::relay::is_relay_url(url)
        {
            return Err(Error::new(
                ErrorCode::InvalidValue,
                crate::texts::error::RELAY_URL_SCHEME,
            ));
        }
        let lock = ModelLock::from_json(&options.lock).map_err(|error| {
            Error::new(
                ErrorCode::ModelRefused,
                crate::texts::error::lock_refused(error),
            )
        })?;
        // The view folds the account space by the model the SDK ships,
        // beside the app's lock (RFC 0010, "The account space").
        let registry = Registry::new(options.plugins.iter().cloned())
            .map_err(|error| Error::new(ErrorCode::InvalidValue, error.to_string()))?
            .with_reserved_model(crate::account::lock());
        let _ = &placed;
        #[cfg(target_arch = "wasm32")]
        let placed_drawn = placed.as_ref().is_some_and(|placed| placed.drawn);
        if options.sub_agent && (options.agent || options.pairing || options.recover.is_some()) {
            return Err(Error::new(
                ErrorCode::InvalidValue,
                crate::texts::error::OPTIONS_SUB_AGENT,
            ));
        }
        let code = options.recovery_code()?;
        let drawn = std::cell::Cell::new(false);
        let new = || {
            drawn.set(true);
            options.new_keys(code.as_ref())
        };
        // The view opens with the checks of the member whose keys it is
        // given, and at `file` again when the member changes.
        let open_view = |file: &Path, member: &Secrets| {
            let member = member.clone();
            let checks = move |space| SealChecks::new(space, member.key());
            View::open_with_plugins(file, &lock, &registry, checks).map_err(view_error)
        };
        let mut held = None;
        let (view, keys, storage, home, file) = match place {
            Place::Memory => {
                let view =
                    View::open_in_memory_with_plugins(&lock, &registry).map_err(view_error)?;
                let keys = given.unwrap_or_else(new);
                (view, keys, Storage::Temporary, keys::Home::Memory, None)
            }
            Place::Path { dir, key_file } => {
                let file = dir.join(DATABASE_FILE);
                let (view, keys, home, at) = open_at(dir, key_file, store, &lock, &registry, new)?;
                held = Some(at);
                (view, keys, Storage::Persistent, home, Some(file))
            }
            #[cfg(target_arch = "wasm32")]
            Place::Browser { .. } => {
                let placed = placed.expect("Db::open prepares a browser database first");
                let file = PathBuf::from(&placed.path);
                let release = match options.page {
                    true => crate::delete::Release::Never,
                    false => crate::delete::Release::WhenIdle,
                };
                held = Some(crate::delete::hold(file.clone(), release));
                let view = open_view(&file, &placed.keys.member)?;
                (
                    view,
                    placed.keys,
                    placed.storage,
                    keys::Home::Browser(placed.name),
                    Some(file),
                )
            }
        };
        #[cfg(target_arch = "wasm32")]
        let drawn = std::cell::Cell::new(drawn.get() || placed_drawn);
        // An open with a recovery code recovers onto a new database, or onto
        // one that waits to be paired (Carsten, 2026-11-30, NOC-710): the
        // member key drawn for the pairing is dropped, and the key record of
        // the recovered account replaces its record once the open finished.
        // A database that holds an account refuses the code (NOC-267).
        let database = file.clone();
        let (mut view, keys, save) = match (&code, &keys.account, file) {
            (Some(_), keys::Account::None, Some(file)) if !drawn.get() => {
                // A device of the account added it to spaces already: the
                // dropped member key would stay in them, run by nobody.
                if view.spaces().next().is_some() {
                    return Err(Error::new(
                        ErrorCode::InvalidValue,
                        crate::texts::error::RECOVERY_ONTO_WAITING_WITH_SPACES,
                    ));
                }
                drop(view);
                let recovered = options.new_keys(code.as_ref());
                drawn.set(true);
                let view = open_view(&file, &recovered.member)?;
                let save = Keys {
                    member: recovered.member.clone(),
                    account: recovered.account.clone(),
                    code: None,
                    upgraded: false,
                };
                (view, recovered, Some(save))
            }
            _ => (view, keys, None),
        };
        let recovered = match (&code, drawn.get()) {
            (Some(_), false) => {
                return Err(Error::new(
                    ErrorCode::InvalidValue,
                    crate::texts::error::RECOVERY_ONTO_EXISTING,
                ));
            }
            (Some(_), true) => Some(crate::members::Notice::ACCOUNT_RECOVERED),
            (None, _) => None,
        };
        // The open that draws the account keeps how the database came to
        // it beside its log (NOC-586): a database that waits to be paired,
        // or a sub-agent, holds no account and keeps nothing yet.
        if drawn.get() {
            let origin = match (&code, options.pairing || options.sub_agent) {
                (Some(_), _) => Some(ncdb_core::view::Origin::Recovered),
                (None, true) => None,
                (None, false) => Some(ncdb_core::view::Origin::Created),
            };
            if let Some(origin) = origin {
                view.set_origin(origin).map_err(view_error)?;
            }
        }
        ncdb_core::open_marks::mark("db.view");
        let origin = view.origin().map_err(view_error)?;
        // The app reads by its own lock, and while a rebuild runs only
        // what the tables that serve meanwhile hold alike (NOC-719).
        let model = Arc::new(crate::account::app_model(&view.read_model()));
        let mut spaces: BTreeMap<_, _> = view
            .spaces()
            .map(|space| (space, SpaceState::from_log(&view, space, keys.member.key())))
            .collect();
        ncdb_core::open_marks::mark("db.from_log");
        // A shred held before this device kept when (NOC-218) starts its
        // age now.
        for (space, state) in &mut spaces {
            crate::status::note_shreds(&mut view, *space, state.checks.resolved())
                .map_err(view_error)?;
            // The device holds the person keys it kept again (NOC-547).
            crate::sync::restore_person_keys(&mut view, *space, state).map_err(view_error)?;
        }
        ncdb_core::open_marks::mark("db.shreds_person_keys");
        let (files, added) =
            crate::stored_file::open_store(database.as_deref(), held.as_ref(), &mut view)?;
        ncdb_core::open_marks::mark("db.files");
        let inner = Inner {
            reloads_followed: view.reloads(),
            writing: false,
            wake_after_commit: std::cell::Cell::new(false),
            drawn: Vec::new(),
            view,
            model,
            model_id: lock.model.id.0,
            writer: WriterModel {
                id: lock.model.id.0,
                version: lock.model.version,
            },
            vocabularies: Arc::new(crate::vocabulary::Vocabularies::of(&lock)),
            member: keys.member,
            account: keys.account,
            code: keys.code,
            recovered,
            origin,
            home,
            kind: match (options.sub_agent, options.agent) {
                (true, _) => MemberKind::SubAgent,
                (false, true) => MemberKind::Agent,
                (false, false) => MemberKind::Device,
            },
            storage,
            spaces,
            watchers: Vec::new(),
            sync: None,
            status: crate::sync::Notify::default(),
            joins_account: options.joins_account,
            removals_refused: BTreeMap::new(),
            admission: options.admission.clone(),
            #[cfg(ncdb_rich_text)]
            agent: Default::default(),
            held,
            files,
            loads: crate::file_loads::Loads::new(added, options.files),
        };
        let mut inner = inner;
        // Before reconcile, which deletes the `joined` row (NOC-682 Q1).
        crate::account::settle(&mut inner)?;
        ncdb_core::open_marks::mark("db.settle");
        crate::account::reconcile(&mut inner)?;
        ncdb_core::open_marks::mark("db.reconcile");
        // The adds this device owes new members it answered through the
        // pairing mailbox (pm, 2026-12-19, NOC-935).
        crate::pairing::add_owed(&mut inner);
        ncdb_core::open_marks::mark("db.owed_adds");
        crate::moving::resume(&mut inner)?;
        ncdb_core::open_marks::mark("db.moving");
        Ok(Opened {
            db: Db {
                inner: Open::new(inner),
            },
            relay: options.relay,
            page: options.page,
            connect_after: options.connect_after,
            save,
        })
    }

    /// What this copy would lose if it were deleted now (RFC 0006, "What
    /// the SDK reports"): crate-internal until NOC-176 names it.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn durability(&self) -> crate::durability::Durability {
        let inner = lock(&self.inner);
        crate::durability::durability(&inner, inner.storage)
    }

    /// The account of this database (RFC 0009, "Accounts and devices"):
    /// its recovery code until the person stored it, and pairing.
    pub fn account(&self) -> crate::Account<'_> {
        crate::Account { db: self }
    }

    /// The spaces of the member.
    pub fn spaces(&self) -> Spaces<'_> {
        Spaces { db: self }
    }

    /// The id of this database's own member, readable as soon as the
    /// database is open, before any space holds it: the id an admin's
    /// [`Members::list`](crate::Members::list) shows once it added the
    /// member, and what [`Invitation::member`](crate::Invitation::member)
    /// gives. It is public (Carsten, 2026-11-29, NOC-661).
    pub fn member(&self) -> crate::MemberId {
        crate::MemberId(self.lock().member.key().id())
    }

    /// The invitation of this database's member: its public identity,
    /// which an admin of a space adds with [`Members::add`](crate::Members::add)
    /// (RFC 0009, "Invitations and members").
    pub async fn invitation(&self) -> crate::Invitation {
        crate::Invitation::of(&self.lock())
    }

    pub(crate) fn lock(&self) -> crate::lock::Guard<'_> {
        lock(&self.inner)
    }
}

/// A database `Db::open_placed` opened, which [`Opened::finish`] hands
/// the app.
pub(crate) struct Opened {
    db: Db,
    relay: Option<crate::relay::Relay>,
    /// Whether a page opened the database (`OpenOptions::page`).
    page: bool,
    /// The sync's wait before its first attempt (`OpenOptions::connect_after`).
    connect_after: Option<std::time::Duration>,
    /// The key record that replaces the one of a database waiting to be
    /// paired, which this open recovered the account onto (NOC-710).
    save: Option<Keys>,
}

impl Opened {
    /// Keeps the key record of a recovered waiting database, and puts its
    /// origin back when that fails (NOC-586), then starts the background
    /// work: a rebuild of the view (RFC 0009, step 4), and the sync with a
    /// relay.
    pub(crate) async fn finish(self) -> Result<Db, Error> {
        let Opened {
            db,
            relay,
            page,
            connect_after,
            save,
        } = self;
        if let Some(keys) = save {
            let home = db.lock().home.clone();
            if let Err(error) = home.save(&keys).await {
                let _ = db.lock().view.clear_origin();
                return Err(error);
            }
        }
        crate::view_report::start(&db.inner);
        if let Some(relay) = relay {
            #[cfg(test)]
            sync::hold::at_cursors(&db).await;
            sync::start(&db.inner, relay, page, connect_after);
        }
        ncdb_core::open_marks::mark("db.sync_start");
        Ok(db)
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_arch = "wasm32")]
    use wasm_bindgen_test::wasm_bindgen_test as test;

    use super::*;

    /// A declared index whose lookup would not run through it is a
    /// problem of the model, not of storage (NOC-343).
    #[test]
    fn an_index_that_would_not_run_is_model_refused() {
        let error = view_error(ncdb_core::view::Error::Plan("tasks.byPriority".into()));

        assert_eq!(error.code(), ErrorCode::ModelRefused);
        assert!(error.to_string().contains("tasks.byPriority"), "{error}");
    }
}
