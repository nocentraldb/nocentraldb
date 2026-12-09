//! The control-only index of `log` (NOC-660): the global secondary index
//! [`CONTROLS_INDEX`], keyed by space id and `control_position`, which only
//! a control item carries, so that the index holds the control items
//! alone, every attribute projected. `keys` reads a space's control changes
//! through it (`RelayStore::read_controls_until`), and so do the relay's own
//! checks (`RelayStore::read_controls`, NOC-831), instead of reading every
//! item of the log's range and filtering out the sealed ones: a cold Lambda
//! container rebuilds a space's membership from about its control items.
//!
//! **Control numbers** (NOC-833 Q1). DynamoDB reads a global secondary
//! index only eventually consistent, so the index may lack a control change
//! the log holds. Every control item therefore also carries its dense
//! control number per space, and each space's head item counts them, both
//! written in the append's own transaction. A read sees from the numbers
//! and the count where the index lags and reads the missing range from the
//! log consistently, so it holds every control change of its range. A
//! `keys` read first reads the index once more after a short pause
//! ([`read_until`]); a read for the relay's own checks reads the log at
//! once ([`read_after`]).
//!
//! **The backfill** of a log written before the index and its numbers is
//! in [`backfill`].

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use aws_sdk_dynamodb::types::AttributeValue;
use ncdb_core::ids::SpaceId;
use ncdb_relay::store::{Entry, Position, StoreError};

use crate::Aws;
use crate::item::{Item, b, failed, n};
use crate::read::{self, Frame, row, with_frames};
use crate::schema::attr;

mod backfill;
pub use backfill::{IndexOutcome, IndexRun, mark_done, run};
pub(crate) use backfill::{head_item, indexed};

/// The name of `log`'s control-only index.
pub use crate::schema::index::CONTROLS as CONTROLS_INDEX;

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
        .filter(|i| i.contains_key(attr::HEAD))
    else {
        return Ok(Some(Count::New));
    };
    Ok(Some(match number(&item, attr::CONTROLS) {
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
    read_range(aws, space, after, until, limit, Lag::ReadAgain).await
}

/// The control entries of `space` after `after`, at most `limit`, for the
/// relay's own checks (NOC-831): read as [`read_until`] reads them, with
/// no end to the range, so a cold start reads about the control items it
/// returns instead of every item of the space's log. Where the numbers
/// show the index lags, it reads the missing range from the log at once:
/// the index lags only behind the newest appends, which a check usually
/// asks for, so a second read of the index would only add its pause.
pub async fn read_after(
    aws: &Aws,
    space: SpaceId,
    after: Position,
    limit: u32,
) -> Result<Vec<Entry>, StoreError> {
    read_range(aws, space, after, Position::MAX, limit, Lag::ReadLog).await
}

/// What a read does where the numbers show the index lags.
#[derive(Clone, Copy)]
enum Lag {
    /// Reads the index once more after [`RETRY_AFTER`], then the log.
    ReadAgain,
    /// Reads the log.
    ReadLog,
}

/// The control entries of `space` in `(after, until]`, at most `limit`:
/// what a chunk before kept, then the index and the log's missing ranges.
async fn read_range(
    aws: &Aws,
    space: SpaceId,
    after: Position,
    until: Position,
    limit: u32,
    lag: Lag,
) -> Result<Vec<Entry>, StoreError> {
    // DynamoDB refuses a `BETWEEN` whose low end is above its high end.
    if after >= until || limit == 0 {
        return Ok(Vec::new());
    }
    let limit = limit as usize;
    // The rest of a range an earlier chunk of the same answer read from
    // the log: it is served from there, without the index or the log, up
    // to where that chunk had read the range in full, and the index then
    // goes on after it.
    if let Some((mut rows, next)) = aws.carry.take(space, after, until, limit) {
        if let Some(from) = next {
            rows.extend(read_fresh(aws, space, from, until, limit - rows.len(), lag).await?);
        }
        return with_frames(aws, rows).await;
    }
    let rows = read_fresh(aws, space, after, until, limit, lag).await?;
    with_frames(aws, rows).await
}

/// [`read_range`] without a kept rest: the index, a second read where it
/// lags and `lag` asks for one, and the log's missing ranges. The entries come with their frames
/// still to load.
async fn read_fresh(
    aws: &Aws,
    space: SpaceId,
    after: Position,
    until: Position,
    limit: usize,
    lag: Lag,
) -> Result<Vec<(Entry, Frame)>, StoreError> {
    if after >= until || limit == 0 {
        return Ok(Vec::new());
    }
    let unindexed = |rows: Vec<Entry>| {
        rows.into_iter()
            .map(|entry| {
                let frame = Frame::Inline(entry.frame.clone());
                (entry, frame)
            })
            .collect()
    };
    let mut pass = match index_pass(aws, space, after, until, limit).await? {
        Some(pass) => pass,
        // A space of a log written before the numbers: the log itself, as
        // before the index, which is consistent.
        None => {
            return Ok(unindexed(
                log_range(aws, space, after, until, limit as u32).await?,
            ));
        }
    };
    // An index that lags under normal conditions catches up within a
    // fraction of a second, and a read of the log's missing range can cost
    // as much as the read the index saves: the index is read once more
    // first.
    if !pass.gaps.is_empty() && matches!(lag, Lag::ReadAgain) {
        tokio::time::sleep(RETRY_AFTER).await;
        aws.probe.retried().await;
        pass = match index_pass(aws, space, after, until, limit).await? {
            Some(pass) => pass,
            None => {
                return Ok(unindexed(
                    log_range(aws, space, after, until, limit as u32).await?,
                ));
            }
        };
    }
    let end = pass.end;
    let mut rows = pass.rows;
    let read_log = !pass.gaps.is_empty();
    for (from, to) in pass.gaps {
        let read = log_range(aws, space, from, to, u32::MAX).await?;
        aws.probe.read_log(read.len());
        for entry in read {
            let (position, frame) = (entry.position, Frame::Inline(entry.frame.clone()));
            rows.insert(position, (entry, frame));
        }
    }
    let mut rows: Vec<(Entry, Frame)> = rows.into_values().collect();
    let rest = rows.split_off(rows.len().min(limit));
    // The rows hold every control change of `(after, end]`. What the log
    // gave past `limit` is kept for the next chunk of the same answer,
    // which asks after the last position this one returns, with `end`:
    // the next chunk takes the rest and goes on from the index after
    // `end`, so it neither finds the same lag again nor reads a log
    // position twice. An empty rest is kept too.
    if read_log && let Some((last, _)) = rows.last() {
        aws.carry.keep(space, last.position, end, until, rest);
    }
    Ok(rows)
}

/// What a chunk that read the log keeps of its range for the next chunk
/// of the same answer: the entries past its `limit`, and where that chunk
/// will ask from. A request that does not continue it drops it, and so
/// does time: an answer reads its chunks one after the other at once.
#[derive(Default)]
pub(crate) struct Carry {
    held: Mutex<Option<Held>>,
}

struct Held {
    space: SpaceId,
    after: Position,
    /// The chunk that kept it had read every control change up to here:
    /// `until`, or the last position its index read returned when that
    /// read was full.
    end: Position,
    until: Position,
    rest: std::collections::VecDeque<(Entry, Frame)>,
    at: std::time::Instant,
}

/// The entries a read takes of a kept rest, and the position after which
/// it goes on, if any.
type Taken = (Vec<(Entry, Frame)>, Option<Position>);

/// How long a kept rest serves the next chunk.
const CARRY_FOR: std::time::Duration = std::time::Duration::from_secs(5);

impl Carry {
    fn keep(
        &self,
        space: SpaceId,
        after: Position,
        end: Position,
        until: Position,
        rest: Vec<(Entry, Frame)>,
    ) {
        let held = Held {
            space,
            after,
            end,
            until,
            rest: rest.into(),
            at: std::time::Instant::now(),
        };
        *self.held.lock().unwrap_or_else(|e| e.into_inner()) = Some(held);
    }

    /// The next `limit` entries of the rest a chunk kept, when this read
    /// continues it: the same space and range end, from where that chunk
    /// stopped; and, when the rest runs out before `limit` short of the
    /// range's end, the position after which the read goes on.
    fn take(
        &self,
        space: SpaceId,
        after: Position,
        until: Position,
        limit: usize,
    ) -> Option<Taken> {
        let mut guard = self.held.lock().unwrap_or_else(|e| e.into_inner());
        let mut held = guard.take()?;
        let continues = held.space == space
            && held.after == after
            && held.until == until
            && held.at.elapsed() < CARRY_FOR;
        if !continues {
            return None;
        }
        let taken: Vec<(Entry, Frame)> = (0..limit).map_while(|_| held.rest.pop_front()).collect();
        // A chunk that took `limit` entries leaves the next one to ask
        // again, also when nothing is left, so that it ends the range or
        // goes on after `end`.
        if taken.len() == limit
            && let Some((last, _)) = taken.last()
        {
            held.after = last.position;
            *guard = Some(held);
            return Some((taken, None));
        }
        let next = (held.end < until).then_some(held.end);
        Some((taken, next))
    }
}

/// A hook a test runs between the two reads of the index.
pub(crate) type RetryHook = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

/// What a test watches of the reads of the index: how often it was read a
/// second time and how many log ranges filled a gap, and a hook between
/// the two reads, which lets a test have the index catch up.
#[derive(Default)]
pub(crate) struct Probe {
    retries: AtomicU64,
    log_reads: AtomicU64,
    log_entries: AtomicU64,
    log_scanned: AtomicU64,
    hook: Mutex<Option<RetryHook>>,
}

impl Probe {
    pub(crate) fn set_hook(&self, hook: RetryHook) {
        *self.hook.lock().unwrap_or_else(|e| e.into_inner()) = Some(hook);
    }

    pub(crate) fn retries(&self) -> u64 {
        self.retries.load(Ordering::Relaxed)
    }

    pub(crate) fn log_reads(&self) -> u64 {
        self.log_reads.load(Ordering::Relaxed)
    }

    pub(crate) fn log_entries(&self) -> u64 {
        self.log_entries.load(Ordering::Relaxed)
    }

    pub(crate) fn log_scanned(&self) -> u64 {
        self.log_scanned.load(Ordering::Relaxed)
    }

    /// Counts the `log` items a `Query` on the log scanned.
    pub(crate) fn scanned_log(&self, items: i32) {
        self.log_scanned
            .fetch_add(u64::try_from(items).unwrap_or(0), Ordering::Relaxed);
    }

    async fn retried(&self) {
        self.retries.fetch_add(1, Ordering::Relaxed);
        let hook = self.hook.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(hook) = hook {
            hook().await;
        }
    }

    fn read_log(&self, entries: usize) {
        self.log_reads.fetch_add(1, Ordering::Relaxed);
        self.log_entries
            .fetch_add(entries as u64, Ordering::Relaxed);
    }
}

/// How long a read waits before it reads the index again, when the
/// numbers showed it lags.
const RETRY_AFTER: std::time::Duration = std::time::Duration::from_millis(100);

/// One read of the index for `(after, until]`: the control entries it
/// holds, and the ranges of the log its numbers show it lacks.
struct Pass {
    rows: BTreeMap<Position, (Entry, Frame)>,
    gaps: Vec<(Position, Position)>,
    /// The last position up to which the rows and gaps cover the range:
    /// `until`, or the last position the index returned when it returned
    /// `limit` entries, past which the read did not look.
    end: Position,
}

/// Reads the index for `(after, until]`, at most `limit` entries, and
/// finds from the control numbers and the space's count where it lags
/// (NOC-833 Q1): a number missing between two it holds; a first number
/// that does not follow the number of the last control change at or
/// before `after`; or, unless the answer is full, a last number short of
/// the number the next control change carries, less one, or short of the
/// count where no control change follows. None when the space has no
/// count.
async fn index_pass(
    aws: &Aws,
    space: SpaceId,
    after: Position,
    until: Position,
    limit: usize,
) -> Result<Option<Pass>, StoreError> {
    let Some(count) = head_count(aws, space).await? else {
        return Ok(None);
    };
    let indexed = index_range(aws, space, after, until, limit).await?;
    let full = indexed.len() >= limit;
    let mut rows: BTreeMap<Position, (Entry, Frame)> = BTreeMap::new();
    // A range the read cannot rule out is read from the log: a number the
    // index does not carry, which only a half-numbered log holds, makes
    // the whole range one of them.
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
        return Ok(Some(Pass {
            rows,
            gaps,
            end: until,
        }));
    }
    // The number of the last control change at or before `after`: the
    // range's own numbers follow on it. An index that does not hold that
    // change either leaves it unknown, and 0 then makes the read ask the
    // log.
    let base = number_before(aws, space, after).await?.unwrap_or(0);
    if let Some((position, number)) = first
        && number > base + 1
    {
        gaps.push((after, position - 1));
    }
    // A full answer is bounded by `limit` instead, and its caller asks
    // again after its last position.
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
    let end = match (full, last) {
        (true, Some((position, _))) => position,
        _ => until,
    };
    Ok(Some(Pass { rows, gaps, end }))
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
        .key(attr::SPACE, b(&space.0))
        .consistent_read(true)
        .send()
        .await
        .map_err(failed("read a control count"))?;
    Ok(out
        .item
        .as_ref()
        .and_then(|item| number(item, attr::CONTROLS)))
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
            rows.push((entry, frame, number(item, attr::CONTROL_NUMBER)));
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
    Ok(out
        .items()
        .first()
        .and_then(|item| number(item, attr::CONTROL_NUMBER)))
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
    Ok(out
        .items()
        .first()
        .and_then(|item| number(item, attr::CONTROL_NUMBER)))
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
        .expression_attribute_names("#space", attr::SPACE)
        .expression_attribute_names("#sort", attr::CONTROL_POSITION)
        .expression_attribute_values(":space", b(&space.0))
}
