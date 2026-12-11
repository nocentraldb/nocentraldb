//! The node names each rich-text field's vocabulary declares, read from
//! the lock the app opened the database with (RFC 0013, "The field in the
//! schema and the lock"). A first document and an anchored edit write an
//! empty block tag of such a name as that node (RFC 0013, "The first
//! content", "Parts outside the vocabulary"; NOC-903).

use std::collections::{BTreeMap, BTreeSet};

use ncdb_core::model_lock::ModelLock;

/// The declared node names, by collection and field, of the fields that
/// declare any.
#[derive(Clone, Debug, Default)]
pub(crate) struct Vocabularies(BTreeMap<String, BTreeMap<String, BTreeSet<String>>>);

impl Vocabularies {
    /// The vocabularies of `lock`'s rich-text fields.
    pub(crate) fn of(lock: &ModelLock) -> Vocabularies {
        let mut out = BTreeMap::new();
        for (name, collection) in &lock.collections {
            let fields: BTreeMap<String, BTreeSet<String>> = collection
                .fields
                .iter()
                .filter(|(_, f)| !f.vocabulary.nodes.is_empty())
                .map(|(field, f)| (field.clone(), f.vocabulary.nodes.clone()))
                .collect();
            if !fields.is_empty() {
                out.insert(name.clone(), fields);
            }
        }
        Vocabularies(out)
    }

    /// The node names the field `name` of `collection` declares; none for
    /// a field that declares no vocabulary.
    pub(crate) fn nodes(&self, collection: &str, name: &str) -> &BTreeSet<String> {
        static NONE: BTreeSet<String> = BTreeSet::new();
        self.0
            .get(collection)
            .and_then(|fields| fields.get(name))
            .unwrap_or(&NONE)
    }
}
