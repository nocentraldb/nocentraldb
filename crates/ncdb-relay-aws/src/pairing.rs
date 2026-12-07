//! The pairing mailbox on AWS (RFC 0019, "In the backend"): one table,
//! `pairing`, partitioned by the account's identity, PK `identity`, SK
//! `item`, both binary, with the TTL attribute `ttl`. Under an identity:
//!
//! - `record`: its mailbox record, as `number` and `record`.
//! - `mailbox`: the open requests and waits it holds, as the map `open`
//!   from each id in hex to its until, and a `version` that every write of
//!   it raises.
//! - `p` and the 16-byte request id: a request or a wait, with `member`,
//!   `posted_at`, `until`, `wait`, `sealed`, `state` and `answer`.
//!
//! Two more kinds of item find a pairing by what the relay knows of it,
//! each under a partition key of its own length or sort key:
//!
//! - the 16-byte request id with SK `id`: the identity it was posted to, as
//!   `owner`, so that `pairing-status` and `withdraw-pairing` find it;
//! - the 32-byte member id with SK `member`: the member's open one, as
//!   `id` and `until`, so that a member holds one open anywhere.
//!
//! Opening one is one `TransactWriteItems` of four puts: the member's item,
//! on the condition that it holds none that has not lapsed; the mailbox,
//! on the condition that its version is the one read when it counted fewer
//! than eight; the pairing; and its id. Closing one updates the pairing on
//! the condition that it is open, and in the same transaction takes it out
//! of the mailbox and deletes the member's item. A transaction a conflict
//! or a stale read cancelled goes again after it reads anew.
//!
//! Each of these items carries a `ttl` a second past its until, so
//! DynamoDB deletes what nobody else did, within days, not at once. Until
//! then, every read treats an item past its until as gone, and
//! [`sweep`] deletes it.

use std::collections::HashMap;

use aws_sdk_dynamodb::operation::transact_write_items::TransactWriteItemsError;
use aws_sdk_dynamodb::types::{AttributeValue, Delete, Put, TransactWriteItem, Update};
use ncdb_core::ids::MemberId;
use ncdb_relay::store::StoreError;
use ncdb_relay::store::pairing::{
    Close, Lapsed, MAILBOX_PLACES, NewPairing, Opened, Pairing, PairingState, RequestId,
    StoredRecord,
};

use crate::Aws;
use crate::item::{self, ATTEMPTS, Item, b, failed, get_b, get_bool, get_id, get_n, n, ttl};
use crate::schema::attr;

/// The table's name in store errors.
const TABLE: &str = "pairing";

/// The sort key of an identity's mailbox record.
const RECORD: &[u8] = b"record";
/// The sort key of an identity's open requests and waits.
const MAILBOX: &[u8] = b"mailbox";
/// The sort key of a request id's owner.
const ID: &[u8] = b"id";
/// The sort key of a member's open request or wait.
const MEMBER: &[u8] = b"member";

/// `state`: neither answered nor declined.
const OPEN: u64 = 0;
/// `state`: answered, with the sealed answer as `answer`.
const ANSWERED: u64 = 1;
/// `state`: declined.
const DECLINED: u64 = 2;

/// The sort key of a request or a wait: `p` and its id.
fn pairing_key(id: RequestId) -> Vec<u8> {
    let mut key = vec![b'p'];
    key.extend_from_slice(&id.0);
    key
}

/// A transaction item that could not be built.
fn built(e: impl std::fmt::Display) -> StoreError {
    StoreError(format!("pairing: a transaction item: {e}"))
}

/// An item of the table, read consistently.
async fn get(aws: &Aws, partition: &[u8], sort: &[u8]) -> Result<Option<Item>, StoreError> {
    let out = aws
        .db
        .get_item()
        .table_name(&aws.names.pairing)
        .key(attr::IDENTITY, b(partition))
        .key(attr::ITEM, b(sort))
        .consistent_read(true)
        .send()
        .await
        .map_err(failed("read the pairing table"))?;
    Ok(out.item)
}

/// A request or a wait from its item.
fn pairing(item: &Item) -> Result<Pairing, StoreError> {
    let state = match get_n(item, TABLE, attr::STATE)? {
        OPEN => PairingState::Open,
        ANSWERED => PairingState::Answered(get_b(item, TABLE, attr::ANSWER)?),
        DECLINED => PairingState::Declined,
        _ => return Err(StoreError("a stored pairing has no valid state".into())),
    };
    Ok(Pairing {
        id: RequestId(get_id(item, TABLE, attr::ID)?),
        identity: get_id(item, TABLE, attr::IDENTITY)?,
        member: MemberId(get_id(item, TABLE, attr::MEMBER)?),
        posted_at: get_n(item, TABLE, attr::POSTED_AT)?,
        until: get_n(item, TABLE, attr::UNTIL)?,
        wait: get_bool(item, attr::WAIT),
        sealed: item
            .contains_key(attr::SEALED)
            .then(|| get_b(item, TABLE, attr::SEALED))
            .transpose()?,
        state,
    })
}

/// The request or wait of `id` under `identity`, lapsed or not.
async fn stored(
    aws: &Aws,
    identity: &[u8; 32],
    id: RequestId,
) -> Result<Option<Pairing>, StoreError> {
    get(aws, identity, &pairing_key(id))
        .await?
        .as_ref()
        .map(pairing)
        .transpose()
}

/// The identity `id` was posted to, if its item is still there.
async fn owner(aws: &Aws, id: RequestId) -> Result<Option<[u8; 32]>, StoreError> {
    get(aws, &id.0, ID)
        .await?
        .map(|item| get_id(&item, TABLE, attr::OWNER))
        .transpose()
}

pub async fn mailbox_record(
    aws: &Aws,
    identity: [u8; 32],
) -> Result<Option<StoredRecord>, StoreError> {
    get(aws, &identity, RECORD)
        .await?
        .map(|item| {
            Ok(StoredRecord {
                number: get_n(&item, TABLE, attr::NUMBER)?,
                bytes: get_b(&item, TABLE, attr::RECORD)?,
            })
        })
        .transpose()
}

pub async fn put_mailbox_record(
    aws: &Aws,
    identity: [u8; 32],
    record: StoredRecord,
) -> Result<bool, StoreError> {
    let result = aws
        .db
        .put_item()
        .table_name(&aws.names.pairing)
        .item(attr::IDENTITY, b(&identity))
        .item(attr::ITEM, b(RECORD))
        .item(attr::NUMBER, n(record.number))
        .item(attr::RECORD, b(&record.bytes))
        .condition_expression("attribute_not_exists(#number) OR #number < :number")
        .expression_attribute_names("#number", attr::NUMBER)
        .expression_attribute_values(":number", n(record.number))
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
        Err(error) => Err(failed("put a mailbox record")(error)),
    }
}

/// The open ones an identity's mailbox holds, by id in hex, with their
/// until, and the mailbox's version: none when it has no item.
struct Mailbox {
    open: HashMap<String, u64>,
    version: Option<u64>,
}

async fn mailbox(aws: &Aws, identity: &[u8; 32]) -> Result<Mailbox, StoreError> {
    let Some(item) = get(aws, identity, MAILBOX).await? else {
        return Ok(Mailbox {
            open: HashMap::new(),
            version: None,
        });
    };
    let open = match item.get(attr::OPEN) {
        Some(AttributeValue::M(map)) => map
            .iter()
            .map(|(id, until)| match until {
                AttributeValue::N(until) => until
                    .parse()
                    .map(|until| (id.clone(), until))
                    .map_err(|_| StoreError("a mailbox holds no valid until".into())),
                _ => Err(StoreError("a mailbox holds no valid until".into())),
            })
            .collect::<Result<_, _>>()?,
        _ => HashMap::new(),
    };
    Ok(Mailbox {
        open,
        version: Some(get_n(&item, TABLE, attr::VERSION)?),
    })
}

/// What a cancelled transaction says: the code of each of its items.
enum Sent {
    Done,
    Cancelled(Vec<String>),
}

/// Sends a transaction once. A cancellation is returned with its codes;
/// throttling and a transaction in progress count as a conflict.
async fn send(
    aws: &Aws,
    step: &'static str,
    items: Vec<TransactWriteItem>,
) -> Result<Sent, StoreError> {
    let result = aws
        .db
        .transact_write_items()
        .set_transact_items(Some(items))
        .send()
        .await;
    let Err(error) = result else {
        return Ok(Sent::Done);
    };
    match error.as_service_error() {
        Some(TransactWriteItemsError::TransactionCanceledException(cancelled)) => {
            Ok(Sent::Cancelled(
                cancelled
                    .cancellation_reasons()
                    .iter()
                    .map(|reason| reason.code().unwrap_or("None").to_owned())
                    .collect(),
            ))
        }
        Some(TransactWriteItemsError::TransactionInProgressException(_))
        | Some(TransactWriteItemsError::ProvisionedThroughputExceededException(_))
        | Some(TransactWriteItemsError::ThrottlingException(_)) => Ok(Sent::Cancelled(Vec::new())),
        _ => Err(failed(step)(error)),
    }
}

/// Whether item `i` of a cancelled transaction failed its condition.
fn condition_failed(codes: &[String], i: usize) -> bool {
    codes
        .get(i)
        .is_some_and(|code| code == "ConditionalCheckFailed")
}

pub async fn open_pairing(aws: &Aws, new: NewPairing, now: u64) -> Result<Opened, StoreError> {
    for attempt in 1..=ATTEMPTS {
        if let Some(held) = get(aws, &new.member.0, MEMBER).await?
            && get_n(&held, TABLE, attr::UNTIL)? > now
        {
            return Ok(Opened::MemberBusy);
        }
        let read = mailbox(aws, &new.identity).await?;
        let mut open: HashMap<String, u64> = read
            .open
            .into_iter()
            .filter(|(_, until)| *until > now)
            .collect();
        if open.len() >= MAILBOX_PLACES {
            let oldest_until = open.values().copied().min().unwrap_or(now);
            return Ok(Opened::MailboxFull { oldest_until });
        }
        open.insert(item::hex(&new.id.0), new.until);
        let items = vec![
            hold_member(aws, &new, now)?,
            put_mailbox(aws, &new.identity, &open, read.version)?,
            put_pairing(aws, &new)?,
            put_id(aws, &new)?,
        ];
        match send(aws, "open a pairing", items).await? {
            Sent::Done => return Ok(Opened::Opened),
            Sent::Cancelled(codes)
                if condition_failed(&codes, 2) || condition_failed(&codes, 3) =>
            {
                return Err(StoreError("open a pairing: its request id is held".into()));
            }
            Sent::Cancelled(_) => item::back_off(attempt).await,
        }
    }
    Err(StoreError(
        "open a pairing: too many conflicts on the mailbox".into(),
    ))
}

/// The member's item, on the condition that it holds no open one that has
/// not lapsed.
fn hold_member(aws: &Aws, new: &NewPairing, now: u64) -> Result<TransactWriteItem, StoreError> {
    let put = Put::builder()
        .table_name(&aws.names.pairing)
        .item(attr::IDENTITY, b(&new.member.0))
        .item(attr::ITEM, b(MEMBER))
        .item(attr::ID, b(&new.id.0))
        .item(attr::UNTIL, n(new.until))
        .item(attr::TTL, ttl(new.until))
        .condition_expression("attribute_not_exists(#until) OR #until <= :now")
        .expression_attribute_names("#until", attr::UNTIL)
        .expression_attribute_values(":now", n(now))
        .build()
        .map_err(built)?;
    Ok(TransactWriteItem::builder().put(put).build())
}

/// The mailbox with `open`, on the condition that its version is still
/// `version`.
fn put_mailbox(
    aws: &Aws,
    identity: &[u8; 32],
    open: &HashMap<String, u64>,
    version: Option<u64>,
) -> Result<TransactWriteItem, StoreError> {
    let last = open.values().copied().max().unwrap_or(0);
    let map = open
        .iter()
        .map(|(id, until)| (id.clone(), n(*until)))
        .collect();
    let put = Put::builder()
        .table_name(&aws.names.pairing)
        .item(attr::IDENTITY, b(identity))
        .item(attr::ITEM, b(MAILBOX))
        .item(attr::OPEN, AttributeValue::M(map))
        .item(attr::VERSION, n(version.map_or(0, |v| v + 1)))
        .item(attr::TTL, ttl(last))
        .expression_attribute_names("#version", attr::VERSION);
    let put = match version {
        None => put.condition_expression("attribute_not_exists(#version)"),
        Some(version) => put
            .condition_expression("#version = :version")
            .expression_attribute_values(":version", n(version)),
    };
    Ok(TransactWriteItem::builder()
        .put(put.build().map_err(built)?)
        .build())
}

/// A new item, on the condition that none is stored under its key.
fn put_new(aws: &Aws, item: Item) -> Result<TransactWriteItem, StoreError> {
    let put = Put::builder()
        .table_name(&aws.names.pairing)
        .set_item(Some(item))
        .condition_expression("attribute_not_exists(#item)")
        .expression_attribute_names("#item", attr::ITEM)
        .build()
        .map_err(built)?;
    Ok(TransactWriteItem::builder().put(put).build())
}

fn put_pairing(aws: &Aws, new: &NewPairing) -> Result<TransactWriteItem, StoreError> {
    let mut item = Item::from([
        (attr::IDENTITY.to_owned(), b(&new.identity)),
        (attr::ITEM.to_owned(), b(&pairing_key(new.id))),
        (attr::ID.to_owned(), b(&new.id.0)),
        (attr::MEMBER.to_owned(), b(&new.member.0)),
        (attr::POSTED_AT.to_owned(), n(new.posted_at)),
        (attr::UNTIL.to_owned(), n(new.until)),
        (
            attr::WAIT.to_owned(),
            AttributeValue::Bool(new.sealed.is_none()),
        ),
        (attr::STATE.to_owned(), n(OPEN)),
        (attr::TTL.to_owned(), ttl(new.until)),
    ]);
    if let Some(sealed) = &new.sealed {
        item.insert(attr::SEALED.to_owned(), b(sealed));
    }
    put_new(aws, item)
}

fn put_id(aws: &Aws, new: &NewPairing) -> Result<TransactWriteItem, StoreError> {
    put_new(
        aws,
        Item::from([
            (attr::IDENTITY.to_owned(), b(&new.id.0)),
            (attr::ITEM.to_owned(), b(ID)),
            (attr::OWNER.to_owned(), b(&new.identity)),
            (attr::TTL.to_owned(), ttl(new.until)),
        ]),
    )
}

pub async fn pairing_of(aws: &Aws, id: RequestId, now: u64) -> Result<Option<Pairing>, StoreError> {
    let Some(identity) = owner(aws, id).await? else {
        return Ok(None);
    };
    Ok(stored(aws, &identity, id).await?.filter(|p| p.until > now))
}

pub async fn open_requests(
    aws: &Aws,
    identity: [u8; 32],
    now: u64,
) -> Result<Vec<Pairing>, StoreError> {
    let query = aws
        .db
        .query()
        .table_name(&aws.names.pairing)
        .key_condition_expression("#identity = :identity AND begins_with(#item, :p)")
        .expression_attribute_names("#identity", attr::IDENTITY)
        .expression_attribute_names("#item", attr::ITEM)
        .expression_attribute_values(":identity", b(&identity))
        .expression_attribute_values(":p", b(b"p"))
        .consistent_read(true);
    let mut pages = query.into_paginator().send();
    let mut open = Vec::new();
    while let Some(page) = pages.next().await {
        let page = page.map_err(failed("read a mailbox"))?;
        for item in page.items() {
            let pairing = pairing(item)?;
            if !pairing.wait && pairing.state == PairingState::Open && pairing.until > now {
                open.push(pairing);
            }
        }
    }
    open.sort_by_key(|p| (p.posted_at, p.id));
    Ok(open)
}

/// The transaction items that take the open `pairing` out of its mailbox
/// and free its member, after its own item.
fn release(aws: &Aws, pairing: &Pairing) -> Result<[TransactWriteItem; 2], StoreError> {
    let mailbox = Update::builder()
        .table_name(&aws.names.pairing)
        .key(attr::IDENTITY, b(&pairing.identity))
        .key(attr::ITEM, b(MAILBOX))
        .update_expression("REMOVE #open.#id ADD #version :one")
        .expression_attribute_names("#open", attr::OPEN)
        .expression_attribute_names("#id", item::hex(&pairing.id.0))
        .expression_attribute_names("#version", attr::VERSION)
        .expression_attribute_values(":one", n(1))
        .build()
        .map_err(built)?;
    let member = Delete::builder()
        .table_name(&aws.names.pairing)
        .key(attr::IDENTITY, b(&pairing.member.0))
        .key(attr::ITEM, b(MEMBER))
        .condition_expression("#id = :id")
        .expression_attribute_names("#id", attr::ID)
        .expression_attribute_values(":id", b(&pairing.id.0))
        .build()
        .map_err(built)?;
    Ok([
        TransactWriteItem::builder().update(mailbox).build(),
        TransactWriteItem::builder().delete(member).build(),
    ])
}

/// Closes the open `pairing` with `close`, on the condition that it is
/// still open and has not lapsed: whether it closed it.
async fn close(aws: &Aws, pairing: &Pairing, close: &Close, now: u64) -> Result<bool, StoreError> {
    let update = Update::builder()
        .table_name(&aws.names.pairing)
        .key(attr::IDENTITY, b(&pairing.identity))
        .key(attr::ITEM, b(&pairing_key(pairing.id)))
        .condition_expression("#state = :open AND #until > :now")
        .expression_attribute_names("#state", attr::STATE)
        .expression_attribute_names("#until", attr::UNTIL)
        .expression_attribute_values(":open", n(OPEN))
        .expression_attribute_values(":now", n(now));
    // A decline deletes the sealed request at once (RFC 0019, "How long a
    // request lives"); the item stays until it lapses, so that its poster
    // still learns it was declined.
    let update = match close {
        Close::Answer(sealed) => update
            .update_expression("SET #state = :state, #answer = :answer")
            .expression_attribute_names("#answer", attr::ANSWER)
            .expression_attribute_values(":state", n(ANSWERED))
            .expression_attribute_values(":answer", b(sealed)),
        Close::Decline => update
            .update_expression("SET #state = :state REMOVE #sealed")
            .expression_attribute_names("#sealed", attr::SEALED)
            .expression_attribute_values(":state", n(DECLINED)),
    };
    let [mailbox, member] = release(aws, pairing)?;
    let items = vec![
        TransactWriteItem::builder()
            .update(update.build().map_err(built)?)
            .build(),
        mailbox,
        member,
    ];
    for attempt in 1..=ATTEMPTS {
        match send(aws, "close a pairing", items.clone()).await? {
            Sent::Done => return Ok(true),
            Sent::Cancelled(codes) if condition_failed(&codes, 0) => return Ok(false),
            Sent::Cancelled(_) => item::back_off(attempt).await,
        }
    }
    Err(StoreError(
        "close a pairing: too many conflicts on the mailbox".into(),
    ))
}

pub async fn close_request(
    aws: &Aws,
    id: RequestId,
    identity: [u8; 32],
    how: Close,
    now: u64,
) -> Result<bool, StoreError> {
    match stored(aws, &identity, id).await? {
        Some(p) if !p.wait && p.state == PairingState::Open && p.until > now => {
            close(aws, &p, &how, now).await
        }
        _ => Ok(false),
    }
}

pub async fn answer_wait(
    aws: &Aws,
    identity: [u8; 32],
    member: MemberId,
    sealed: Vec<u8>,
    now: u64,
) -> Result<Option<RequestId>, StoreError> {
    let Some(held) = get(aws, &member.0, MEMBER).await? else {
        return Ok(None);
    };
    let id = RequestId(get_id(&held, TABLE, attr::ID)?);
    match stored(aws, &identity, id).await? {
        Some(p)
            if p.wait && p.member == member && p.state == PairingState::Open && p.until > now =>
        {
            Ok(close(aws, &p, &Close::Answer(sealed), now)
                .await?
                .then_some(id))
        }
        _ => Ok(None),
    }
}

pub async fn withdraw(
    aws: &Aws,
    id: RequestId,
    member: MemberId,
    now: u64,
) -> Result<Option<Pairing>, StoreError> {
    let Some(identity) = owner(aws, id).await? else {
        return Ok(None);
    };
    let pairing = match stored(aws, &identity, id).await? {
        Some(p) if p.member == member && p.state == PairingState::Open && p.until > now => p,
        _ => return Ok(None),
    };
    let delete = Delete::builder()
        .table_name(&aws.names.pairing)
        .key(attr::IDENTITY, b(&identity))
        .key(attr::ITEM, b(&pairing_key(id)))
        .condition_expression("#state = :open AND #until > :now")
        .expression_attribute_names("#state", attr::STATE)
        .expression_attribute_names("#until", attr::UNTIL)
        .expression_attribute_values(":open", n(OPEN))
        .expression_attribute_values(":now", n(now))
        .build()
        .map_err(built)?;
    let [mailbox, held] = release(aws, &pairing)?;
    let items = vec![
        TransactWriteItem::builder().delete(delete).build(),
        mailbox,
        held,
        TransactWriteItem::builder()
            .delete(delete_id(aws, id)?)
            .build(),
    ];
    for attempt in 1..=ATTEMPTS {
        match send(aws, "withdraw a pairing", items.clone()).await? {
            Sent::Done => return Ok(Some(pairing)),
            Sent::Cancelled(codes) if condition_failed(&codes, 0) => return Ok(None),
            Sent::Cancelled(_) => item::back_off(attempt).await,
        }
    }
    Err(StoreError(
        "withdraw a pairing: too many conflicts on the mailbox".into(),
    ))
}

fn delete_id(aws: &Aws, id: RequestId) -> Result<Delete, StoreError> {
    Delete::builder()
        .table_name(&aws.names.pairing)
        .key(attr::IDENTITY, b(&id.0))
        .key(attr::ITEM, b(ID))
        .build()
        .map_err(built)
}

/// Deletes every request and wait that lapsed at or before `now`, with
/// their ids and members' items, and returns them. Each is deleted on the
/// condition that it is still there, so two sweeps at once report it once.
pub async fn sweep(aws: &Aws, now: u64) -> Result<Vec<Lapsed>, StoreError> {
    let scan = aws
        .db
        .scan()
        .table_name(&aws.names.pairing)
        .filter_expression("begins_with(#item, :p) AND #until <= :now")
        .expression_attribute_names("#item", attr::ITEM)
        .expression_attribute_names("#until", attr::UNTIL)
        .expression_attribute_values(":p", b(b"p"))
        .expression_attribute_values(":now", n(now))
        .consistent_read(true);
    let mut pages = scan.into_paginator().send();
    let mut found = Vec::new();
    while let Some(page) = pages.next().await {
        let page = page.map_err(failed("sweep the pairing table"))?;
        for item in page.items() {
            found.push(pairing(item)?);
        }
    }
    let mut lapsed = Vec::new();
    for p in found {
        let deleted = aws
            .db
            .delete_item()
            .table_name(&aws.names.pairing)
            .key(attr::IDENTITY, b(&p.identity))
            .key(attr::ITEM, b(&pairing_key(p.id)))
            .condition_expression("attribute_exists(#item)")
            .expression_attribute_names("#item", attr::ITEM)
            .send()
            .await;
        match deleted {
            Ok(_) => {}
            Err(error)
                if error
                    .as_service_error()
                    .is_some_and(|e| e.is_conditional_check_failed_exception()) =>
            {
                continue;
            }
            Err(error) => return Err(failed("sweep a pairing")(error)),
        }
        let id = delete_id(aws, p.id)?;
        aws.db
            .delete_item()
            .table_name(id.table_name())
            .set_key(Some(id.key().clone()))
            .send()
            .await
            .map_err(failed("sweep a pairing's id"))?;
        let freed = aws
            .db
            .delete_item()
            .table_name(&aws.names.pairing)
            .key(attr::IDENTITY, b(&p.member.0))
            .key(attr::ITEM, b(MEMBER))
            .condition_expression("#id = :id")
            .expression_attribute_names("#id", attr::ID)
            .expression_attribute_values(":id", b(&p.id.0))
            .send()
            .await;
        if let Err(error) = freed
            && !error
                .as_service_error()
                .is_some_and(|e| e.is_conditional_check_failed_exception())
        {
            return Err(failed("sweep a member's pairing")(error));
        }
        lapsed.push(Lapsed {
            id: p.id,
            identity: p.identity,
            wait: p.wait,
            open: p.state == PairingState::Open,
        });
    }
    Ok(lapsed)
}
