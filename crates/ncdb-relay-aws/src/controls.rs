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

use std::collections::HashMap;
use std::sync::atomic::Ordering;

use aws_sdk_dynamodb::types::AttributeValue;
use ncdb_core::change::Kind;
use ncdb_core::ids::SpaceId;
use ncdb_relay::store::{Entry, Position, StoreError};

use crate::item::{Item, b, failed, get_bool, n};
use crate::read::{Frame, row, with_frames};
use crate::sweep::SweepBudget;
use crate::{Aws, INDEX_ITEM};

/// The name of `log`'s control-only index.
pub const CONTROLS_INDEX: &str = "controls";

/// The attribute that only a control item carries, its position: the sort
/// key of [`CONTROLS_INDEX`].
pub(crate) const SORT_KEY: &str = "control_position";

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
    start: Option<Item>,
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
    let start = match (item.get("start_space"), item.get("start_position")) {
        (Some(space), Some(position)) => Some(HashMap::from([
            ("space".to_owned(), space.clone()),
            ("position".to_owned(), position.clone()),
        ])),
        _ => None,
    };
    Ok(Cursor {
        done: get_bool(&item, "done"),
        start,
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
    if let Some(start) = &cursor.start {
        for (name, at) in [("space", "start_space"), ("position", "start_position")] {
            if let Some(value) = start.get(name) {
                put = put.item(at, value.clone());
            }
        }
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

/// One bounded run of the backfill: it gives the control items of `log`
/// that lack it their `control_position`, from where the last run stopped,
/// until `budget` is spent or the `Scan` ends.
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
    loop {
        let out = aws
            .db
            .scan()
            .table_name(&aws.names.log)
            .filter_expression("#kind = :control AND attribute_not_exists(#sort)")
            .expression_attribute_names("#kind", "kind")
            .expression_attribute_names("#sort", SORT_KEY)
            .expression_attribute_values(":control", n(Kind::CONTROL.0))
            .projection_expression("#space, #position")
            .expression_attribute_names("#space", "space")
            .expression_attribute_names("#position", "position")
            .limit(SCAN_PAGE)
            .set_exclusive_start_key(start.clone())
            .send()
            .await
            .map_err(failed("scan the log"))?;
        for item in out.items() {
            if budget.spent(run.visited) {
                run.outcome = IndexOutcome::Paused;
                save(aws, &Cursor { done: false, start }).await?;
                return Ok(run);
            }
            run.visited += 1;
            if index(aws, item).await? {
                run.indexed += 1;
            }
            start = Some(item.clone());
        }
        match out.last_evaluated_key {
            Some(key) if !key.is_empty() => start = Some(key),
            _ => break,
        }
    }
    mark_done(&aws.db, &aws.names.spaces).await?;
    aws.indexed.store(true, Ordering::Relaxed);
    Ok(run)
}

/// Gives the control item `key` names its `control_position`, if it is
/// still there and lacks it. Whether it did.
async fn index(aws: &Aws, key: &Item) -> Result<bool, StoreError> {
    let result = aws
        .db
        .update_item()
        .table_name(&aws.names.log)
        .set_key(Some(key.clone()))
        .update_expression("SET #sort = #position")
        .condition_expression("attribute_exists(#position) AND attribute_not_exists(#sort)")
        .expression_attribute_names("#sort", SORT_KEY)
        .expression_attribute_names("#position", "position")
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
        Err(error) => Err(failed("index a control item")(error)),
    }
}

/// The control entries of `space` in `(after, until]`, at most `limit`,
/// read through the index.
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
    let limit = limit as usize;
    let mut rows: Vec<(Entry, Frame)> = Vec::new();
    let mut start: Option<Item> = None;
    while rows.len() < limit {
        let out = aws
            .db
            .query()
            .table_name(&aws.names.log)
            .index_name(CONTROLS_INDEX)
            .key_condition_expression("#space = :space AND #sort BETWEEN :from AND :until")
            .expression_attribute_names("#space", "space")
            .expression_attribute_names("#sort", SORT_KEY)
            .expression_attribute_values(":space", b(&space.0))
            .expression_attribute_values(":from", n(after.saturating_add(1)))
            .expression_attribute_values(":until", n(until))
            .limit((limit - rows.len()).min(1000) as i32)
            .set_exclusive_start_key(start.take())
            .send()
            .await
            .map_err(failed("read the control-only index"))?;
        for item in out.items() {
            let (entry, _, frame) = row(item)?;
            rows.push((entry, frame));
        }
        match out.last_evaluated_key {
            Some(key) if !key.is_empty() => start = Some(key),
            _ => break,
        }
    }
    rows.truncate(limit);
    with_frames(aws, rows).await
}
