//! The member's log in the view's database (RFC 0002, "The log on disk";
//! RFC 0006, "Where the view lives"): each change's frame, its state and
//! its reason, written in the transaction that folds it, and read back
//! into the in-memory [`Log`] of each space when the view opens. The
//! table is the store of the logs' frames (NOC-452): once it holds a
//! sealed change, the log in memory releases its bytes, and reads the
//! change back from here when a pass needs it.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params};

use super::Error;
use crate::change::Change;
use crate::ids::{ChangeId, SpaceId};
use crate::log::{
    Frames, Log, OperationParkReason, ParkReason, ParkedOperation, RejectReason, RelayRefusal,
    State,
};
use crate::texts;

/// The `state` and `reason` columns of a state.
fn columns(state: &State) -> (&'static str, Option<&'static str>) {
    match state {
        State::Folded { .. } => ("folded", None),
        State::Parked(reason) => ("parked", Some(park_reason(*reason))),
        State::Rejected(reason) => ("rejected", Some(reject_reason(*reason))),
    }
}

/// Every reason, by the name the `reason` column holds.
const PARK: [(ParkReason, &str); 7] = [
    (ParkReason::UnknownSuite, "unknown_suite"),
    (ParkReason::UnknownKind, "unknown_kind"),
    (ParkReason::UnknownHeaderFormat, "unknown_header_format"),
    (ParkReason::UnknownHeaderKey, "unknown_header_key"),
    (ParkReason::UnknownPayloadFormat, "unknown_payload_format"),
    (ParkReason::UnknownPayloadKey, "unknown_payload_key"),
    (ParkReason::AnotherModel, "another_model"),
];
const REJECT: [(RejectReason, &str); 5] = [
    (RejectReason::UnknownAuthor, "unknown_author"),
    (RejectReason::BadSignature, "bad_signature"),
    (RejectReason::NotMember, "not_member"),
    (RejectReason::NoKey, "no_key"),
    (RejectReason::Undecryptable, "undecryptable"),
];
const OPERATION: [(OperationParkReason, &str); 8] = [
    (OperationParkReason::UnknownCollection, "unknown_collection"),
    (OperationParkReason::UnknownField, "unknown_field"),
    (OperationParkReason::UnknownType, "unknown_type"),
    (OperationParkReason::UnknownKey, "unknown_key"),
    (OperationParkReason::UnknownOperation, "unknown_operation"),
    (OperationParkReason::UnknownArgument, "unknown_argument"),
    (
        OperationParkReason::MalformedArguments,
        "malformed_arguments",
    ),
    (
        OperationParkReason::RichTextOtherAccount,
        "rich_text_other_account",
    ),
];

fn name<T: PartialEq + Copy>(table: &[(T, &'static str)], reason: T) -> &'static str {
    table
        .iter()
        .find(|(r, _)| *r == reason)
        .map(|(_, name)| *name)
        .expect("every reason has a name")
}

fn parse<T: Copy>(table: &[(T, &'static str)], name: Option<&str>) -> Result<T, Error> {
    table
        .iter()
        .find(|(_, n)| Some(*n) == name)
        .map(|(reason, _)| *reason)
        .ok_or(Error::Corrupt(texts::UNREADABLE_LOG_REASON))
}

fn park_reason(reason: ParkReason) -> &'static str {
    name(&PARK, reason)
}

fn reject_reason(reason: RejectReason) -> &'static str {
    name(&REJECT, reason)
}

/// Inserts a change the log of its space holds as a new entry, with its
/// state, and with `written_at` when the member wrote it then.
pub(super) fn insert(
    conn: &Connection,
    log: &Log,
    id: ChangeId,
    written_at: Option<u64>,
) -> Result<(), Error> {
    let position = log.position_of(id).expect("the log holds the change");
    let change = log.get(position).expect("the log holds the change");
    let written_at = written_at.map(|at| i64::try_from(at).unwrap_or(i64::MAX));
    conn.execute(
        "INSERT INTO log (space_id, change_id, state, frame, written_at)
         VALUES (?1, ?2, '', ?3, ?4)",
        params![log.space().0, id.0, change.bytes(), written_at],
    )?;
    update(conn, log, id)
}

/// Writes the state the log of its space holds for a change, with its
/// parked operations.
pub(super) fn update(conn: &Connection, log: &Log, id: ChangeId) -> Result<(), Error> {
    let space = log.space().0;
    let state = log.state(id).expect("a received change has a state");
    let (column, reason) = columns(state);
    conn.execute(
        "UPDATE log SET state = ?3, reason = ?4 WHERE space_id = ?1 AND change_id = ?2",
        params![space, id.0, column, reason],
    )?;
    conn.execute(
        "DELETE FROM parked WHERE space_id = ?1 AND change_id = ?2",
        params![space, id.0],
    )?;
    if let State::Folded { parked } = state {
        for operation in parked {
            conn.execute(
                "INSERT INTO parked (space_id, change_id, position, reason)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    space,
                    id.0,
                    i64::try_from(operation.position)
                        .map_err(|_| Error::Corrupt(texts::UNREADABLE_POSITION))?,
                    name(&OPERATION, operation.reason)
                ],
            )?;
        }
    }
    Ok(())
}

/// The change `id` of `space` as the table keeps its frame; a change the
/// table does not hold, or whose frame does not decode, is corrupt.
pub(super) fn stored(conn: &Connection, space: SpaceId, id: ChangeId) -> Result<Change, Error> {
    let frame: Option<Vec<u8>> = conn
        .query_row(
            "SELECT frame FROM log WHERE space_id = ?1 AND change_id = ?2",
            params![space.0, id.0],
            |row| row.get(0),
        )
        .optional()?;
    let frame = frame.ok_or(Error::Corrupt(texts::UNREADABLE_LOG_FRAME))?;
    Change::decode(&frame).map_err(|_| Error::Corrupt(texts::UNREADABLE_LOG_FRAME))
}

/// The `log` table as the store of the view's logs, outside a fold: it
/// keeps the first read that fails, for [`StoredFrames::finish`].
pub struct StoredFrames<'a> {
    conn: &'a Connection,
    error: Option<Error>,
}

impl<'a> StoredFrames<'a> {
    pub(super) fn new(conn: &'a Connection) -> StoredFrames<'a> {
        StoredFrames { conn, error: None }
    }

    /// The first read that failed, if any.
    pub fn finish(self) -> Result<(), Error> {
        self.error.map_or(Ok(()), Err)
    }
}

impl Frames for StoredFrames<'_> {
    fn stored(&mut self, space: SpaceId, id: ChangeId) -> Option<Change> {
        match stored(self.conn, space, id) {
            Ok(change) => Some(change),
            Err(error) => {
                self.error.get_or_insert(error);
                None
            }
        }
    }

    /// In local-position order, the order the view's logs appended them.
    fn scan(&mut self, space: SpaceId, each: &mut dyn FnMut(ChangeId, Change)) -> bool {
        match scan(self.conn, space, each) {
            Ok(()) => true,
            Err(error) => {
                self.error.get_or_insert(error);
                false
            }
        }
    }
}

/// Every change of `space` the table keeps, with its id, in local-position
/// order, read in one scan (NOC-855): the table's own order, so nothing
/// is sorted, and one row is held at a time.
fn scan(
    conn: &Connection,
    space: SpaceId,
    each: &mut dyn FnMut(ChangeId, Change),
) -> Result<(), Error> {
    let mut statement = conn.prepare(
        "SELECT change_id, frame FROM log NOT INDEXED WHERE space_id = ?1
         ORDER BY local_position",
    )?;
    let mut rows = statement.query(params![space.0])?;
    while let Some(row) = rows.next()? {
        let id: Vec<u8> = row.get(0)?;
        let id = ChangeId(
            id.try_into()
                .map_err(|_| Error::Corrupt(texts::UNREADABLE_LOG_FRAME))?,
        );
        let frame: Vec<u8> = row.get(1)?;
        let change =
            Change::decode(&frame).map_err(|_| Error::Corrupt(texts::UNREADABLE_LOG_FRAME))?;
        each(id, change);
    }
    Ok(())
}

/// The log of every space the database holds, in local-position order,
/// with each change's state, whether the relay confirmed it, the relay's
/// refusal and when the member wrote it. Each log releases its sealed
/// changes as it reads them: the table keeps their frames.
pub(super) fn load(conn: &Connection) -> Result<BTreeMap<SpaceId, Log>, Error> {
    let mut logs = BTreeMap::new();
    let mut statement = conn.prepare(
        "SELECT space_id, frame, state, reason, relay_refusal, relay_position IS NOT NULL,
                written_at FROM log
         ORDER BY local_position",
    )?;
    let mut rows = statement.query([])?;
    let mut parked_of = conn.prepare(PARKED)?;
    while let Some(row) = rows.next()? {
        let space = SpaceId(row.get(0)?);
        let frame: Vec<u8> = row.get(1)?;
        let change =
            Change::decode(&frame).map_err(|_| Error::Corrupt(texts::UNREADABLE_LOG_FRAME))?;
        let id = change.id();
        let log = logs.entry(space).or_insert_with(|| Log::new(space));
        log.append(change)
            .map_err(|_| Error::Corrupt(texts::UNREADABLE_LOG_SPACE))?;
        let reason: Option<String> = row.get(3)?;
        let reason = reason.as_deref();
        let state = match row.get::<_, String>(2)?.as_str() {
            "folded" => State::Folded {
                parked: parked(&mut parked_of, space, id)?,
            },
            "parked" => State::Parked(parse(&PARK, reason)?),
            "rejected" => State::Rejected(parse(&REJECT, reason)?),
            _ => return Err(Error::Corrupt(texts::UNREADABLE_LOG_STATE)),
        };
        log.set_state(id, state);
        if let Some(refusal) = row.get::<_, Option<String>>(4)? {
            log.record_relay_refusal(id, RelayRefusal(refusal));
        }
        if let Some(at) = row.get::<_, Option<i64>>(6)? {
            log.record_written_at(id, u64::try_from(at).unwrap_or(0));
        }
        if row.get::<_, bool>(5)? {
            log.record_relay_confirmation(id);
        }
        log.release(id);
    }
    crate::open_marks::mark("log.load");
    Ok(logs)
}

/// Brings `logs` up to what the `log` table holds after another connection
/// committed to it (NOC-1080), without decoding the frames the logs hold
/// already: one pass reads each row's state and the relay's answers, a row
/// the logs lack is decoded and appended, in local-position order, and a
/// change whose state another connection changed takes the new one. A
/// folded change keeps the parked operations it had when it stays folded.
/// Returns `false`, having changed what it read so far, when a space's log
/// is not exactly a prefix of the table's changes of it, in local-position
/// order, or when another connection forgot a confirmation: the caller
/// then loads every log again with [`load`]. No connection rewrites a
/// row's frame, whose change id is its hash.
pub(super) fn catch_up(
    conn: &Connection,
    logs: &mut BTreeMap<SpaceId, Log>,
) -> Result<bool, Error> {
    let mut statement = conn.prepare(
        "SELECT space_id, change_id, state, reason, relay_refusal, relay_position IS NOT NULL,
                written_at FROM log
         ORDER BY local_position",
    )?;
    let mut frame_of =
        conn.prepare("SELECT frame FROM log WHERE space_id = ?1 AND change_id = ?2")?;
    let mut parked_of = every_parked(conn)?;
    let mut rows_of: BTreeMap<SpaceId, usize> = BTreeMap::new();
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let space = SpaceId(row.get(0)?);
        let id: Vec<u8> = row.get(1)?;
        let id = ChangeId(
            id.try_into()
                .map_err(|_| Error::Corrupt(texts::UNREADABLE_LOG_FRAME))?,
        );
        let nth = {
            let count = rows_of.entry(space).or_default();
            *count += 1;
            *count
        };
        let log = logs.entry(space).or_insert_with(|| Log::new(space));
        // The logs must be a prefix of the table, change for change in
        // local-position order; otherwise they are loaded whole.
        let held = match log.position_of(id) {
            Some(position) if position.0 == nth as u64 => true,
            Some(_) => return Ok(false),
            None if nth <= log.len() => return Ok(false),
            None => false,
        };
        if !held {
            let frame: Vec<u8> = frame_of.query_row(params![space.0, id.0], |row| row.get(0))?;
            let change =
                Change::decode(&frame).map_err(|_| Error::Corrupt(texts::UNREADABLE_LOG_FRAME))?;
            log.append(change)
                .map_err(|_| Error::Corrupt(texts::UNREADABLE_LOG_SPACE))?;
        }
        let reason: Option<String> = row.get(3)?;
        let reason = reason.as_deref();
        let name: String = row.get(2)?;
        let state = match name.as_str() {
            "folded" => State::Folded {
                parked: parked_of.remove(&(space.0, id.0)).unwrap_or_default(),
            },
            "parked" => State::Parked(parse(&PARK, reason)?),
            "rejected" => State::Rejected(parse(&REJECT, reason)?),
            _ => return Err(Error::Corrupt(texts::UNREADABLE_LOG_STATE)),
        };
        if log.state(id) != Some(&state) {
            log.set_state(id, state);
        }
        match row.get::<_, Option<String>>(4)? {
            Some(refusal) if log.relay_refusal(id).is_none_or(|held| held.0 != refusal) => {
                log.record_relay_refusal(id, RelayRefusal(refusal));
            }
            None if log.relay_refusal(id).is_some() => {
                log.clear_relay_refusal(id);
            }
            _ => {}
        }
        if !held && let Some(at) = row.get::<_, Option<i64>>(6)? {
            log.record_written_at(id, u64::try_from(at).unwrap_or(0));
        }
        match (row.get::<_, bool>(5)?, log.is_confirmed(id)) {
            (true, false) => {
                log.record_relay_confirmation(id);
            }
            // Another connection forgot the relay's positions, as on a
            // new epoch: the logs are loaded whole.
            (false, true) => return Ok(false),
            _ => {}
        }
        if !held {
            log.release(id);
        }
    }
    // A log longer than the table lost changes the table no longer has.
    Ok(logs
        .iter()
        .all(|(space, log)| rows_of.get(space).copied().unwrap_or(0) >= log.len()))
}

/// Whether any folded change holds an operation parked for `reason`: a
/// pass that folds only such operations needs the log only then.
pub(super) fn parks_any(conn: &Connection, reason: OperationParkReason) -> Result<bool, Error> {
    let found = conn
        .query_row(
            "SELECT 1 FROM parked WHERE reason = ?1 LIMIT 1",
            [name(&OPERATION, reason)],
            |_| Ok(()),
        )
        .optional()?;
    Ok(found.is_some())
}

/// An operation parked as unknown: its space, its change, its position
/// in the change and the name of its reason.
pub(super) type UnknownParked = (SpaceId, ChangeId, i64, String);

/// Every operation parked as unknown: an unknown collection, field or
/// type, which a model that knows more may fold ([`super::known`];
/// NOC-1122), ordered by space, change and position.
pub(super) fn parked_unknown(conn: &Connection) -> Result<Vec<UnknownParked>, Error> {
    let mut statement = conn.prepare(
        "SELECT space_id, change_id, position, reason FROM parked
         WHERE reason IN (?1, ?2, ?3) ORDER BY space_id, change_id, position",
    )?;
    let mut rows = statement.query(rusqlite::params![
        name(&OPERATION, OperationParkReason::UnknownCollection),
        name(&OPERATION, OperationParkReason::UnknownField),
        name(&OPERATION, OperationParkReason::UnknownType),
    ])?;
    let mut parked = Vec::new();
    while let Some(row) = rows.next()? {
        let id: Vec<u8> = row.get(1)?;
        let id: [u8; 32] = id
            .try_into()
            .map_err(|_| Error::Corrupt(texts::UNREADABLE_LOG_FRAME))?;
        parked.push((SpaceId(row.get(0)?), ChangeId(id), row.get(2)?, row.get(3)?));
    }
    Ok(parked)
}

/// The statement of [`parked`]: `load` prepares it once and runs it for
/// each folded change.
const PARKED: &str = "SELECT position, reason FROM parked WHERE space_id = ?1 AND change_id = ?2
     ORDER BY position";

/// The parked operations of each folded change, by space and change id.
type EveryParked = BTreeMap<([u8; 16], [u8; 32]), Vec<ParkedOperation>>;

/// The parked operations of every folded change, each change's in order,
/// read in one query: [`catch_up`] compares them with what its logs hold.
fn every_parked(conn: &Connection) -> Result<EveryParked, Error> {
    let mut statement = conn.prepare(
        "SELECT space_id, change_id, position, reason FROM parked
         ORDER BY space_id, change_id, position",
    )?;
    let mut rows = statement.query([])?;
    let mut every: BTreeMap<_, Vec<ParkedOperation>> = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let id: Vec<u8> = row.get(1)?;
        let id: [u8; 32] = id
            .try_into()
            .map_err(|_| Error::Corrupt(texts::UNREADABLE_LOG_FRAME))?;
        let position: i64 = row.get(2)?;
        let reason: String = row.get(3)?;
        every
            .entry((row.get(0)?, id))
            .or_default()
            .push(ParkedOperation {
                position: u64::try_from(position)
                    .map_err(|_| Error::Corrupt(texts::UNREADABLE_PARKED_POSITION))?,
                reason: parse(&OPERATION, Some(&reason))?,
            });
    }
    Ok(every)
}

/// The parked operations of a folded change, in order, read with
/// `statement`, a prepared [`PARKED`].
fn parked(
    statement: &mut rusqlite::Statement<'_>,
    space: SpaceId,
    id: ChangeId,
) -> Result<Vec<ParkedOperation>, Error> {
    let mut rows = statement.query(params![space.0, id.0])?;
    let mut parked = Vec::new();
    while let Some(row) = rows.next()? {
        let reason: String = row.get(1)?;
        let position: i64 = row.get(0)?;
        parked.push(ParkedOperation {
            position: u64::try_from(position)
                .map_err(|_| Error::Corrupt(texts::UNREADABLE_PARKED_POSITION))?,
            reason: parse(&OPERATION, Some(&reason))?,
        });
    }
    Ok(parked)
}
