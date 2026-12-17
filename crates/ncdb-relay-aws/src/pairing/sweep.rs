//! The sweeps of the pairing table: of one mailbox, which the relay runs
//! when it reads that mailbox, and of the whole table.

use ncdb_relay::store::StoreError;
use ncdb_relay::store::pairing::{Lapsed, Pairing, PairingState};

use super::{MEMBER, delete_id, pairing, pairing_key};
use crate::Aws;
use crate::item::{b, failed, n};
use crate::schema::attr;

/// Deletes every request and wait that lapsed at or before `now`, with
/// their ids and members' items, and returns them. It scans the whole
/// table; the relay reads one mailbox with [`sweep_mailbox`] instead.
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
    delete_lapsed(aws, found).await
}

/// Deletes every request and wait of the identity's mailbox that lapsed at
/// or before `now`, as [`sweep`] does, and returns them. It queries the
/// identity's partition only, so its cost does not grow with the table.
pub async fn sweep_mailbox(
    aws: &Aws,
    identity: [u8; 32],
    now: u64,
) -> Result<Vec<Lapsed>, StoreError> {
    let query = aws
        .db
        .query()
        .table_name(&aws.names.pairing)
        .key_condition_expression("#identity = :identity AND begins_with(#item, :p)")
        .filter_expression("#until <= :now")
        .expression_attribute_names("#identity", attr::IDENTITY)
        .expression_attribute_names("#item", attr::ITEM)
        .expression_attribute_names("#until", attr::UNTIL)
        .expression_attribute_values(":identity", b(&identity))
        .expression_attribute_values(":p", b(b"p"))
        .expression_attribute_values(":now", n(now))
        .consistent_read(true);
    let mut pages = query.into_paginator().send();
    let mut found = Vec::new();
    while let Some(page) = pages.next().await {
        let page = page.map_err(failed("sweep a mailbox"))?;
        for item in page.items() {
            found.push(pairing(item)?);
        }
    }
    delete_lapsed(aws, found).await
}

/// Deletes each of `found`, with its id and its member's item, and returns
/// those it deleted. Each is deleted on the condition that it is still
/// there, so two sweeps at once report it once.
async fn delete_lapsed(aws: &Aws, found: Vec<Pairing>) -> Result<Vec<Lapsed>, StoreError> {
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
