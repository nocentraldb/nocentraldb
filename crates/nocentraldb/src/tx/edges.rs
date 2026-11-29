//! Edge creates in a transaction (RFC 0018, "Unique per pair"): the create
//! of an edge the copy or the transaction already holds becomes the writes
//! of the fields that differ.

use ncdb_core::ids::ObjectId as CoreObjectId;

use super::{Record, Transaction};
use crate::error::Error;
use crate::object::Object;

impl Transaction<'_> {
    /// Turns each create of an edge that this transaction or the copy
    /// already holds, as `read` reads it, into the writes of the fields
    /// that differ, after a restore when the copy holds it deleted.
    pub(crate) fn edges_again(
        &mut self,
        read: impl Fn(&str, CoreObjectId) -> Result<Option<Object>, Error>,
    ) -> Result<(), Error> {
        if self.model.edges.is_empty() {
            return Ok(());
        }
        let mut records = Vec::with_capacity(self.records.len());
        let mut seen: Vec<(String, CoreObjectId)> = Vec::new();
        for record in std::mem::take(&mut self.records) {
            let Record::Create(collection, id, values, person) = record else {
                records.push(record);
                continue;
            };
            if !self.model.edges.contains_key(&collection) {
                records.push(Record::Create(collection, id, values, person));
                continue;
            }
            let key = (collection.clone(), id);
            let held = match seen.contains(&key) {
                true => None,
                false => read(&collection, id)?.filter(|o| o.collection() == collection),
            };
            match held {
                None if !seen.contains(&key) => {
                    seen.push(key);
                    records.push(Record::Create(collection, id, values, person));
                }
                None => {
                    let values = crate::edge::again_in_write(self.model, &collection, values);
                    records.push(Record::Update(collection.clone(), id, values));
                    records.push(Record::Again(collection, id));
                }
                Some(held) => {
                    seen.push(key);
                    let (deleted, values) =
                        crate::edge::again(self.model, &collection, &held, values);
                    if deleted {
                        records.push(Record::Delete(collection.clone(), id, false));
                    }
                    records.push(Record::Update(collection.clone(), id, values));
                    records.push(Record::Again(collection, id));
                }
            }
        }
        self.records = records;
        Ok(())
    }
}
