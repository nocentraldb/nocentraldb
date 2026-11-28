//! The structure check (RFC 0013, "Folding"): an update read against the
//! field's document as the fold holds it at the update's place in stamp
//! order. [`super::read`] reads an update alone; this check asks that
//! everything an update names is in the document or the update itself, and
//! that it names each place the way writers of Yjs updates do, so that the
//! fold is deterministic and every reader of the document places each item
//! alike:
//!
//! - the update continues each of its clients where the document holds
//!   it, without a gap or a skipped range, and deletes only ids the
//!   document or the update holds;
//! - every id an item names, its origin, its right origin or its parent,
//!   is held;
//! - a parent an item names by id is an item that holds a type, or one
//!   that is deleted or collected;
//! - an item's origin and right origin, when it names both, lie in one
//!   parent under one key, or both in collected ranges, the content of a
//!   deleted type; and when both lie in one item, the origin comes first.
//!
//! So nothing an update adds waits for something that has not arrived. The
//! check reads only the document and the update, so every member that
//! folds the same operations in stamp order refuses the same ones.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::{
    ANY, BINARY, Cursor, DELETED, DOC, EMBED, FORMAT, GC, HAS_ORIGIN, HAS_PARENT_SUB,
    HAS_RIGHT_ORIGIN, Id, JSON, KIND, Malformed, SKIP, STRING, TYPE,
};

/// Whether `update` fits `document`, the field's document as the core
/// writes it (empty while nothing is written): see the module. `update`
/// has passed [`super::read`].
pub fn fits(document: &[u8], update: &[u8]) -> bool {
    let (Ok(held), Ok(new)) = (structs(document), structs(update)) else {
        return false;
    };
    let mut index = Index::default();
    for (client, list) in &held.clients {
        index.add(*client, list, true);
    }
    for (client, list) in &new.clients {
        let gap = list.first().is_some_and(|s| s.clock > index.next(*client));
        if gap || list.iter().any(|s| s.kind == SKIP) {
            return false;
        }
        index.add(*client, list, false);
    }
    let deletes_held = new
        .deletes
        .iter()
        .all(|(client, clock, len)| clock + len <= index.next(*client));
    if !deletes_held {
        return false;
    }
    let mut memo = Memo::new();
    new.clients.iter().all(|(client, list)| {
        list.iter().filter(|s| s.kind != GC).all(|s| {
            index.place_of(&mut memo, (*client, s.clock)) != Place::Refused
                && neighbours_agree(&index, &mut memo, s)
        })
    })
}

/// Both origins, when an item names both, lie in one parent under one key,
/// or both in collected ranges.
fn neighbours_agree(index: &Index, memo: &mut Memo, s: &Struct) -> bool {
    let (Some(origin), Some(right)) = (s.origin, s.right) else {
        return true;
    };
    // Within one item, ids run left to right.
    let same_item = origin.0 == right.0
        && index
            .get(origin)
            .is_some_and(|o| right.1 >= o.clock && right.1 < o.clock + o.len);
    if same_item && right.1 <= origin.1 {
        return false;
    }
    match (index.place_of(memo, origin), index.place_of(memo, right)) {
        (Place::Refused, _) | (_, Place::Refused) => false,
        (a, b) => a == b,
    }
}

/// The parent of an item: a root by name, or the item that holds the type.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Parent {
    Root(Vec<u8>),
    Type(Id),
}

/// Where an item lies, as the document and the update tell.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Place {
    /// In this parent, under this key.
    In(Parent, Option<Vec<u8>>),
    /// In a collected range or a deleted type: content no reader shows.
    Collected,
    /// It names an id that is not held, or names its place in a way no
    /// writer does.
    Refused,
}

type Memo = HashMap<Id, Place>;

/// One struct as the encoding states it.
#[derive(Clone, Debug)]
struct Struct {
    clock: u64,
    len: u64,
    kind: u8,
    origin: Option<Id>,
    right: Option<Id>,
    /// Stated only without origins: the parent and the key in it.
    parent: Option<(Stated, Option<Vec<u8>>)>,
}

/// A parent as an item states it.
#[derive(Clone, Debug)]
enum Stated {
    Root(Vec<u8>),
    Id(Id),
}

/// The structs of one update or document, by client in clock order, and
/// its delete set as (client, clock, length).
struct Structs {
    clients: BTreeMap<u64, Vec<Struct>>,
    deletes: Vec<(u64, u64, u64)>,
}

/// Every struct of the document and the update, by client in clock order.
#[derive(Default)]
struct Index {
    clients: BTreeMap<u64, Vec<Struct>>,
}

impl Index {
    /// Adds a client's structs: the document's as they are, then the
    /// update's from where the document ends. A skipped range holds
    /// nothing.
    fn add(&mut self, client: u64, list: &[Struct], held: bool) {
        let entry = self.clients.entry(client).or_default();
        let next = entry.last().map_or(0, |s| s.clock + s.len);
        for s in list {
            if (!held && s.clock < next) || s.kind == SKIP {
                continue;
            }
            entry.push(s.clone());
        }
    }

    /// The clock after the last one held for `client`.
    fn next(&self, client: u64) -> u64 {
        self.clients
            .get(&client)
            .and_then(|list| list.last().map(|s| s.clock + s.len))
            .unwrap_or(0)
    }

    /// The struct that holds `id`.
    fn get(&self, id: Id) -> Option<&Struct> {
        let list = self.clients.get(&id.0)?;
        let at = list.partition_point(|s| s.clock + s.len <= id.1);
        list.get(at).filter(|s| s.clock <= id.1)
    }

    /// Where the item that holds `id` lies, following its origins. A loop,
    /// not recursion: a chain of origins is as long as the text typed one
    /// character after another.
    fn place_of(&self, memo: &mut Memo, id: Id) -> Place {
        // Each step takes the place of the next one, or, for a parent
        // named by id, lies in that type once the type itself is placed.
        let mut chain: Vec<(Id, Option<Place>)> = Vec::new();
        let mut seen = HashSet::new();
        let mut at = id;
        let mut end = loop {
            let Some(s) = self.get(at) else {
                break Place::Refused;
            };
            let key = (at.0, s.clock);
            if let Some(known) = memo.get(&key) {
                break known.clone();
            }
            if !seen.insert(key) {
                break Place::Refused;
            }
            if s.kind == GC {
                break Place::Collected;
            }
            match (&s.parent, s.origin, s.right) {
                (Some((Stated::Root(name), sub)), _, _) => {
                    chain.push((key, None));
                    break Place::In(Parent::Root(name.clone()), sub.clone());
                }
                (Some((Stated::Id(p), sub)), _, _) => match self.get(*p) {
                    None => break Place::Refused,
                    // A deleted type keeps no content: what names it as a
                    // parent is shown by no reader.
                    Some(h) if h.kind == GC || h.kind == DELETED => {
                        chain.push((key, None));
                        break Place::Collected;
                    }
                    Some(h) if h.kind != TYPE || h.clock != p.1 => break Place::Refused,
                    Some(_) => {
                        chain.push((key, Some(Place::In(Parent::Type(*p), sub.clone()))));
                        at = *p;
                    }
                },
                (None, Some(next), _) | (None, None, Some(next)) => {
                    chain.push((key, None));
                    at = next;
                }
                (None, None, None) => break Place::Refused,
            }
        };
        for (key, own) in chain.into_iter().rev() {
            if let (Some(parent), Place::In(..)) = (&own, &end) {
                end = parent.clone();
            }
            memo.insert(key, end.clone());
        }
        end
    }
}

/// The structs and the delete set of `bytes`.
fn structs(bytes: &[u8]) -> Result<Structs, Malformed> {
    let mut out = Structs {
        clients: BTreeMap::new(),
        deletes: Vec::new(),
    };
    if bytes.is_empty() {
        return Ok(out);
    }
    let mut cursor = Cursor::new(bytes);
    for _ in 0..cursor.count()? {
        let n = cursor.count()?;
        let client = cursor.client()?;
        let mut clock = cursor.clock()?;
        let list = out.clients.entry(client).or_default();
        for _ in 0..n {
            let s = one(&mut cursor, clock)?;
            clock += s.len;
            list.push(s);
        }
    }
    for _ in 0..cursor.count()? {
        let client = cursor.client()?;
        for _ in 0..cursor.count()? {
            let clock = cursor.clock()?;
            let len = cursor.length(clock)?;
            out.deletes.push((client, clock, len));
        }
    }
    Ok(out)
}

fn one(cursor: &mut Cursor<'_>, clock: u64) -> Result<Struct, Malformed> {
    let info = cursor.byte()?;
    let kind = info & KIND;
    let bare = |len| Struct {
        clock,
        len,
        kind,
        origin: None,
        right: None,
        parent: None,
    };
    if kind == GC || kind == SKIP {
        return Ok(bare(cursor.length(clock)?));
    }
    let origin = (info & HAS_ORIGIN != 0).then(|| cursor.id()).transpose()?;
    let right = (info & HAS_RIGHT_ORIGIN != 0)
        .then(|| cursor.id())
        .transpose()?;
    let mut parent = None;
    if origin.is_none() && right.is_none() {
        let stated = match cursor.uint32()? {
            1 => Stated::Root(cursor.string()?.as_bytes().to_vec()),
            _ => Stated::Id(cursor.id()?),
        };
        let sub = (info & HAS_PARENT_SUB != 0)
            .then(|| cursor.string().map(|s| s.as_bytes().to_vec()))
            .transpose()?;
        parent = Some((stated, sub));
    }
    let len = match kind {
        DELETED => cursor.length(clock)?,
        JSON => {
            let n = cursor.count()?;
            for _ in 0..n {
                cursor.string()?;
            }
            n
        }
        BINARY => cursor.take_counted().map(|_| 1)?,
        STRING => cursor.string()?.encode_utf16().count() as u64,
        EMBED => cursor.json().map(|_| 1)?,
        FORMAT => cursor.string().and_then(|_| cursor.json()).map(|_| 1)?,
        TYPE => match cursor.uint32()? {
            3 | 5 => cursor.string().map(|_| 1)?,
            _ => 1,
        },
        ANY => {
            let n = cursor.count()?;
            for _ in 0..n {
                cursor.value()?;
            }
            n
        }
        DOC => cursor.string().and_then(|_| cursor.value()).map(|_| 1)?,
        _ => return Err(Malformed),
    };
    Ok(Struct {
        len,
        origin,
        right,
        parent,
        ..bare(len)
    })
}
