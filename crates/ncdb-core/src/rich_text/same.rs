//! Whether two rich-text documents read the same (NOC-581): a move back
//! writes no update for a rich-text field whose document reads as it read
//! when the object moved, and is refused when it reads otherwise or when
//! this cannot tell.
//!
//! The comparison reads both trees as Yrs holds them, whatever their item
//! ids and authors: each element's tag, every attribute and its children,
//! in order; each text node's attributes and its runs, with every mark and
//! its attributes. A node TipTap does not know compares as any element
//! does. What Yrs does not give as a plain value is [`Same::Unsure`]: an
//! attribute, an embed or a mark that is a shared type, a fragment inside
//! the tree, a root besides `default`, a document that misses part of its
//! past, whose updates Yrs holds pending, and a document Yrs refuses.

use std::collections::BTreeMap;

use yrs::types::Attrs;
use yrs::types::text::{Diff, YChange};
use yrs::types::xml::{Xml, XmlFragment, XmlOut};
use yrs::{Any, Out, ReadTxn, Text, Transact};

use super::document::{ROOT, load};

/// What [`same`] finds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Same {
    /// The two documents read the same.
    Same,
    /// They read differently.
    Different,
    /// One holds something the comparison cannot vouch for.
    Unsure,
}

/// A node that holds something [`same`] cannot vouch for.
struct Unsure;

/// Whether the documents `a` and `b`, each a Yjs update of its whole state
/// as [`super::State::document`] holds it, read the same.
pub fn same(a: &[u8], b: &[u8]) -> Same {
    match (tree(a), tree(b)) {
        (Ok(a), Ok(b)) if a == b => Same::Same,
        (Ok(_), Ok(_)) => Same::Different,
        _ => Same::Unsure,
    }
}

/// A node as the comparison reads it.
#[derive(Debug, PartialEq)]
enum Node {
    Element {
        tag: String,
        attributes: BTreeMap<String, Any>,
        children: Vec<Node>,
    },
    Text {
        attributes: BTreeMap<String, Any>,
        runs: Vec<Run>,
    },
}

/// A run of a text node: its text, or an embed, with its marks.
#[derive(Debug, PartialEq)]
struct Run {
    insert: Insert,
    marks: BTreeMap<String, Any>,
}

#[derive(Debug, PartialEq)]
enum Insert {
    Text(String),
    Embed(Any),
}

/// The tree of the document `state`, an empty one for a field nobody
/// wrote.
fn tree(state: &[u8]) -> Result<Vec<Node>, Unsure> {
    if state.is_empty() {
        return Ok(Vec::new());
    }
    let (doc, root) = load(state).map_err(|_| Unsure)?;
    let txn = doc.transact();
    if txn.has_missing_updates() || txn.root_refs().any(|(name, _)| name != ROOT) {
        return Err(Unsure);
    }
    children(&txn, &root)
}

fn children<T: ReadTxn>(txn: &T, parent: &impl XmlFragment) -> Result<Vec<Node>, Unsure> {
    parent
        .children(txn)
        .map(|child| match child {
            XmlOut::Element(element) => Ok(Node::Element {
                tag: element.tag().to_string(),
                attributes: attributes(txn, &element)?,
                children: children(txn, &element)?,
            }),
            XmlOut::Text(text) => Ok(Node::Text {
                attributes: attributes(txn, &text)?,
                runs: runs(text.diff(txn, YChange::identity))?,
            }),
            XmlOut::Fragment(_) => Err(Unsure),
        })
        .collect()
}

fn attributes<T: ReadTxn>(txn: &T, node: &impl Xml) -> Result<BTreeMap<String, Any>, Unsure> {
    node.attributes(txn)
        .map(|(name, value)| match value {
            Out::Any(any) => Ok((name.to_string(), any)),
            _ => Err(Unsure),
        })
        .collect()
}

/// The runs of a text node, adjacent runs of text with the same marks
/// joined, as Yjs may split one run into items in any way.
fn runs(diff: Vec<Diff<YChange>>) -> Result<Vec<Run>, Unsure> {
    let mut runs: Vec<Run> = Vec::new();
    for part in diff {
        let marks = marks(part.attributes.as_deref())?;
        let insert = match part.insert {
            Out::Any(Any::String(text)) => Insert::Text(text.to_string()),
            Out::Any(any) => Insert::Embed(any),
            _ => return Err(Unsure),
        };
        match (runs.last_mut(), insert) {
            (Some(last), Insert::Text(text)) if last.marks == marks => match &mut last.insert {
                Insert::Text(joined) => joined.push_str(&text),
                Insert::Embed(_) => runs.push(Run {
                    insert: Insert::Text(text),
                    marks,
                }),
            },
            (_, insert) => runs.push(Run { insert, marks }),
        }
    }
    Ok(runs)
}

fn marks(attrs: Option<&Attrs>) -> Result<BTreeMap<String, Any>, Unsure> {
    let Some(attrs) = attrs else {
        return Ok(BTreeMap::new());
    };
    attrs
        .iter()
        .map(|(name, value)| Ok((name.to_string(), value.clone())))
        .collect()
}
