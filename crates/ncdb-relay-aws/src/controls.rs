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

use aws_sdk_dynamodb::types::AttributeValue;
use ncdb_core::ids::SpaceId;
use ncdb_relay::store::{Entry, Position, StoreError};

use crate::Aws;
use crate::item::{Item, b, failed, n};
use crate::read::{self, Frame, row, with_frames};

mod backfill;
pub use backfill::{IndexOutcome, IndexRun, mark_done, run};
pub(crate) use backfill::{head_item, indexed};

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
