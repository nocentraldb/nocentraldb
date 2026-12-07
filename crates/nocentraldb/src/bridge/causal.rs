//! The bridge's causal version (NOC-827; RFC 0009, "The causal version of
//! objects"), as the module docs of [`super`] list it:
//!
//! - `space.version` `{"space": id, "ids": [id]}`: answers the version's
//!   text ([`Space::version`](crate::Space::version)).
//! - `space.compare` `{"space": id, "a": text, "b": text}`: answers
//!   `"before"`, `"after"`, `"equal"`, `"concurrent"` or `"unknown"`
//!   ([`Space::compare`](crate::Space::compare)). A text that is no
//!   version, or a version of another space, fails with `invalidValue`.

use std::str::FromStr;

use ncdb_core::cbor::Value;

use super::{Failed, get, invalid, space_id, text};
use crate::causal::{Order, Version};
use crate::db::Db;
use crate::id::ObjectId;

/// `space.version`.
pub(super) async fn version(db: &Db, args: &Value) -> Result<Value, Failed> {
    let space = db.spaces().get(space_id(args)?).await?;
    let not_a_list = || invalid(crate::texts::bridge::IDS_IS_ALIST);
    let Some(Value::Array(named)) = get(args, "ids") else {
        return Err(not_a_list());
    };
    let ids = named
        .iter()
        .map(|id| match id {
            Value::Text(id) => {
                ObjectId::from_str(id).map_err(|_| invalid(crate::texts::bridge::NOT_AN_OBJECT_ID))
            }
            _ => Err(not_a_list()),
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Value::Text(space.version(&ids).await?.to_string()))
}

/// `space.compare`.
pub(super) async fn compare(db: &Db, args: &Value) -> Result<Value, Failed> {
    let space = db.spaces().get(space_id(args)?).await?;
    let a = Version::from_str(text(args, "a")?)?;
    let b = Version::from_str(text(args, "b")?)?;
    let order = match space.compare(&a, &b).await? {
        Order::Before => "before",
        Order::After => "after",
        Order::Equal => "equal",
        Order::Concurrent => "concurrent",
        Order::Unknown => "unknown",
    };
    Ok(Value::Text(order.into()))
}
