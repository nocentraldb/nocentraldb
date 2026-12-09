//! A mention or hard break in the middle of a run of text (Carsten,
//! 2026-11-30, NOC-614, Q3 B). A block holds its text in Yjs texts, and an
//! inline node is a child between two of them, so a node in the middle of
//! one splits it: the characters on one side of the node are deleted and
//! written anew as a text of their own, with the formatting they have.
//! The core splits only when that side lies inside the quote, so it never
//! rewrites what the agent did not quote, and refuses the edit otherwise;
//! when both sides lie inside, it rewrites the shorter one. A person who
//! types on the rewritten side meanwhile may find the keystrokes on the
//! other side of the node.
//!
//! Which atoms lie inside the quote comes from where each atom starts in
//! the Markdown the touched blocks read back as ([`mark`]).

use std::ops::Range;

use yrs::types::Attrs;
use yrs::types::text::YChange;
use yrs::types::xml::{XmlFragment, XmlTextPrelim};
use yrs::{Any, Out, Text, TransactionMut, XmlTextRef};

use super::diff::{Cursor, Refused, length};
use super::view::{At, Content, Old};

/// Marks in `old`, the touched blocks, which atoms of each lie inside
/// `quote`, a range of the Markdown they read back as, by `offsets`, where
/// each of their atoms starts in it. When the atoms and the offsets do not
/// line up, no block is marked, and no split is made.
pub(super) fn mark(old: &mut [Old], offsets: &[usize], quote: &Range<usize>) {
    fn count(old: &Old) -> usize {
        match &old.block.content {
            Content::Inline(atoms) => atoms.len(),
            Content::Kept(_) => 1,
            Content::Blocks(_) => old.children.iter().map(count).sum(),
            Content::Leaf | Content::Opaque => 0,
        }
    }
    fn walk(old: &mut Old, offsets: &[usize], next: &mut usize, quote: &Range<usize>) {
        match &old.block.content {
            Content::Inline(atoms) => {
                let mine = &offsets[*next..*next + atoms.len()];
                let before = |end: usize| mine.iter().filter(|at| **at < end).count();
                old.quote = Some(before(quote.start)..before(quote.end));
                *next += atoms.len();
            }
            Content::Kept(_) => *next += 1,
            Content::Blocks(_) => {
                for child in &mut old.children {
                    walk(child, offsets, next, quote);
                }
            }
            Content::Leaf | Content::Opaque => {}
        }
    }
    if old.iter().map(count).sum::<usize>() != offsets.len() {
        return;
    }
    let mut next = 0;
    for o in old {
        walk(o, offsets, &mut next, quote);
    }
}

/// A split made: where the node goes now, how many children it added to
/// the block, and by how much it moved the characters the split text
/// keeps.
pub(super) struct Split {
    pub(super) cursor: Cursor,
    pub(super) children: u32,
    pub(super) shift: i64,
}

/// Splits `text`, child `child` of `old`'s element, `at` UTF-16 units in,
/// where a node goes; the atoms of `old` from `middle_end` on are the ones
/// the edit keeps after what it replaces. When the side after the node
/// holds characters the edit replaces, they stay in `text` before the
/// node, and go when the edit deletes them.
pub(super) fn split(
    txn: &mut TransactionMut,
    old: &Old,
    text: &XmlTextRef,
    child: u32,
    at: u32,
    middle_end: usize,
) -> Result<Split, Refused> {
    let quote = old.quote.clone().ok_or(Refused)?;
    let len = length(txn, text);
    let mine: Vec<usize> = (0..old.atoms.len())
        .filter(|k| matches!(&old.atoms[*k], At::Char { text: t, .. } if t == text))
        .collect();
    let (Some(&first), Some(&last)) = (mine.first(), mine.last()) else {
        return Err(Refused);
    };
    // Where the characters the edit keeps after the node start.
    let kept = match old.atoms.get(middle_end.max(first)) {
        Some(At::Char {
            text: t, offset, ..
        }) if t == text && middle_end <= last => *offset,
        _ => len,
    };
    let before = quote.start <= first;
    let after = kept == len || quote.end > last;
    let rewrite_after = match (before, after) {
        (true, true) => len - kept < at,
        (false, true) => true,
        (true, false) => false,
        (false, false) => return Err(Refused),
    };
    if rewrite_after {
        let mut children = 0;
        if kept < len {
            let runs = runs(txn, text, kept..len)?;
            let new = old.element.insert(txn, child + 1, XmlTextPrelim::new(""));
            write(txn, &new, &runs);
            text.remove_range(txn, kept, len - kept);
            children = 1;
        }
        return Ok(Split {
            cursor: Cursor::Text(text.clone(), child, kept),
            children,
            shift: 0,
        });
    }
    let runs = runs(txn, text, 0..at)?;
    let new = old.element.insert(txn, child, XmlTextPrelim::new(""));
    write(txn, &new, &runs);
    text.remove_range(txn, 0, at);
    Ok(Split {
        cursor: Cursor::Text(new, child, at),
        children: 1,
        shift: -i64::from(at),
    })
}

/// The characters of `text` in `range`, in UTF-16 units, as runs with
/// their formatting attributes, or `Refused` when the range holds anything
/// but characters.
fn runs(
    txn: &TransactionMut,
    text: &XmlTextRef,
    range: Range<u32>,
) -> Result<Vec<(String, Attrs)>, Refused> {
    let mut out = Vec::new();
    let mut offset = 0;
    for chunk in text.diff(txn, YChange::identity) {
        let Out::Any(Any::String(run)) = &chunk.insert else {
            if range.contains(&offset) {
                return Err(Refused);
            }
            offset += 1;
            continue;
        };
        let mut piece = String::new();
        for c in run.chars() {
            if range.contains(&offset) {
                piece.push(c);
            }
            offset += c.len_utf16() as u32;
        }
        if !piece.is_empty() {
            out.push((piece, chunk.attributes.map(|a| *a).unwrap_or_default()));
        }
    }
    Ok(out)
}

/// Writes `runs` into the empty `text`.
fn write(txn: &mut TransactionMut, text: &XmlTextRef, runs: &[(String, Attrs)]) {
    let mut offset = 0;
    for (run, attrs) in runs {
        text.insert_with_attributes(txn, offset, run, attrs.clone());
        offset += run.encode_utf16().count() as u32;
    }
}
