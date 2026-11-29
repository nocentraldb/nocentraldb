//! What the view keeps of an index through a reference (RFC 0018, "An
//! index through a reference, with fields of the referenced object", "How
//! the view keeps it"): an index key `reference.field` names a field of the
//! object the reference names. Each such reference of a collection gets a
//! column of its own in `c_<collection>`, `t_<reference>`, which holds where
//! the reference resolves, the 32 bytes of the space whose copy holds the
//! target and its object id, or `NULL` when it does not resolve to ok; and
//! each through field a column `t_<reference>.<field>` with the target's
//! value. Both are the view's, never in the log, and rebuilt with it
//! (`super::derive` keeps them). An index through a reference holds only
//! the rows whose every reference it reads through resolves.

use std::collections::BTreeSet;

use super::model::{Field, Index, Model};
use super::schema::quote;

/// One reference of a collection that at least one index reads through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Through {
    /// The collection that holds the reference.
    pub(super) collection: String,
    /// The reference field.
    pub(super) reference: String,
    /// The collections it may name.
    pub(super) targets: BTreeSet<String>,
    /// Whether the field is locked as `ncdb/link`: its column holds the
    /// object id only, in the row's own space.
    pub(super) link: bool,
    /// The fields of the target the indexes read, by name.
    pub(super) fields: BTreeSet<String>,
}

/// The reference and the field of a through key, `reference.field`, or
/// `None` for a key on a field of the collection itself.
pub(super) fn split(key: &str) -> Option<(&str, &str)> {
    key.split_once('.')
}

/// The column of where `reference` resolves.
pub(super) fn target_column(reference: &str) -> String {
    quote(&format!("t_{reference}"))
}

/// The column of a through key's value, `t_<reference>.<field>`.
pub(super) fn through_column(key: &str) -> String {
    quote(&format!("t_{key}"))
}

/// The references an index reads through, in the order of its keys, each
/// once.
pub(super) fn references(index: &Index) -> Vec<&str> {
    let mut seen = Vec::new();
    for (key, _) in &index.keys {
        if let Some((reference, _)) = split(key)
            && !seen.contains(&reference)
        {
            seen.push(reference);
        }
    }
    seen
}

/// The condition of an index's rows: no deleted or moved object, and
/// every reference it reads through resolves.
pub(super) fn condition(index: &Index) -> String {
    std::iter::once("deleted = 0".to_owned())
        .chain(
            references(index)
                .into_iter()
                .map(|reference| format!("{} IS NOT NULL", target_column(reference))),
        )
        .collect::<Vec<_>>()
        .join(" AND ")
}

impl Model {
    /// The field type of an index key: the collection's own field, or for
    /// a through key the field of the collections its reference names,
    /// which the lock check holds to one type.
    pub fn key_field(&self, collection: &str, key: &str) -> Option<&Field> {
        let Some((reference, field)) = split(key) else {
            return self.field(collection, key);
        };
        let targets = match self.field(collection, reference)? {
            Field::Ref(reference) => &reference.collections,
            Field::Link(link) => &link.collections,
            _ => return None,
        };
        targets.iter().find_map(|target| self.field(target, field))
    }

    /// Every reference an index reads through, with the fields it reads.
    pub(super) fn throughs(&self) -> Vec<Through> {
        let mut found: Vec<Through> = Vec::new();
        for index in &self.indexes {
            for (key, _) in &index.keys {
                let Some((reference, field)) = split(key) else {
                    continue;
                };
                let at = found
                    .iter()
                    .position(|t| t.collection == index.collection && t.reference == reference);
                let at = match at {
                    Some(at) => at,
                    None => {
                        let (targets, link) = match self.field(&index.collection, reference) {
                            Some(Field::Ref(r)) => (r.collections.clone(), false),
                            Some(Field::Link(l)) => (l.collections.clone(), true),
                            _ => continue,
                        };
                        found.push(Through {
                            collection: index.collection.clone(),
                            reference: reference.to_owned(),
                            targets,
                            link,
                            fields: BTreeSet::new(),
                        });
                        found.len() - 1
                    }
                };
                found[at].fields.insert(field.to_owned());
            }
        }
        found
    }
}
