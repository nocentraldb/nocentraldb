//! Queries and pages (RFC 0009, "Queries and indexes"): a query names a
//! declared index, the values of its equality prefix, a page size and an
//! optional cursor, and a page holds at most that many objects in index
//! order. There is nothing else: no filter on a field outside the index,
//! no sort of the app's choosing, no SQL (GENESIS.md, principle 6).
//!
//! A query and a cursor hold plaintext field values, so their `Debug`
//! output names only the index.

use std::borrow::Borrow;
use std::collections::BTreeMap;

use ncdb_core::cbor;
use ncdb_core::ids::SpaceId as CoreSpaceId;
use ncdb_core::view::{self, QueryError, View};

use crate::db::{Db, Inner, lock};
use crate::error::{Error, ErrorCode};
use crate::object::Object;
use crate::space::Space;
use crate::value::Value;

/// A query: a declared index, from [`Db::index`], the values of its
/// equality prefix, a page size and where the page starts.
#[derive(Clone)]
pub struct Query {
    collection: String,
    index: String,
    equal: Vec<Value>,
    take: usize,
    after: Option<Cursor>,
}

/// Where the page after another starts: the position after its last item.
/// It holds plaintext field values; it never leaves the device in the
/// SDK's design, and prints as `[redacted]`.
#[derive(Clone, PartialEq)]
pub struct Cursor(view::Cursor);

/// One page of a query: its objects in index order, the cursor after the
/// last one, and whether more objects follow it.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// The objects, in index order, each with its space.
    pub items: Vec<Object>,
    /// Where the next page starts; `None` when the page is not full.
    pub cursor: Option<Cursor>,
    /// Whether the index holds objects after this page.
    pub has_more: bool,
}

impl std::fmt::Debug for Query {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Query")
            .field("collection", &self.collection)
            .field("index", &self.index)
            .field("take", &self.take)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Cursor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Cursor([redacted])")
    }
}

impl Query {
    /// Fixes the index's leading fields, as many as its equality prefix
    /// declares, no more and no fewer. [`Value::clear`] fixes a field to
    /// unset (RFC 0006, "Declared indexes and ordered pages").
    pub fn equal<V: Into<Value>>(mut self, values: impl IntoIterator<Item = V>) -> Query {
        self.equal = values.into_iter().map(Into::into).collect();
        self
    }

    /// Fixes the index's `where` fields, one value each, in their order:
    /// the same call as [`Query::equal`], named after the schema's `where`
    /// (RFC 0018, "Named equality and order in an index"), which is a keyword in Rust.
    pub fn where_eq<V: Into<Value>>(self, values: impl IntoIterator<Item = V>) -> Query {
        self.equal(values)
    }

    /// The page size: 50 unless set, at most 1000; a larger size is `InvalidValue`.
    pub fn take(mut self, n: usize) -> Query {
        self.take = n;
        self
    }

    /// Starts the page after `cursor`, the cursor of a page of this query.
    pub fn after(mut self, cursor: Cursor) -> Query {
        self.after = Some(cursor);
        self
    }

    pub(crate) fn collection(&self) -> &str {
        &self.collection
    }

    /// The page of this query in the view: in `space` for an index that
    /// runs in one space, across every space otherwise.
    pub(crate) fn page(&self, inner: &Inner, space: Option<CoreSpaceId>) -> Result<Page, Error> {
        let equal: Vec<cbor::Value> = self
            .equal
            .iter()
            .map(|value| {
                if value.is_clear() {
                    Ok(cbor::Value::Null)
                } else {
                    value.to_cbor().ok_or_else(|| refused(QueryError::Equality))
                }
            })
            .collect::<Result<_, _>>()?;
        let after = self.after.as_ref().map(|cursor| &cursor.0);
        let page = lookup(&inner.view, space, self, &equal, after, self.take)?;
        let has_more = match &page.next {
            Some(next) => !lookup(&inner.view, space, self, &equal, Some(next), 1)?
                .rows
                .is_empty(),
            None => false,
        };
        let through = inner
            .model
            .index(&self.collection, &self.index)
            .is_some_and(|index| index.keys.iter().any(|(key, _)| key.contains('.')));
        let items = page
            .rows
            .iter()
            .map(|(space, id)| {
                let object =
                    Object::read(inner, *space, &self.collection, *id)?.ok_or_else(|| {
                        Error::new(
                            ErrorCode::StorageFailed,
                            crate::texts::error::INDEX_ROW_WITHOUT_OBJECT,
                        )
                    })?;
                if !through {
                    return Ok(object);
                }
                Ok(object.with_targets(targets(inner, self, *space, *id)?))
            })
            .collect::<Result<_, _>>()?;
        Ok(Page {
            items,
            cursor: page.next.map(Cursor),
            has_more,
        })
    }
}

/// The targets of one item of a page through a reference, as the bridge
/// gives them: each its reference's name, its collection and the object as
/// a read gives it.
#[cfg(any(test, feature = "bridge"))]
pub(crate) type Targets = Vec<(String, String, Object)>;

#[cfg(any(test, feature = "bridge"))]
impl Query {
    /// The targets of each item of `page`, a page of this query, as the
    /// bridge gives them to the TypeScript SDK as `$targets`: each with
    /// its reference's name and its collection. Empty for an item read
    /// through any other index.
    pub(crate) fn targets(&self, _inner: &Inner, page: &Page) -> Result<Vec<Targets>, Error> {
        Ok(page
            .items
            .iter()
            .map(|item| {
                item.targets()
                    .iter()
                    .map(|(reference, target)| {
                        (
                            reference.clone(),
                            target.collection().to_owned(),
                            target.clone(),
                        )
                    })
                    .collect()
            })
            .collect())
    }
}

/// The target of each reference that the index of `query`, an index
/// through a reference, reads through for the row `id` of `space`, where it
/// resolves (RFC 0018, "Which rows it holds"), as a read of it in its own
/// space gives it.
fn targets(
    inner: &Inner,
    query: &Query,
    space: CoreSpaceId,
    id: ncdb_core::ids::ObjectId,
) -> Result<BTreeMap<String, Object>, Error> {
    let found = inner
        .view
        .through_targets(&query.collection, &query.index, space, id)
        .map_err(crate::error::storage)?;
    let mut read = BTreeMap::new();
    for (reference, space, id) in found {
        let collections = match inner.model.field(&query.collection, &reference) {
            Some(view::Field::Ref(r)) => r.collections.clone(),
            Some(view::Field::Link(l)) => l.collections.clone(),
            _ => Default::default(),
        };
        for collection in &collections {
            if let Some(object) = Object::read(inner, space, collection, id)? {
                read.insert(reference, object);
                break;
            }
        }
    }
    Ok(read)
}

fn lookup(
    view: &View,
    space: Option<CoreSpaceId>,
    query: &Query,
    equal: &[cbor::Value],
    after: Option<&view::Cursor>,
    limit: usize,
) -> Result<view::Page, Error> {
    let (collection, index) = (&query.collection, &query.index);
    match space {
        None => view.page(collection, index, equal, after, limit),
        Some(space) => view.page_in(space, collection, index, equal, after, limit),
    }
    .map_err(|error| match error {
        view::Error::Query(error) => refused(error),
        error => crate::error::storage(error),
    })
}

/// The error of a query the view refused.
fn refused(error: QueryError) -> Error {
    let (code, message) = match error {
        QueryError::Cursor => (
            ErrorCode::CursorOfAnotherModel,
            crate::texts::error::CURSOR_OF_ANOTHER_QUERY,
        ),
        QueryError::UnknownIndex => (
            ErrorCode::NotFound,
            crate::texts::error::NO_SUCH_INDEX_QUERIED,
        ),
        QueryError::Equality => (
            ErrorCode::InvalidValue,
            crate::texts::error::EQUALITY_PREFIX,
        ),
        QueryError::PageSize => (ErrorCode::InvalidValue, crate::texts::error::PAGE_SIZE),
        QueryError::Space => (ErrorCode::InvalidValue, crate::texts::error::INDEX_SCOPE),
    };
    Error::new(code, message)
}

impl Db {
    /// The declared index `name` of `collection`, as a query of its first
    /// page; `NotFound` when the model declares no such index.
    pub fn index(&self, collection: &str, name: &str) -> Result<Query, Error> {
        let inner = self.lock();
        match inner.model.index(collection, name) {
            Some(_) => Ok(Query {
                collection: collection.to_owned(),
                index: name.to_owned(),
                equal: Vec::new(),
                take: View::DEFAULT_PAGE,
                after: None,
            }),
            None => Err(Error::new(
                ErrorCode::NotFound,
                crate::texts::error::no_such_index(name, collection),
            )),
        }
    }

    /// Runs `query`, of an index that spans every space of the member.
    pub async fn find(&self, query: impl Borrow<Query>) -> Result<Page, Error> {
        query.borrow().page(&self.lock(), None)
    }
}

impl Space {
    /// Runs `query`, of an index that runs in one space, in this space.
    pub async fn find(&self, query: impl Borrow<Query>) -> Result<Page, Error> {
        query.borrow().page(&lock(self.inner()), Some(self.id().0))
    }
}
