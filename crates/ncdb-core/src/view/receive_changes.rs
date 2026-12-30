//! Receiving changes into the view (RFC 0006, "One change"): each call
//! appends its changes to the log of their space, takes them through the
//! steps and folds them, all in one SQLite transaction. That transaction
//! is a savepoint: inside a batch (`batch.rs`; NOC-755) it is part of the
//! batch's transaction, which commits it, and outside one it commits on
//! its own.

use std::cell::RefCell;

use super::kept::Kept;
use super::*;

impl View {
    /// Receives a frame: appends it to the log of its space, takes it
    /// through the steps and folds it, and, when it is a control change
    /// that passes, checks rejected changes again (RFC 0002, "Rejected
    /// changes") and un-folds the
    /// folded changes it now rejects (RFC 0006, "Un-folding"), all in one
    /// SQLite transaction. A duplicate changes nothing. When anything fails,
    /// neither the log nor the view changes.
    pub fn receive(&mut self, bytes: &[u8], checks: &mut impl Checks) -> Result<Appended, Error> {
        self.receive_at(bytes, checks, None)
    }

    /// Receives a change the member wrote itself, as [`View::receive`]
    /// does, and keeps `written_at`, the time it was written in
    /// milliseconds since the Unix epoch, with it in the log (RFC 0002,
    /// "On a member"; NOC-231). A duplicate keeps the time it had.
    pub fn receive_own(
        &mut self,
        bytes: &[u8],
        checks: &mut impl Checks,
        written_at: u64,
    ) -> Result<Appended, Error> {
        self.receive_at(bytes, checks, Some(written_at))
    }

    fn receive_at(
        &mut self,
        bytes: &[u8],
        checks: &mut impl Checks,
        written_at: Option<u64>,
    ) -> Result<Appended, Error> {
        let change =
            Change::decode(bytes).map_err(|error| Error::Receive(ReceiveError::Decode(error)))?;
        self.receive_decoded(change, checks, written_at)
    }

    /// Receives a change the member wrote itself, as [`View::receive_own`]
    /// does, without decoding its frame again: the log keeps this change,
    /// so a change of megabytes is held once (NOC-422).
    pub fn receive_own_change(
        &mut self,
        change: Change,
        checks: &mut impl Checks,
        written_at: u64,
    ) -> Result<Appended, Error> {
        self.receive_decoded(change, checks, Some(written_at))
    }

    fn receive_decoded(
        &mut self,
        change: Change,
        checks: &mut impl Checks,
        written_at: Option<u64>,
    ) -> Result<Appended, Error> {
        // Alone, the receive is a batch of its own, so that it holds the
        // write lock from reading what another connection committed until
        // it commits: a change that connection stored is a duplicate here
        // (NOC-1080).
        let opened = self.begin_batch()?;
        let result = self.receive_change(change, checks, written_at);
        if result.is_err() {
            if opened {
                self.roll_back_batch()?;
            } else {
                // The savepoint rolled back; the logs in memory follow it.
                self.logs = log_table::load(&self.conn)?;
            }
            return result;
        }
        if opened {
            self.end_batch()?;
        }
        result
    }

    fn receive_change(
        &mut self,
        change: Change,
        checks: &mut impl Checks,
        written_at: Option<u64>,
    ) -> Result<Appended, Error> {
        let mut appended = self.receive_in_one(vec![change], checks, written_at)?;
        Ok(appended.pop().expect("one change, one result"))
    }

    /// Receives every frame of `frames`, in order, as [`View::receive`]
    /// receives one, all in one SQLite transaction: either every frame is
    /// appended and folded, or, when any of them fails, none is, and
    /// neither the log nor the view changes. A crash in the middle leaves
    /// none of them either. Says what became of each frame.
    pub fn receive_all(
        &mut self,
        frames: &[&[u8]],
        checks: &mut impl Checks,
    ) -> Result<Vec<Appended>, Error> {
        self.receive_all_at(frames, checks, None)
    }

    /// Receives every frame of `frames`, changes the member wrote itself,
    /// as [`View::receive_all`] does, and keeps `written_at` with each new
    /// one, as [`View::receive_own`] does.
    pub fn receive_all_own(
        &mut self,
        frames: &[&[u8]],
        checks: &mut impl Checks,
        written_at: u64,
    ) -> Result<Vec<Appended>, Error> {
        self.receive_all_at(frames, checks, Some(written_at))
    }

    /// Receives every change of `changes`, changes the member wrote
    /// itself, as [`View::receive_all_own`] does, without decoding their
    /// frames again: the log keeps these changes, so changes of megabytes
    /// are held once (NOC-422). A write split into several changes folds
    /// them so, all or none (NOC-421).
    pub fn receive_all_own_changes(
        &mut self,
        changes: Vec<Change>,
        checks: &mut impl Checks,
        written_at: u64,
    ) -> Result<Vec<Appended>, Error> {
        let result = self.receive_batch(changes, checks, Some(written_at));
        if result.is_err() {
            // The transaction rolled back; the logs in memory follow it.
            self.logs = log_table::load(&self.conn)?;
        }
        result
    }

    fn receive_all_at(
        &mut self,
        frames: &[&[u8]],
        checks: &mut impl Checks,
        written_at: Option<u64>,
    ) -> Result<Vec<Appended>, Error> {
        let changes = frames
            .iter()
            .map(|bytes| Change::decode(bytes))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| Error::Receive(ReceiveError::Decode(error)))?;
        let result = self.receive_batch(changes, checks, written_at);
        if result.is_err() {
            // The transaction rolled back; the logs in memory follow it.
            self.logs = log_table::load(&self.conn)?;
        }
        result
    }

    fn receive_batch(
        &mut self,
        changes: Vec<Change>,
        checks: &mut impl Checks,
        written_at: Option<u64>,
    ) -> Result<Vec<Appended>, Error> {
        self.receive_in_one(changes, checks, written_at)
    }

    /// Appends and folds `changes`, in order, in one SQLite transaction,
    /// with the rich-text fields the view keeps between folds
    /// ([`super::kept`]): their bytes are written before the transaction
    /// commits, and every field is dropped when it fails.
    fn receive_in_one(
        &mut self,
        changes: Vec<Change>,
        checks: &mut impl Checks,
        written_at: Option<u64>,
    ) -> Result<Vec<Appended>, Error> {
        self.fold_work = FoldWork::default();
        self.kept.check(&self.conn)?;
        let kept = RefCell::new(std::mem::take(&mut self.kept));
        let result = self.fold_in_one(changes, checks, written_at, &kept);
        self.kept = kept.into_inner();
        match result {
            Ok((appended, touched)) => {
                self.kept.committed(&self.conn)?;
                // Only committed folds count (RFC 0006, "Folding", step 6).
                for its in touched {
                    for (space, its) in its {
                        self.add_touched(space, its);
                    }
                }
                Ok(appended)
            }
            Err(error) => {
                // The transaction rolled back, and with it what was kept.
                self.kept.clear();
                Err(error)
            }
        }
    }

    fn fold_in_one(
        &mut self,
        changes: Vec<Change>,
        checks: &mut impl Checks,
        written_at: Option<u64>,
        kept: &RefCell<Kept>,
    ) -> Result<(Vec<Appended>, Vec<derive::Touched>), Error> {
        let tx = super::write::begin(&mut self.conn)?;
        let mut appended = Vec::with_capacity(changes.len());
        let mut touched = Vec::with_capacity(changes.len());
        for change in changes {
            let (one, its) = append(
                Target {
                    tx: &tx,
                    model: &self.model,
                    person_keys: &self.person_keys,
                    kept,
                },
                &mut self.logs,
                change,
                checks,
                written_at,
                &mut self.fold_work,
            )?;
            appended.push(one);
            touched.push(its);
        }
        self.fold_work.state_writes += kept.borrow_mut().write_all(&tx)?;
        tx.commit()?;
        Ok((appended, touched))
    }
}

/// Where [`append`] folds: the transaction, the model, the person keys
/// of each space and the rich-text fields the view keeps.
struct Target<'a> {
    tx: &'a Connection,
    model: &'a Model,
    person_keys: &'a BTreeMap<SpaceId, fold::PersonKeys>,
    kept: &'a RefCell<Kept>,
}

/// Appends `change` to the log of its space inside the transaction `tx`,
/// takes it through the steps and folds it, and records in `log` the
/// changes whose state a passing control change changed.
fn append(
    target: Target<'_>,
    logs: &mut BTreeMap<SpaceId, Log>,
    change: Change,
    checks: &mut impl Checks,
    written_at: Option<u64>,
    work: &mut FoldWork,
) -> Result<(Appended, derive::Touched), Error> {
    let space = change.header().space;
    let id = change.id();
    let log = logs.entry(space).or_insert_with(|| Log::new(space));
    log.take_changed();
    let Target {
        tx,
        model,
        person_keys,
        kept,
    } = target;
    let keys = person_keys.get(&space).unwrap_or(&fold::NO_KEYS);
    let mut fold = fold::SqlFold::new(tx, model, space)
        .with_keys(keys)
        .with_kept(kept)
        .for_space(checks.space_model_id());
    let appended = log.receive_change(change, checks, &mut fold);
    work.add(fold.work());
    let touched = fold.finish()?;
    let appended = appended.map_err(Error::Receive)?;
    if let Appended::New(_) = appended {
        log_table::insert(tx, log, id, written_at)?;
        super::file_references::mark(tx)?;
        // The table keeps the frame now (NOC-452).
        log.release(id);
        if let Some(at) = written_at {
            log.record_written_at(id, at);
        }
        // A passing control change can change the state of others.
        for other in log.take_changed() {
            if other != id {
                log_table::update(tx, log, other)?;
            }
        }
    }
    // The stored files the touched objects refer to, once the change has
    // its local position in `log`, which orders their references.
    super::file_references::refresh(tx, model, space, &touched, keys)?;
    // Derive (RFC 0006, "One change", step 4): the through columns the
    // change moves, in its own space and in others.
    let mut derived = derive::derive(tx, model, space, &touched)?;
    derived.entry(space).or_default().extend(touched);
    Ok((appended, derived))
}
