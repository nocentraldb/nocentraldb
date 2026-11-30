//! `find`: a page of a declared index (RFC 0009, "Queries and indexes").

use super::values::{equal, items};
use super::{Bridge, Failed, entries, get, invalid, space_id, text};
use crate::db::Db;
use ncdb_core::cbor::Value;

impl Bridge {
    /// `{"query": {"collection", "index", "equal"?, "take"?, "after"?},
    /// "space"?}`: a page of a declared index, in one space when it names
    /// one (RFC 0009, "Queries and indexes"). Answers `{"items": [object],
    /// "cursor": handle | null, "hasMore": bool}`.
    pub(super) async fn find(&mut self, db: &Db, args: &Value) -> Result<Value, Failed> {
        let Some(query) = get(args, "query") else {
            return Err(invalid(crate::texts::bridge::FIND_TAKES_AQUERY));
        };
        let (collection, index) = (text(query, "collection")?, text(query, "index")?);
        let mut built = db.index(collection, index)?;
        match get(query, "equal") {
            Some(Value::Array(values)) => {
                let values = equal(&db.lock().model, collection, index, values)?;
                built = built.equal(values);
            }
            None => {}
            Some(_) => return Err(invalid(crate::texts::bridge::EQUAL_IS_AN_ARRAY)),
        }
        match get(query, "take") {
            Some(Value::Unsigned(n)) => {
                built = built.take(usize::try_from(*n).unwrap_or(usize::MAX));
            }
            None => {}
            Some(_) => return Err(invalid(crate::texts::bridge::TAKE_IS_ANUMBER)),
        }
        match get(query, "after") {
            Some(Value::Unsigned(handle)) => match self.cursors.get(handle) {
                Some(cursor) => built = built.after(cursor.clone()),
                None => {
                    return Err(Failed(
                        "cursorOfAnotherModel".into(),
                        "the cursor is not of this database; start from the first page".into(),
                        None,
                    ));
                }
            },
            None => {}
            Some(_) => return Err(invalid(crate::texts::bridge::AFTER_IS_ACURSOR)),
        }
        let page = match get(args, "space") {
            Some(_) => db.spaces().get(space_id(args)?).await?.find(&built).await?,
            None => db.find(&built).await?,
        };
        let targets = built.targets(&db.lock(), &page)?;
        let cursor = match page.cursor.clone() {
            Some(cursor) => {
                self.next_cursor += 1;
                self.cursors.insert(self.next_cursor, cursor);
                Value::Unsigned(self.next_cursor)
            }
            None => Value::Null,
        };
        Ok(entries([
            ("items", Value::Array(items(&page, &targets))),
            ("cursor", cursor),
            ("hasMore", Value::Bool(page.has_more)),
        ]))
    }
}
