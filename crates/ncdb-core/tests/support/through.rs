//! A member that holds RFC 0018's example across spaces: projects in a
//! shared space, areas and the person's filings (`projectAreas`) in a
//! private one, with the through index `active` (RFC 0018, "An index
//! through a reference, with fields of the referenced object").

use std::collections::{BTreeMap, BTreeSet};

use ncdb_core::basic::{BasicValue, Kind, Write};
use ncdb_core::cbor::Value;
use ncdb_core::change::{Header, Kind as ChangeKind, Operation, Payload};
use ncdb_core::clock::Hlc;
use ncdb_core::field_op;
use ncdb_core::ids::{ChangeId, ObjectId, OperationId, SpaceId};
use ncdb_core::model_lock::ModelLock;
use ncdb_core::reference::{self, Reference, Target};
use ncdb_core::view::View;

use super::member::{Control, FOUNDER, GOOD, SUITE, frame, member};

/// The person's private space: areas and filings.
pub const PRIVATE: SpaceId = SpaceId([0x11; 16]);
/// The team's space: projects.
pub const SHARED: SpaceId = SpaceId([0x22; 16]);
/// Where a project moves to.
pub const NEW: SpaceId = SpaceId([0x44; 16]);
/// A space the member holds no copy of.
pub const ELSEWHERE: SpaceId = SpaceId([0x55; 16]);

pub const FILINGS: &str = "projectAreas";
pub const ACTIVE: &str = "active";

/// The lock: `active` orders the filings of an area with an active
/// project by the project's priority, largest first; `extra` goes into
/// the filings' indexes.
pub fn lock_with(extra: &str) -> ModelLock {
    let text = format!(
        r#"{{
  "collections": {{
    "areas": {{ "fields": {{ "name": {{ "rule": 1, "since": 1, "type": "ncdb/string" }} }}, "since": 1 }},
    "projects": {{
      "fields": {{
        "priority": {{ "rule": 1, "since": 1, "type": "ncdb/int" }},
        "state": {{ "options": ["active", "done"], "rule": 1, "since": 1, "type": "ncdb/choice" }}
      }},
      "since": 1
    }},
    "projectAreas": {{
      "edge": ["project", "area"],
      "fields": {{
        "area": {{ "rule": 1, "since": 1, "targets": ["areas"], "type": "ncdb/ref" }},
        "project": {{ "rule": 1, "since": 1, "targets": ["projects"], "type": "ncdb/ref" }}
      }},
      "indexes": {{
        "byArea": {{ "equal": 1, "fields": [{{ "direction": "asc", "field": "area" }}], "since": 1 }},
        "byProject": {{ "equal": 1, "fields": [{{ "direction": "asc", "field": "project" }}], "since": 1 }}{extra}
      }},
      "since": 1
    }}
  }},
  "format": 1,
  "model": {{ "hash": "sha256:00", "id": "000102030405060708090a0b0c0d0e0f", "version": 1 }},
  "plugins": {{}}
}}"#
    );
    ModelLock::from_json(&text).unwrap()
}

/// The index `active`, as `lock_with` takes it.
pub const ACTIVE_INDEX: &str = r#", "active": { "equal": 2, "fields": [
  { "direction": "asc", "field": "area" },
  { "direction": "asc", "field": "project.state" },
  { "direction": "desc", "field": "project.priority" }
], "since": 1 }"#;

pub fn lock() -> ModelLock {
    lock_with(ACTIVE_INDEX)
}

pub fn id(n: u8) -> ObjectId {
    ObjectId([n; 16])
}

/// A reference's value to object `n` of `space`.
pub fn to(space: SpaceId, n: u8) -> Value {
    reference::value(Target {
        space,
        object: id(n),
    })
}

/// A member's view, with the change counter of each space.
pub struct Holder {
    pub view: View,
    control: Control,
    sequences: BTreeMap<SpaceId, u64>,
    stamp: u64,
}

impl Holder {
    pub fn open(path: &std::path::Path, lock: &ModelLock) -> Holder {
        let mut control = Control::default();
        control.keys.insert(1);
        Holder {
            view: View::open(path, lock).unwrap(),
            control,
            sequences: BTreeMap::new(),
            stamp: 0,
        }
    }

    /// Receives `operations` as one change of `space`.
    pub fn write(&mut self, space: SpaceId, operations: Vec<Operation>) {
        let sequence = self.sequences.entry(space).or_insert(0);
        *sequence += 1;
        self.stamp += 1;
        let payload = Payload::new(Hlc(self.stamp), BTreeSet::new(), operations).encode();
        let header = Header::new(
            space,
            member(FOUNDER),
            *sequence,
            1,
            ChangeKind::SEALED,
            payload,
            SUITE,
        );
        self.view
            .receive(&frame(header, GOOD), &mut self.control)
            .unwrap();
    }

    fn write_of(&mut self, value: Value) -> Write {
        self.stamp += 1;
        Write {
            id: OperationId {
                change: ChangeId([0; 32]),
                position: 0,
            },
            author: member(FOUNDER),
            stamp: Hlc(self.stamp),
            value,
            replaces: BTreeSet::new(),
        }
    }

    /// The operations of project `n` with this state and priority.
    pub fn project(&mut self, n: u8, state: &str, priority: u64) -> Vec<Operation> {
        let mut operations = vec![field_op::create(id(n), "projects")];
        operations.extend(self.set_project(n, state, priority));
        operations
    }

    /// The writes of project `n`'s state and priority.
    pub fn set_project(&mut self, n: u8, state: &str, priority: u64) -> Vec<Operation> {
        let choice = BasicValue {
            kind: Kind::Choice(["active".to_owned(), "done".to_owned()].into()),
        };
        let integer = BasicValue {
            kind: Kind::Integer,
        };
        let state = self.write_of(Value::Text(state.into()));
        let priority = self.write_of(Value::Unsigned(priority));
        vec![
            field_op::encode(&choice, &state, id(n), "projects", "state"),
            field_op::encode(&integer, &priority, id(n), "projects", "priority"),
        ]
    }

    /// The operations of filing `n`: `project` and `area` as written.
    pub fn filing(&mut self, n: u8, project: Value, area: Value) -> Vec<Operation> {
        let refs = |collection: &str| Reference {
            collections: [collection.to_owned()].into(),
        };
        let project = self.write_of(project);
        let area = self.write_of(area);
        vec![
            field_op::create(id(n), FILINGS),
            field_op::encode(&refs("projects"), &project, id(n), FILINGS, "project"),
            field_op::encode(&refs("areas"), &area, id(n), FILINGS, "area"),
        ]
    }

    /// The deletion (`true`) or restore of object `n` of `collection`.
    pub fn delete(&mut self, n: u8, collection: &str, deleted: bool) -> Vec<Operation> {
        let write = self.write_of(Value::Bool(deleted));
        vec![field_op::delete(id(n), collection, &write)]
    }

    /// The move of project `n` to `to`, written in its old space.
    pub fn move_to(&mut self, n: u8, to: SpaceId) -> Vec<Operation> {
        let write = self.write_of(Value::Bytes(to.0.to_vec()));
        vec![field_op::move_object(id(n), "projects", &write)]
    }

    /// Project `n` in its new space: created, with the space it came
    /// from, its state and priority.
    pub fn arrived(&mut self, n: u8, from: SpaceId, state: &str, priority: u64) -> Vec<Operation> {
        let mut from_map = std::collections::BTreeMap::new();
        from_map.insert(
            ncdb_core::cbor::Key::Unsigned(1),
            Value::Bytes(from.0.to_vec()),
        );
        let write = self.write_of(Value::Map(from_map));
        let mut operations = vec![
            field_op::create(id(n), "projects"),
            field_op::moved_from(id(n), "projects", &write),
        ];
        operations.extend(self.set_project(n, state, priority));
        operations
    }

    /// The filings of `area` with an `state` project, by their first id
    /// byte, in the index's order.
    pub fn page(&self, area: u8, state: &str) -> Vec<u8> {
        self.view
            .page(
                FILINGS,
                ACTIVE,
                &[to(PRIVATE, area), Value::Text(state.into())],
                None,
                100,
            )
            .unwrap()
            .rows
            .iter()
            .map(|(_, object)| object.0[0])
            .collect()
    }
}
