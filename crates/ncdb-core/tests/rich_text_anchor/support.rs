//! A field that a person and an agent write: the person through a Yrs
//! document of their own, the agent through anchored edits, each folded
//! as the view folds operation 5.

#![allow(dead_code)]

use std::collections::BTreeSet;

use ncdb_core::ids::{ObjectId, SpaceId};
use ncdb_core::rich_text::anchor::{
    Anchored, Error, FieldKey, Reading, Versions, Written, from_markdown,
};
use ncdb_core::rich_text::read::{markdown, tree};
use ncdb_core::rich_text::{RichText, State};
use ncdb_core::view::Lease;
use ncdb_harness::{Member, Op};
use ncdb_plugin::Data;
use yrs::Doc;

use crate::doc::{N, update};
use crate::rich_text_support::harness::{Body, NONCE, client, decode, member_doc};

pub const PERSON: Member = 0;
pub const AGENT: Member = 1;
pub const SPACE: SpaceId = SpaceId([5; 16]);
pub const OBJECT: ObjectId = ObjectId([0x11; 16]);
/// The cache's time limit in these tests, in milliseconds.
pub const LIMIT: u64 = 60_000;
/// The clock of the reads and edits, in milliseconds.
pub const NOW: u64 = 1_000_000;

pub fn key() -> FieldKey {
    FieldKey {
        space: SPACE,
        object: OBJECT,
        collection: "notes".to_owned(),
        field: "body".to_owned(),
    }
}

/// The agent's lease of a fresh client id.
pub fn lease() -> Lease {
    Lease {
        space: SPACE,
        object: OBJECT,
        client: client(AGENT),
        nonce: NONCE,
        clock: 0,
    }
}

pub type Edit = Anchored;

pub fn replace(quote: &str, replacement: &str) -> Anchored {
    Anchored::Replace {
        quote: quote.to_owned(),
        replacement: replacement.to_owned(),
    }
}

pub fn after(quote: &str, markdown: &str) -> Anchored {
    Anchored::InsertAfter {
        quote: quote.to_owned(),
        markdown: markdown.to_owned(),
    }
}

pub fn append(markdown: &str) -> Anchored {
    Anchored::Append {
        markdown: markdown.to_owned(),
    }
}

/// A rich-text field, its operations stamped in the order they are
/// folded here unless they bring their author's stamp
/// ([`Field::agent_at`]).
pub struct Field {
    pub state: State,
    /// The person's document, which has seen every update folded here.
    pub person: Doc,
    next: u32,
    /// Every operation folded here, for a fold again in stamp order.
    received: Vec<Op<Body>>,
}

impl Field {
    /// A field whose first content the person wrote.
    pub fn new(nodes: Vec<N>) -> Field {
        Field::first(update(&nodes))
    }

    /// A field whose first content the person wrote from Markdown, as
    /// `fromMarkdown` writes it.
    pub fn from_markdown(markdown: &str) -> Field {
        Field::first(from_markdown(markdown, client(PERSON)).expect("the Markdown is written"))
    }

    fn first(first: Vec<u8>) -> Field {
        let mut field = Field {
            state: State::default(),
            person: member_doc(client(PERSON), &first),
            next: 0,
            received: Vec::new(),
        };
        field.fold(PERSON, &first, vec![(client(PERSON), NONCE)]);
        field
    }

    /// Folds an operation of `author`; it must not park.
    pub fn fold(&mut self, author: Member, update: &[u8], clients: Vec<(u64, [u8; 8])>) {
        let stamp = u64::from(self.next);
        self.fold_at(author, update, clients, stamp);
    }

    /// Folds an operation of `author` stamped `stamp`, as the view does:
    /// one earlier than an operation folded here folds the field again in
    /// stamp order (RFC 0013, "Folding"), so it may park until then; any
    /// other must not park.
    pub fn fold_at(
        &mut self,
        author: Member,
        update: &[u8],
        clients: Vec<(u64, [u8; 8])>,
        stamp: u64,
    ) {
        let op = Op {
            id: self.next,
            author,
            body: Body {
                stamp,
                update: update.to_vec(),
                clients,
            },
        };
        self.next += 1;
        let earlier = self.received.iter().any(|r| r.body.stamp > stamp);
        self.received.push(op.clone());
        if earlier {
            self.received.sort_by_key(|r| r.body.stamp);
            self.state = State::default();
            for r in &self.received {
                let edit = decode(r).expect("the operation decodes");
                let _ = RichText.try_apply(&mut self.state, &edit);
            }
            return;
        }
        let edit = decode(&op).expect("the operation decodes");
        if RichText.try_apply(&mut self.state, &edit).is_err() {
            // It names what an earlier operation, still to arrive, holds.
            assert!(self.received.len() > 1, "the first operation folds");
        }
    }

    /// Folds an update the person made in their document.
    pub fn person(&mut self, update: Vec<u8>) {
        self.fold(PERSON, &update, vec![(client(PERSON), NONCE)]);
    }

    /// Folds what the agent wrote with the agent's stamp, and gives it to
    /// the person's document.
    pub fn agent_at(&mut self, written: &Written, stamp: u64) {
        let clients = written.clients.iter().map(|(c, n)| (*c, *n)).collect();
        self.fold_at(AGENT, &written.update, clients, stamp);
        crate::rich_text_support::apply(&self.person, &written.update);
    }

    /// Folds what the agent wrote, and gives it to the person's document.
    pub fn agent(&mut self, written: &Written) {
        let clients = written.clients.iter().map(|(c, n)| (*c, *n)).collect();
        self.fold(AGENT, &written.update, clients);
        crate::rich_text_support::apply(&self.person, &written.update);
    }

    pub fn markdown(&self) -> String {
        markdown(&self.state)
    }

    pub fn tree(&self) -> Data {
        tree(&self.state)
    }
}

/// Whether `data` holds `needle` as a text or a map key anywhere.
pub fn holds(data: &Data, needle: &str) -> bool {
    match data {
        Data::Text(text) => text == needle,
        Data::Array(items) => items.iter().any(|item| holds(item, needle)),
        Data::Map(map) => map.iter().any(|(k, v)| k == needle || holds(v, needle)),
        _ => false,
    }
}

/// An agent with its cache of versions and its one lease.
pub struct Agent {
    pub versions: Versions,
    pub lease: Lease,
    /// The node names the field's vocabulary declares.
    pub nodes: BTreeSet<String>,
}

impl Agent {
    pub fn new() -> Agent {
        Agent {
            versions: Versions::new(LIMIT),
            lease: lease(),
            nodes: BTreeSet::new(),
        }
    }

    pub fn read(&mut self, field: &Field) -> Reading {
        self.versions.read(key(), &field.state, NOW)
    }

    pub fn edit(&mut self, reading: &Reading, edits: &[Anchored]) -> Result<Written, Error> {
        self.versions
            .edit_with(&reading.version, &mut self.lease, &self.nodes, edits, NOW)
    }
}

/// Reads `field`, makes `edits` at that version and folds them: the
/// Markdown after.
pub fn edited(field: &mut Field, edits: &[Anchored]) -> Result<String, Error> {
    let mut agent = Agent::new();
    let reading = agent.read(field);
    let written = agent.edit(&reading, edits)?;
    field.agent(&written);
    Ok(field.markdown())
}
