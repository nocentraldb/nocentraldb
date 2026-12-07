//! The control-only index of `log` (NOC-660): the global secondary index
//! [`CONTROLS_INDEX`], keyed by space id and `control_position`, which only
//! a control item carries, so that the index holds the control items
//! alone, every attribute projected. `keys` reads a space's control changes
//! through it (`RelayStore::read_controls_until`) instead of reading every
//! item of the log's range and filtering out the sealed ones.
//!
//! **The backfill.** A log written before the index holds control items
//! without `control_position`. [`run`] gives it to them in bounded runs, as
//! the orphan sweep runs (NOC-293): a `Scan` of `log` for control items that
//! lack it, from where the last run stopped, until its budget is spent. The
//! cursor and whether the backfill is done are one reserved item in
//! `spaces`, under [`INDEX_ITEM`]. Until a run completes, `keys` reads the
//! log the old way, so a relay whose backfill stopped halfway answers as
//! before. A run does nothing while the index is missing or still being
//! built. Tables made by [`crate::schema::create`] are new and empty, so it
//! marks them done.
//!
//! **What this does not do.** DynamoDB reads a global secondary index only
//! eventually consistent: a control change appended a moment before a
//! `keys` answer may be missing from it, and the member gets it from its
//! pull. The relay's own checks read the log itself, consistently
//! (`RelayStore::read_controls`).

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::atomic::Ordering;

use aws_sdk_dynamodb::types::AttributeValue;
use ncdb_core::change::Kind;
use ncdb_core::ids::SpaceId;
use ncdb_relay::store::{Entry, Position, StoreError};

use crate::item::{ATTEMPTS, Item, b, failed, get_bool, n};
use crate::read::{self, Frame, row, with_frames};
use crate::sweep::SweepBudget;
use crate::{Aws, INDEX_ITEM};

/// The name of `log`'s control-only index.
pub const CONTROLS_INDEX: &str = "controls";

/// The attribute that only a control item carries, its position: the sort
/// key of [`CONTROLS_INDEX`].
pub(crate) const SORT_KEY: &str = "control_position";

/// The attribute that holds a control item's dense control number, 1, 2,
/// 3 … per space (NOC-833 Q1). A `keys` read tells from the numbers it
/// gets whether the index lags behind the log.
pub(crate) const NUMBER: &str = "control_number";

/// The attribute of a space's head item that counts its control changes,
/// so that a read knows how many the log holds (NOC-833 Q1).
pub(crate) const COUNT: &str = "controls";

/// A space's control count as an append found it, which decides the
/// numbers the append gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Count {
    /// The space has no count yet, and the backfill has not reached it:
    /// the append gives no numbers, so the backfill numbers the whole
    /// space in log order.
    Unnumbered,
    /// The space is new: its first append counts its control changes and
    /// numbers them from 1.
    New,
    /// The space holds this count: the append's numbers follow on it.
    Counted(u64),
}

/// The control count of `space` to append on, read consistently with its
/// head. `expected_head` 0 means the append creates the space, which the
/// head item's condition checks.
///
/// A space whose head item holds no count was written before the numbers
/// and is not backfilled yet (the backfill writes the count last, after
/// every control item's number), so the append gives no numbers. Once the
/// backfill has numbered the space, the count is there and every later
/// append continues it.
pub(crate) async fn count(
    aws: &Aws,
    space: SpaceId,
    expected_head: Position,
) -> Result<Option<Count>, StoreError> {
    let Some(item) = head_item(aws, space)
        .await?
        .filter(|i| i.contains_key("head"))
    else {
        return Ok(Some(Count::New));
    };
    Ok(Some(match number(&item, COUNT) {
        Some(count) => Count::Counted(count),
        // A space of a log written before the numbers, which the backfill
        // has not numbered yet. It numbers the whole space in log order,
        // so this append adds none of its own.
        None if expected_head > 0 => Count::Unnumbered,
        None => Count::New,
    }))
}

/// A number attribute of `item`, if it has one.
fn number(item: &Item, name: &str) -> Option<u64> {
    match item.get(name) {
        Some(AttributeValue::N(text)) => text.parse().ok(),
        _ => None,
    }
}

/// The items a backfill's `Scan` reads per page, so that a run checks its
/// budget often.
const SCAN_PAGE: i32 = 100;

/// How a run of the backfill ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexOutcome {
    /// The budget was spent; the next run continues where this one stopped.
    Paused,
    /// The run reached the end of `log`: the backfill is done, and `keys`
    /// reads through the index from now on.
    Completed,
    /// The backfill was done before: the run did nothing.
    Done,
    /// `log` has no index [`CONTROLS_INDEX`]: the run did nothing.
    NoIndex,
    /// DynamoDB is still building the index: the run did nothing.
    NotReady,
}

/// What one run of the backfill did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IndexRun {
    /// The control items it looked at.
    pub visited: u32,
    /// The control items it gave their `control_position`.
    pub indexed: u32,
    /// How it ended.
    pub outcome: IndexOutcome,
}

/// Where the backfill stands: done, or the key of the last item a paused
/// run visited.
#[derive(Clone, Debug, Default)]
struct Cursor {
    done: bool,
    /// The key of the last space the scan of `spaces` started on.
    start: Option<Item>,
    /// The space a paused run left half-numbered, which the next run
    /// finishes before it goes on with the scan.
    walk: Option<Walk>,
}

async fn load(aws: &Aws) -> Result<Cursor, StoreError> {
    let out = aws
        .db
        .get_item()
        .table_name(&aws.names.spaces)
        .key("space", b(INDEX_ITEM))
        .consistent_read(true)
        .send()
        .await
        .map_err(failed("read the backfill's cursor"))?;
    let Some(item) = out.item else {
        return Ok(Cursor::default());
    };
    let start = item
        .get("start_space")
        .map(|space| HashMap::from([("space".to_owned(), space.clone())]));
    let walk = match item.get("at_space") {
        Some(AttributeValue::B(bytes)) => {
            <[u8; 16]>::try_from(bytes.as_ref()).ok().map(|space| Walk {
                space: SpaceId(space),
                position: number(&item, "at_position").unwrap_or(0),
                number: number(&item, "at_number").unwrap_or(0),
            })
        }
        _ => None,
    };
    Ok(Cursor {
        done: get_bool(&item, "done"),
        start,
        walk,
    })
}

async fn save(aws: &Aws, cursor: &Cursor) -> Result<(), StoreError> {
    save_in(&aws.db, &aws.names.spaces, cursor).await
}

async fn save_in(
    db: &aws_sdk_dynamodb::Client,
    spaces: &str,
    cursor: &Cursor,
) -> Result<(), StoreError> {
    let mut put = db
        .put_item()
        .table_name(spaces)
        .item("space", b(INDEX_ITEM))
        .item("done", AttributeValue::Bool(cursor.done));
    if let Some(value) = cursor.start.as_ref().and_then(|start| start.get("space")) {
        put = put.item("start_space", value.clone());
    }
    if let Some(walk) = &cursor.walk {
        put = put
            .item("at_space", b(&walk.space.0))
            .item("at_position", n(walk.position))
            .item("at_number", n(walk.number));
    }
    put.send()
        .await
        .map_err(failed("store the backfill's cursor"))?;
    Ok(())
}

/// Marks the backfill done in the table `spaces`: for new tables, which
/// hold no item yet, and once a run completes.
pub(crate) async fn mark_done(
    db: &aws_sdk_dynamodb::Client,
    spaces: &str,
) -> Result<(), StoreError> {
    let done = Cursor {
        done: true,
        start: None,
        walk: None,
    };
    save_in(db, spaces, &done).await
}

/// Whether the backfill is done, so that `keys` reads through the index.
/// A handle remembers that it is, since it stays done; until then it asks
/// on every read.
pub(crate) async fn indexed(aws: &Aws) -> Result<bool, StoreError> {
    if aws.indexed.load(Ordering::Relaxed) {
        return Ok(true);
    }
    let done = load(aws).await?.done;
    if done {
        aws.indexed.store(true, Ordering::Relaxed);
    }
    Ok(done)
}

/// Whether `log`'s index is there and built, or why not.
async fn ready(aws: &Aws) -> Result<Option<IndexOutcome>, StoreError> {
    let out = aws
        .db
        .describe_table()
        .table_name(&aws.names.log)
        .send()
        .await
        .map_err(failed("describe the log"))?;
    let index = out.table.and_then(|table| {
        table
            .global_secondary_indexes
            .unwrap_or_default()
            .into_iter()
            .find(|index| index.index_name() == Some(CONTROLS_INDEX))
    });
    Ok(match index {
        None => Some(IndexOutcome::NoIndex),
        Some(index) if index.index_status().is_some_and(|s| s.as_str() != "ACTIVE") => {
            Some(IndexOutcome::NotReady)
        }
        Some(_) => None,
    })
}

/// One bounded run of the backfill, until `budget` is spent or every space
/// is numbered: it walks the spaces of `spaces`, and each space's control
/// items in log order, giving each its `control_position` and the next
/// control number, and writes the space's count on its head item last
/// (NOC-833 Q1). It continues where the last run stopped.
pub async fn run(aws: &Aws, budget: SweepBudget) -> Result<IndexRun, StoreError> {
    let mut run = IndexRun {
        visited: 0,
        indexed: 0,
        outcome: IndexOutcome::Completed,
    };
    let cursor = load(aws).await?;
    if cursor.done {
        run.outcome = IndexOutcome::Done;
        return Ok(run);
    }
    if let Some(outcome) = ready(aws).await? {
        run.outcome = outcome;
        return Ok(run);
    }
    let mut start = cursor.start;
    let mut walk = cursor.walk;
    loop {
        // The space a paused run left half-numbered is finished first.
        if let Some(held) = walk.take()
            && let Some(paused) = number_space(aws, &mut run, budget, held).await?
        {
            run.outcome = IndexOutcome::Paused;
            let cursor = Cursor {
                done: false,
                start,
                walk: Some(paused),
            };
            save(aws, &cursor).await?;
            return Ok(run);
        }
        let out = aws
            .db
            .scan()
            .table_name(&aws.names.spaces)
            .filter_expression("attribute_exists(#head)")
            .expression_attribute_names("#head", "head")
            .projection_expression("#space")
            .expression_attribute_names("#space", "space")
            .limit(SCAN_PAGE)
            .set_exclusive_start_key(start.clone())
            .send()
            .await
            .map_err(failed("scan the spaces"))?;
        let items = out.items().to_vec();
        let last_key = out.last_evaluated_key;
        for item in &items {
            // The scan goes on after this space, and `walk` holds it until
            // it is numbered, so a pause finishes it and skips it here.
            start = Some(item.clone());
            let Some(space) = space_of(item) else {
                continue;
            };
            let held = Walk {
                space,
                position: 0,
                number: 0,
            };
            if let Some(paused) = number_space(aws, &mut run, budget, held).await? {
                run.outcome = IndexOutcome::Paused;
                let cursor = Cursor {
                    done: false,
                    start,
                    walk: Some(paused),
                };
                save(aws, &cursor).await?;
                return Ok(run);
            }
        }
        match last_key {
            Some(key) if !key.is_empty() => start = Some(key),
            _ => break,
        }
    }
    mark_done(&aws.db, &aws.names.spaces).await?;
    aws.indexed.store(true, Ordering::Relaxed);
    Ok(run)
}

/// Where the backfill stands inside one space.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Walk {
    space: SpaceId,
    /// The last position it numbered, 0 before the first.
    position: Position,
    /// The control number it gave that position.
    number: u64,
}

/// The 16-byte space id of an item of `spaces`, or none for a reserved
/// item or an account's: a space id has 16 bytes, which no other key of
/// the table has (RFC 0007, "Tables and keys").
fn space_of(item: &Item) -> Option<SpaceId> {
    match item.get("space") {
        Some(AttributeValue::B(bytes)) => <[u8; 16]>::try_from(bytes.as_ref()).ok().map(SpaceId),
        _ => None,
    }
}

/// Numbers the control items of one space in log order and writes its
/// count, from where `walk` stands. The walk it reached when `budget` was
/// spent, or none once the space is numbered.
///
/// A space whose head item already holds a count before the walk starts is
/// numbered: its appends keep its numbers themselves, and the run leaves
/// it alone. The count goes in on the condition that the head has not
/// moved since the walk read it, and that nothing else wrote a count, so
/// an append that lands during the walk, which writes no number while the
/// space holds no count, cannot leave the count short of the numbers.
async fn number_space(
    aws: &Aws,
    run: &mut IndexRun,
    budget: SweepBudget,
    walk: Walk,
) -> Result<Option<Walk>, StoreError> {
    let mut walk = walk;
    for _ in 0..ATTEMPTS {
        let Some(item) = head_item(aws, walk.space).await? else {
            return Ok(None);
        };
        if walk.position == 0 && number(&item, COUNT).is_some() {
            return Ok(None);
        }
        let head = match number(&item, "head") {
            Some(head) => head,
            None => return Ok(None),
        };
        while walk.position < head {
            if budget.spent(run.visited) {
                return Ok(Some(walk));
            }
            let page = control_keys(aws, walk.space, walk.position, head).await?;
            for (position, held) in page.keys {
                if budget.spent(run.visited) {
                    return Ok(Some(walk));
                }
                run.visited += 1;
                match held {
                    // A number an append gave: the walk follows on it.
                    Some(held) => walk.number = held,
                    None => {
                        walk.number += 1;
                        if number_item(aws, walk.space, position, walk.number).await? {
                            run.indexed += 1;
                        }
                    }
                }
                walk.position = position;
            }
            // A page of sealed changes alone still moves the walk on.
            match page.looked {
                Some(looked) if looked > walk.position => walk.position = looked,
                Some(_) => {}
                None => walk.position = head,
            }
        }
        if write_count(aws, walk.space, head, walk.number).await? {
            return Ok(None);
        }
        // The head moved, or a count is already there: read both again.
    }
    Err(StoreError(
        "the backfill: too many appends to one space".into(),
    ))
}

/// The head item of `space`, read consistently.
async fn head_item(aws: &Aws, space: SpaceId) -> Result<Option<Item>, StoreError> {
    let out = aws
        .db
        .get_item()
        .table_name(&aws.names.spaces)
        .key("space", b(&space.0))
        .consistent_read(true)
        .send()
        .await
        .map_err(failed("read a head"))?;
    Ok(out.item)
}

/// One page of the positions of `space`'s control items in `(after,
/// until]`, in log order, each with the control number it already has.
/// Read from the log, consistently, with no frame.
async fn control_keys(
    aws: &Aws,
    space: SpaceId,
    after: Position,
    until: Position,
) -> Result<Page, StoreError> {
    let out = aws
        .db
        .query()
        .table_name(&aws.names.log)
        .key_condition_expression("#space = :space AND #position BETWEEN :from AND :until")
        .filter_expression("#kind = :control")
        .projection_expression("#position, #number")
        .expression_attribute_names("#space", "space")
        .expression_attribute_names("#position", "position")
        .expression_attribute_names("#kind", "kind")
        .expression_attribute_names("#number", NUMBER)
        .expression_attribute_values(":space", b(&space.0))
        .expression_attribute_values(":from", n(after.saturating_add(1)))
        .expression_attribute_values(":until", n(until))
        .expression_attribute_values(":control", n(Kind::CONTROL.0))
        .consistent_read(true)
        .limit(SCAN_PAGE)
        .send()
        .await
        .map_err(failed("read the log's control items"))?;
    let mut keys = Vec::new();
    for item in out.items() {
        let Some(position) = number(item, "position") else {
            continue;
        };
        keys.push((position, number(item, NUMBER)));
    }
    // The last position the query looked at, which a page the filter
    // emptied of sealed changes still moved on to.
    let looked = out
        .last_evaluated_key
        .as_ref()
        .and_then(|key| number(key, "position"));
    Ok(Page { keys, looked })
}

/// One page of a walk over a space's control items: the control items it
/// held, and the last position the query looked at.
struct Page {
    keys: Vec<(Position, Option<u64>)>,
    looked: Option<Position>,
}

/// Gives the control item at `position` of `space` its index entry and
/// control `number`, if it is still there and holds no number. Whether it
/// did.
async fn number_item(
    aws: &Aws,
    space: SpaceId,
    position: Position,
    number: u64,
) -> Result<bool, StoreError> {
    let result = aws
        .db
        .update_item()
        .table_name(&aws.names.log)
        .key("space", b(&space.0))
        .key("position", n(position))
        .update_expression("SET #sort = #position, #number = :number")
        .condition_expression("attribute_exists(#position) AND attribute_not_exists(#number)")
        .expression_attribute_names("#sort", SORT_KEY)
        .expression_attribute_names("#position", "position")
        .expression_attribute_names("#number", NUMBER)
        .expression_attribute_values(":number", n(number))
        .send()
        .await;
    match result {
        Ok(_) => Ok(true),
        Err(error)
            if error
                .as_service_error()
                .is_some_and(|e| e.is_conditional_check_failed_exception()) =>
        {
            Ok(false)
        }
        Err(error) => Err(failed("number a control item")(error)),
    }
}

/// Writes `count` on the head item of `space`, on the condition that its
/// head is still `head` and that it holds no count. Whether it did.
async fn write_count(
    aws: &Aws,
    space: SpaceId,
    head: Position,
    count: u64,
) -> Result<bool, StoreError> {
    let result = aws
        .db
        .update_item()
        .table_name(&aws.names.spaces)
        .key("space", b(&space.0))
        .update_expression("SET #controls = :count")
        .condition_expression("#head = :head AND attribute_not_exists(#controls)")
        .expression_attribute_names("#head", "head")
        .expression_attribute_names("#controls", COUNT)
        .expression_attribute_values(":head", n(head))
        .expression_attribute_values(":count", n(count))
        .send()
        .await;
    match result {
        Ok(_) => Ok(true),
        Err(error)
            if error
                .as_service_error()
                .is_some_and(|e| e.is_conditional_check_failed_exception()) =>
        {
            Ok(false)
        }
        Err(error) => Err(failed("count a space's control changes")(error)),
    }
}

/// The control entries of `space` in `(after, until]`, at most `limit`,
/// read through the index, with every control change the index does not
/// hold yet read from the log (NOC-833 Q1).
///
/// The index is read eventually consistent, so it may lack a control
/// change the log holds. The control numbers are dense per space, and the
/// space's head item counts them, so the read tells from the numbers it
/// gets where the index lags: a number missing between two it holds, or a
/// range whose last number falls short of the number the next control
/// change carries, or of the count where the range reaches the head. It
/// then reads exactly those sub-ranges from the log, consistently, and
/// merges them in position order. An answer therefore holds every control
/// change of its range, as RFC 0007 says (NOC-666).
pub async fn read_until(
    aws: &Aws,
    space: SpaceId,
    after: Position,
    until: Position,
    limit: u32,
) -> Result<Vec<Entry>, StoreError> {
    // DynamoDB refuses a `BETWEEN` whose low end is above its high end.
    if after >= until || limit == 0 {
        return Ok(Vec::new());
    }
    let count = match head_count(aws, space).await? {
        Some(count) => count,
        // A space of a log written before the numbers: the log itself, as
        // before the index, which is consistent.
        None => return log_range(aws, space, after, until, limit).await,
    };
    let limit = limit as usize;
    let indexed = index_range(aws, space, after, until, limit).await?;
    let full = indexed.len() >= limit;
    let mut rows: BTreeMap<Position, (Entry, Frame)> = BTreeMap::new();
    // The sub-ranges the numbers show the index lags in. A sub-range the
    // read cannot rule out is read from the log: a number the index does
    // not carry, which only a half-numbered log holds, makes the whole
    // range one of them.
    let mut gaps: Vec<(Position, Position)> = Vec::new();
    let mut first: Option<(Position, u64)> = None;
    let mut last: Option<(Position, u64)> = None;
    let mut unnumbered = false;
    for (entry, frame, number) in indexed {
        let position = entry.position;
        let Some(number) = number else {
            unnumbered = true;
            rows.insert(position, (entry, frame));
            continue;
        };
        match last {
            // A hole between two numbers the index holds.
            Some((before, held)) if number > held + 1 => gaps.push((before, position - 1)),
            _ => {}
        }
        first = first.or(Some((position, number)));
        last = Some((position, number));
        rows.insert(position, (entry, frame));
    }
    if unnumbered {
        gaps.push((after, until));
    } else {
        // The number of the last control change at or before `after`: the
        // range's own numbers follow on it. An index that does not hold
        // that change either leaves it unknown, and 0 then makes the read
        // ask the log.
        let base = number_before(aws, space, after).await?.unwrap_or(0);
        // The range's first number should be the one after it.
        if let Some((position, number)) = first
            && number > base + 1
        {
            gaps.push((after, position - 1));
        }
        // Its last number should reach the number of the next control
        // change after the range, less one, or the space's count where the
        // range reaches the head. A full answer is bounded by `limit`
        // instead, and its caller asks again after its last position.
        if !full {
            let expected = match next_number(aws, space, until).await? {
                Some(number) => number - 1,
                None => count,
            };
            let (from, held) = match last {
                Some((position, number)) => (position, number),
                None => (after, base),
            };
            if held < expected {
                gaps.push((from, until));
            }
        }
    }
    for (from, to) in gaps {
        for entry in log_range(aws, space, from, to, u32::MAX).await? {
            let (position, frame) = (entry.position, Frame::Inline(entry.frame.clone()));
            rows.insert(position, (entry, frame));
        }
    }
    let rows: Vec<(Entry, Frame)> = rows.into_values().take(limit).collect();
    with_frames(aws, rows).await
}

/// The control changes of `space` in `(after, until]` from the log, read
/// consistently, at most `limit`: what the backend did before the index,
/// and what closes a gap in it.
async fn log_range(
    aws: &Aws,
    space: SpaceId,
    after: Position,
    until: Position,
    limit: u32,
) -> Result<Vec<Entry>, StoreError> {
    read::read(aws, space, after, limit, read::Filter::ControlsUntil(until)).await
}

/// The count of `space`'s control changes from its head item, read
/// consistently; none when the space has no count, which a log written
/// before the numbers has until the backfill numbers it.
async fn head_count(aws: &Aws, space: SpaceId) -> Result<Option<u64>, StoreError> {
    let out = aws
        .db
        .get_item()
        .table_name(&aws.names.spaces)
        .key("space", b(&space.0))
        .consistent_read(true)
        .send()
        .await
        .map_err(failed("read a control count"))?;
    Ok(out.item.as_ref().and_then(|item| number(item, COUNT)))
}

/// The control entries of `(after, until]` the index holds, in position
/// order, each with its control number, at most `limit`.
async fn index_range(
    aws: &Aws,
    space: SpaceId,
    after: Position,
    until: Position,
    limit: usize,
) -> Result<Vec<(Entry, Frame, Option<u64>)>, StoreError> {
    let mut rows = Vec::new();
    let mut start: Option<Item> = None;
    while rows.len() < limit {
        let out = query(aws, space)
            .key_condition_expression("#space = :space AND #sort BETWEEN :from AND :until")
            .expression_attribute_values(":from", n(after.saturating_add(1)))
            .expression_attribute_values(":until", n(until))
            .limit((limit - rows.len()).min(1000) as i32)
            .set_exclusive_start_key(start.take())
            .send()
            .await
            .map_err(failed("read the control-only index"))?;
        for item in out.items() {
            let (entry, _, frame) = row(item)?;
            rows.push((entry, frame, number(item, NUMBER)));
        }
        match out.last_evaluated_key {
            Some(key) if !key.is_empty() => start = Some(key),
            _ => break,
        }
    }
    rows.truncate(limit);
    Ok(rows)
}

/// The control number of the first control change of `space` after
/// `until` that the index holds; none when it holds none.
async fn next_number(
    aws: &Aws,
    space: SpaceId,
    until: Position,
) -> Result<Option<u64>, StoreError> {
    let out = query(aws, space)
        .key_condition_expression("#space = :space AND #sort > :until")
        .expression_attribute_values(":until", n(until))
        .limit(1)
        .send()
        .await
        .map_err(failed("read the control-only index"))?;
    Ok(out.items().first().and_then(|item| number(item, NUMBER)))
}

/// The control number of the last control change of `space` at or before
/// `after` that the index holds; none when it holds none.
async fn number_before(
    aws: &Aws,
    space: SpaceId,
    after: Position,
) -> Result<Option<u64>, StoreError> {
    if after == 0 {
        return Ok(Some(0));
    }
    let out = query(aws, space)
        .key_condition_expression("#space = :space AND #sort <= :after")
        .expression_attribute_values(":after", n(after))
        .scan_index_forward(false)
        .limit(1)
        .send()
        .await
        .map_err(failed("read the control-only index"))?;
    Ok(out.items().first().and_then(|item| number(item, NUMBER)))
}

/// A query on the control-only index of `space`.
fn query(
    aws: &Aws,
    space: SpaceId,
) -> aws_sdk_dynamodb::operation::query::builders::QueryFluentBuilder {
    aws.db
        .query()
        .table_name(&aws.names.log)
        .index_name(CONTROLS_INDEX)
        .expression_attribute_names("#space", "space")
        .expression_attribute_names("#sort", SORT_KEY)
        .expression_attribute_values(":space", b(&space.0))
}
