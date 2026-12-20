//! The challenge of a pairing request on AWS (RFC 0019, "The challenge"):
//! the request's item gains `positions`, a list of two numbers, and
//! `challenger`, the member's 32 bytes, in one conditional update that
//! holds only while the request is open, has not lapsed and has neither.

use aws_sdk_dynamodb::types::AttributeValue;
use ncdb_core::ids::MemberId;
use ncdb_relay::store::StoreError;
use ncdb_relay::store::pairing::{Challenge, Challenged, PairingState, RequestId};

use super::{OPEN, TABLE, pairing_key, stored};
use crate::Aws;
use crate::item::{Item, b, failed, get_id, n};
use crate::schema::attr;

/// The challenge an item holds, if it holds one.
pub(super) fn of(item: &Item) -> Result<Option<Challenge>, StoreError> {
    let Some(positions) = item.get(attr::POSITIONS) else {
        return Ok(None);
    };
    let invalid = || StoreError("a stored challenge is not valid".into());
    let AttributeValue::L(list) = positions else {
        return Err(invalid());
    };
    let position = |value: &AttributeValue| match value {
        AttributeValue::N(text) => text.parse::<u8>().map_err(|_| invalid()),
        _ => Err(invalid()),
    };
    let [first, second] = list.as_slice() else {
        return Err(invalid());
    };
    Ok(Some(Challenge {
        positions: [position(first)?, position(second)?],
        member: MemberId(get_id(item, TABLE, attr::CHALLENGER)?),
    }))
}

pub async fn challenge_request(
    aws: &Aws,
    id: RequestId,
    identity: [u8; 32],
    challenge: Challenge,
    now: u64,
) -> Result<Challenged, StoreError> {
    let positions = challenge.positions.map(|p| n(p.into())).to_vec();
    let result = aws
        .db
        .update_item()
        .table_name(&aws.names.pairing)
        .key(attr::IDENTITY, b(&identity))
        .key(attr::ITEM, b(&pairing_key(id)))
        .update_expression("SET #positions = :positions, #challenger = :challenger")
        .condition_expression(
            "attribute_exists(#item) AND #wait = :request AND #state = :open \
             AND #until > :now AND attribute_not_exists(#challenger)",
        )
        .expression_attribute_names("#positions", attr::POSITIONS)
        .expression_attribute_names("#challenger", attr::CHALLENGER)
        .expression_attribute_names("#item", attr::ITEM)
        .expression_attribute_names("#wait", attr::WAIT)
        .expression_attribute_names("#state", attr::STATE)
        .expression_attribute_names("#until", attr::UNTIL)
        .expression_attribute_values(":positions", AttributeValue::L(positions))
        .expression_attribute_values(":challenger", b(&challenge.member.0))
        .expression_attribute_values(":request", AttributeValue::Bool(false))
        .expression_attribute_values(":open", n(OPEN))
        .expression_attribute_values(":now", n(now))
        .send()
        .await;
    match result {
        Ok(_) => Ok(Challenged::Taken),
        Err(error)
            if error
                .as_service_error()
                .is_some_and(|e| e.is_conditional_check_failed_exception()) =>
        {
            // Which condition failed: read the request again.
            let open = stored(aws, &identity, id)
                .await?
                .filter(|p| !p.wait && p.state == PairingState::Open && p.until > now);
            Ok(match open {
                Some(p) if p.challenge.is_some() => Challenged::Already,
                _ => Challenged::NotOpen,
            })
        }
        Err(error) => Err(failed("challenge a pairing")(error)),
    }
}
