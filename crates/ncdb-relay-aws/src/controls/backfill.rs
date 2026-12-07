//! The backfill of the control-only index (NOC-660) and of its control
//! numbers (NOC-833 Q1): a `log` table written before them holds control
//! items with no `control_position` and no `control_number`, and spaces
//! with no count, which [`run`] gives them in bounded runs, as the orphan
//! sweep runs (NOC-293).
//!
//! It walks the spaces of `spaces`, and each space's control items in log
//! order, so that each space's numbers are dense and follow its log. A
//! space's count goes on its head item last, on the condition that the
//! head has not moved since the walk read it, so an append that lands
//! during the walk cannot leave the count short of the numbers: an append
//! to a space that holds no count writes no numbers of its own. The cursor
//! and whether the backfill is done are one reserved item in `spaces`,
//! under [`INDEX_ITEM`](crate::INDEX_ITEM).
//!
//! Until a run completes, `keys` reads the log the old way, and a space
//! with no count is read from the log in any case, so a relay whose
//! backfill stopped halfway answers as before. A run does nothing while
//! the index is missing or still being built. Tables made by
//! [`crate::schema::create`] are new and empty, so it marks them done.

use std::collections::HashMap;
use std::sync::atomic::Ordering;

use aws_sdk_dynamodb::types::AttributeValue;
use ncdb_core::change::Kind;
use ncdb_core::ids::SpaceId;
use ncdb_relay::store::{Position, StoreError};

use crate::controls::{CONTROLS_INDEX, number};
use crate::item::{ATTEMPTS, Item, b, failed, get_bool, n};
use crate::schema::attr;
use crate::sweep::SweepBudget;
use crate::{Aws, INDEX_ITEM};

/// The items a backfill's `Scan` reads per page, so that a run checks its
/// budget often.
const SCAN_PAGE: i32 = 100;

/// How a run of the backfill ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexOutcome {
    /// The budget was spent; the next run continues where this one stopped.
    Paused,
    /// The run reached the end of `spaces`: every space is numbered and
    /// counted, the backfill is done, and `keys` reads through the index
    /// from now on.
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
        .key(attr::SPACE, b(INDEX_ITEM))
        .consistent_read(true)
        .send()
        .await
        .map_err(failed("read the backfill's cursor"))?;
    let Some(item) = out.item else {
        return Ok(Cursor::default());
    };
    let start = item
        .get(attr::START_SPACE)
        .map(|space| HashMap::from([(attr::SPACE.to_owned(), space.clone())]));
    let walk = match item.get(attr::AT_SPACE) {
        Some(AttributeValue::B(bytes)) => {
            <[u8; 16]>::try_from(bytes.as_ref()).ok().map(|space| Walk {
                space: SpaceId(space),
                position: number(&item, attr::AT_POSITION).unwrap_or(0),
                number: number(&item, attr::AT_NUMBER).unwrap_or(0),
            })
        }
        _ => None,
    };
    Ok(Cursor {
        done: get_bool(&item, attr::DONE),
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
        .item(attr::SPACE, b(INDEX_ITEM))
        .item(attr::DONE, AttributeValue::Bool(cursor.done));
    if let Some(value) = cursor
        .start
        .as_ref()
        .and_then(|start| start.get(attr::SPACE))
    {
        put = put.item(attr::START_SPACE, value.clone());
    }
    if let Some(walk) = &cursor.walk {
        put = put
            .item(attr::AT_SPACE, b(&walk.space.0))
            .item(attr::AT_POSITION, n(walk.position))
            .item(attr::AT_NUMBER, n(walk.number));
    }
    put.send()
        .await
        .map_err(failed("store the backfill's cursor"))?;
    Ok(())
}

/// Marks the backfill done in the table `spaces`: for new tables, which
/// hold no item yet, and once a run completes.
pub async fn mark_done(db: &aws_sdk_dynamodb::Client, spaces: &str) -> Result<(), StoreError> {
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
            .expression_attribute_names("#head", attr::HEAD)
            .projection_expression("#space")
            .expression_attribute_names("#space", attr::SPACE)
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
    match item.get(attr::SPACE) {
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
        if walk.position == 0 && number(&item, attr::CONTROLS).is_some() {
            return Ok(None);
        }
        let head = match number(&item, attr::HEAD) {
            Some(head) => head,
            None => return Ok(None),
        };
        while walk.position < head {
            if budget.spent(run.visited) {
                return Ok(Some(walk));
            }
            let page = control_keys(aws, walk.space, walk.position, head).await?;
            for position in page.keys {
                if budget.spent(run.visited) {
                    return Ok(Some(walk));
                }
                run.visited += 1;
                walk.number += 1;
                number_item(aws, walk.space, position, walk.number).await?;
                run.indexed += 1;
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
pub(crate) async fn head_item(aws: &Aws, space: SpaceId) -> Result<Option<Item>, StoreError> {
    let out = aws
        .db
        .get_item()
        .table_name(&aws.names.spaces)
        .key(attr::SPACE, b(&space.0))
        .consistent_read(true)
        .send()
        .await
        .map_err(failed("read a head"))?;
    Ok(out.item)
}

/// One page of the positions of `space`'s control items in `(after,
/// until]`, in log order. Read from the log, consistently, with no frame.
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
        .projection_expression("#position")
        .expression_attribute_names("#space", attr::SPACE)
        .expression_attribute_names("#position", attr::POSITION)
        .expression_attribute_names("#kind", attr::KIND)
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
        if let Some(position) = number(item, attr::POSITION) {
            keys.push(position);
        }
    }
    // The last position the query looked at, which a page the filter
    // emptied of sealed changes still moved on to.
    let looked = out
        .last_evaluated_key
        .as_ref()
        .and_then(|key| number(key, attr::POSITION));
    Ok(Page { keys, looked })
}

/// One page of a walk over a space's control items: the control items it
/// held, and the last position the query looked at.
struct Page {
    keys: Vec<Position>,
    looked: Option<Position>,
}

/// Gives the control item at `position` of `space` its index entry and
/// control `number`, whatever it held before: a space the walk numbers
/// holds no count, so its appends give no numbers of their own, and a
/// number left from before the space lost its count (the rollback of
/// `docs/relay-deploy.md`) must not be followed, since the appends in
/// between carry none.
async fn number_item(
    aws: &Aws,
    space: SpaceId,
    position: Position,
    number: u64,
) -> Result<(), StoreError> {
    aws.db
        .update_item()
        .table_name(&aws.names.log)
        .key(attr::SPACE, b(&space.0))
        .key(attr::POSITION, n(position))
        .update_expression("SET #sort = #position, #number = :number")
        .condition_expression("attribute_exists(#position)")
        .expression_attribute_names("#sort", attr::CONTROL_POSITION)
        .expression_attribute_names("#position", attr::POSITION)
        .expression_attribute_names("#number", attr::CONTROL_NUMBER)
        .expression_attribute_values(":number", n(number))
        .send()
        .await
        .map_err(failed("number a control item"))?;
    Ok(())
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
        .key(attr::SPACE, b(&space.0))
        .update_expression("SET #controls = :count")
        .condition_expression("#head = :head AND attribute_not_exists(#controls)")
        .expression_attribute_names("#head", attr::HEAD)
        .expression_attribute_names("#controls", attr::CONTROLS)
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
