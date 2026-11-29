//! What an index through a reference costs a device (RFC 0018, "What it
//! costs"; NOC-570), natively and in the browser: RFC 0018's example with
//! 10,001 projects in a shared space and 30,000 filings in a private one,
//! each filing in the index `active`, the filings of one area whose
//! project is active, by the project's priority.
//!
//! One project, the hub, is named by 10,002 filings; 9,999 projects by two
//! each; one by none. The steps, each its own call, so that whoever calls
//! them times them, `main` natively and the worker of
//! `scripts/through-cost/` in a browser:
//!
//! - `setup`: opens the view with the model without `active`, folds the
//!   projects and the filings, and gives the database's size;
//! - `add_index`: opens it again with `active`, which fills every filing's
//!   through columns, and gives the size again;
//! - `change(n)`: one change to the priority of project `n`;
//! - `page`: a page of 100 filings of one area, with each project read;
//! - `plans`: the query plans of `active`.
//!
//! The doubles of `tests/support/member.rs` stand in for keys, as in the
//! browser view's harness.

#[path = "../tests/support/member.rs"]
mod member;

use std::collections::BTreeSet;

use ncdb_core::basic::{BasicValue, Kind, Write};
use ncdb_core::cbor::Value;
use ncdb_core::change::{Header, Kind as ChangeKind, Operation, Payload};
use ncdb_core::clock::Hlc;
use ncdb_core::field_op;
use ncdb_core::ids::{ChangeId, ObjectId, OperationId, SpaceId};
use ncdb_core::model_lock::ModelLock;
use ncdb_core::reference::{self, Reference, Target};
use ncdb_core::view::{Error, View};

use member::{Control, FOUNDER, GOOD, SUITE, frame, member};

const PRIVATE: SpaceId = SpaceId([0x11; 16]);
const SHARED: SpaceId = SpaceId([0x22; 16]);

/// The projects named by two filings each.
const PAIRED: u32 = 9_999;
/// The filings that name the hub.
const HUB_FILINGS: u32 = 10_002;
/// The areas the filings spread over.
const AREAS: u32 = 50;
/// How many objects one change holds.
const BATCH: usize = 500;

/// The hub, named by [`HUB_FILINGS`] filings.
pub const HUB: u32 = 0;
/// A project named by two filings.
pub const PAIR: u32 = 1;
/// A project no filing names.
pub const LONE: u32 = PAIRED + 1;

const INDEX: &str = r#", "active": { "equal": 2, "fields": [
  { "direction": "asc", "field": "area" },
  { "direction": "asc", "field": "project.state" },
  { "direction": "desc", "field": "project.priority" }
], "since": 1 }"#;

fn lock_with(extra: &str) -> ModelLock {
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
    ModelLock::from_json(&text).expect("the lock reads")
}

/// The id of object `n` of the kind `kind`.
fn id(kind: u8, n: u32) -> ObjectId {
    let mut bytes = [0; 16];
    bytes[0] = kind;
    bytes[12..].copy_from_slice(&n.to_be_bytes());
    ObjectId(bytes)
}

fn project(n: u32) -> ObjectId {
    id(1, n)
}

fn area(n: u32) -> ObjectId {
    id(2, n)
}

fn filing(n: u32) -> ObjectId {
    id(3, n)
}

fn to(space: SpaceId, object: ObjectId) -> Value {
    reference::value(Target { space, object })
}

/// A view and what it writes with.
pub struct Session {
    view: View,
    control: Control,
    sequences: std::collections::BTreeMap<SpaceId, u64>,
    stamp: u64,
}

impl Session {
    fn open(path: &std::path::Path, through: bool) -> Result<Session, Error> {
        let mut control = Control::default();
        control.keys.insert(1);
        let lock = lock_with(if through { INDEX } else { "" });
        Ok(Session {
            view: View::open(path, &lock)?,
            control,
            sequences: Default::default(),
            stamp: 0,
        })
    }

    fn write(&mut self, space: SpaceId, operations: Vec<Operation>) -> Result<(), Error> {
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
        self.view.receive(&frame(header, GOOD), &mut self.control)?;
        Ok(())
    }

    fn written(&mut self, value: Value) -> Write {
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

    fn priority(&mut self, n: u32, priority: u64) -> Operation {
        let write = self.written(Value::Unsigned(priority));
        let integer = BasicValue {
            kind: Kind::Integer,
        };
        field_op::encode(&integer, &write, project(n), "projects", "priority")
    }

    fn project_ops(&mut self, n: u32) -> Vec<Operation> {
        let choice = BasicValue {
            kind: Kind::Choice(["active".to_owned(), "done".to_owned()].into()),
        };
        let state = if n.is_multiple_of(2) {
            "active"
        } else {
            "done"
        };
        let state = self.written(Value::Text(state.into()));
        vec![
            field_op::create(project(n), "projects"),
            field_op::encode(&choice, &state, project(n), "projects", "state"),
            self.priority(n, u64::from(n % 997)),
        ]
    }

    fn filing_ops(&mut self, n: u32, of: u32, under: u32) -> Vec<Operation> {
        let refs = |collection: &str| Reference {
            collections: [collection.to_owned()].into(),
        };
        let project_ref = self.written(to(SHARED, project(of)));
        let area_ref = self.written(to(PRIVATE, area(under)));
        vec![
            field_op::create(filing(n), "projectAreas"),
            field_op::encode(
                &refs("projects"),
                &project_ref,
                filing(n),
                "projectAreas",
                "project",
            ),
            field_op::encode(&refs("areas"), &area_ref, filing(n), "projectAreas", "area"),
        ]
    }

    /// Folds `operations` in changes of [`BATCH`] objects each.
    fn write_all(&mut self, space: SpaceId, objects: Vec<Vec<Operation>>) -> Result<(), Error> {
        for batch in objects.chunks(BATCH) {
            self.write(space, batch.iter().flatten().cloned().collect())?;
        }
        Ok(())
    }

    /// The projects, the areas and the filings.
    pub fn fill(&mut self) -> Result<(), Error> {
        let projects: Vec<_> = (0..=LONE).map(|n| self.project_ops(n)).collect();
        self.write_all(SHARED, projects)?;
        let areas: Vec<_> = (0..AREAS)
            .map(|n| vec![field_op::create(area(n), "areas")])
            .collect();
        self.write_all(PRIVATE, areas)?;
        let mut filings = Vec::new();
        let mut n = 0;
        for i in 0..HUB_FILINGS {
            filings.push(self.filing_ops(n, HUB, i % AREAS));
            n += 1;
        }
        for p in PAIR..=PAIRED {
            for k in 0..2 {
                filings.push(self.filing_ops(n, p, (p + k) % AREAS));
                n += 1;
            }
        }
        self.write_all(PRIVATE, filings)
    }

    /// One change to the priority of project `n`.
    pub fn change(&mut self, n: u32, priority: u64) -> Result<(), Error> {
        let operation = self.priority(n, priority);
        self.write(SHARED, vec![operation])
    }

    /// A page of 100 filings of area 1 whose project is active, with each
    /// project read where it resolves; how many it read.
    pub fn page(&self) -> Result<usize, Error> {
        let page = self.view.page(
            "projectAreas",
            "active",
            &[to(PRIVATE, area(1)), Value::Text("active".into())],
            None,
            100,
        )?;
        let mut read = 0;
        for (space, object) in &page.rows {
            self.view.get(*space, "projectAreas", *object)?;
            for (_, at, target) in
                self.view
                    .through_targets("projectAreas", "active", *space, *object)?
            {
                if self.view.get(at, "projects", target)?.is_some() {
                    read += 1;
                }
            }
        }
        Ok(read)
    }

    /// The same page's rows alone, without reading an object: one walk of
    /// the index.
    pub fn walk(&self) -> Result<usize, Error> {
        let page = self.view.page(
            "projectAreas",
            "active",
            &[to(PRIVATE, area(1)), Value::Text("active".into())],
            None,
            100,
        )?;
        Ok(page.rows.len())
    }

    /// The query plans of `active`.
    pub fn plans(&self) -> Result<Vec<String>, Error> {
        self.view.plans("projectAreas", "active")
    }
}

/// The size in bytes of the closed database at `path`.
pub fn size(path: &std::path::Path) -> Result<u64, rusqlite::Error> {
    let conn = rusqlite::Connection::open(path)?;
    let pages: i64 = conn.query_row("PRAGMA page_count", [], |row| row.get(0))?;
    let size: i64 = conn.query_row("PRAGMA page_size", [], |row| row.get(0))?;
    Ok(u64::try_from(pages * size).unwrap_or(0))
}

/// How many filings the model holds.
pub const FILINGS: u32 = HUB_FILINGS + 2 * PAIRED;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::time::Instant;
    let path =
        std::env::temp_dir().join(format!("ncdb-through-cost-{}.sqlite", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let ms = |start: Instant| start.elapsed().as_secs_f64() * 1000.0;
    let mut session = Session::open(&path, false)?;
    session.fill()?;
    drop(session);
    let before = size(&path)?;
    let start = Instant::now();
    let session = Session::open(&path, true)?;
    let fill = ms(start);
    drop(session);
    let after = size(&path)?;
    // Opening a view that needs nothing filled, to tell the fill from the
    // open around it.
    let start = Instant::now();
    let mut session = Session::open(&path, true)?;
    let open = ms(start);
    let median = |session: &mut Session, n: u32, runs: u64| -> Result<f64, Error> {
        let mut times = Vec::new();
        for run in 0..runs {
            let start = Instant::now();
            session.change(n, 2_000 + run)?;
            times.push(ms(start));
        }
        times.sort_by(f64::total_cmp);
        Ok(times[times.len() / 2])
    };
    let lone = median(&mut session, LONE, 51)?;
    let pair = median(&mut session, PAIR, 51)?;
    let hub = median(&mut session, HUB, 11)?;
    let mut pages = Vec::new();
    let mut read = 0;
    for _ in 0..51 {
        let start = Instant::now();
        read = session.page()?;
        pages.push(ms(start));
    }
    pages.sort_by(f64::total_cmp);
    let mut walks = Vec::new();
    for _ in 0..51 {
        let start = Instant::now();
        session.walk()?;
        walks.push(ms(start));
    }
    walks.sort_by(f64::total_cmp);
    println!(
        "{}",
        serde_json::json!({
            "filings": FILINGS,
            "foldNoFilingsMs": lone,
            "foldTwoFilingsMs": pair,
            "foldHubMs": hub,
            "pageMs": pages[pages.len() / 2],
            "walkMs": walks[walks.len() / 2],
            "pageRead": read,
            "plans": session.plans()?,
            "bytesPerFiling": (after - before) as f64 / f64::from(FILINGS),
            "fillMs": fill,
            "openMs": open,
        })
    );
    drop(session);
    let _ = std::fs::remove_file(&path);
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {}

/// The exports the worker calls; the worker times each.
#[cfg(target_arch = "wasm32")]
mod exports {
    use std::cell::RefCell;
    use std::path::Path;

    use ncdb_core::view::browser;
    use wasm_bindgen::prelude::*;

    use super::Session;

    thread_local! {
        static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
    }

    fn js(error: impl std::fmt::Display) -> JsError {
        JsError::new(&error.to_string())
    }

    fn with<T>(f: impl FnOnce(&mut Session) -> Result<T, JsError>) -> Result<T, JsError> {
        SESSION.with_borrow_mut(|session| f(session.as_mut().ok_or(js("no view is open"))?))
    }

    /// Installs the browser's VFS; resolves to where views live.
    #[wasm_bindgen]
    pub async fn install() -> Result<String, JsError> {
        let storage = browser::install().await.map_err(js)?;
        Ok(format!("{storage:?}"))
    }

    /// Opens the view at `path`, with the index `active` when `through`.
    #[wasm_bindgen]
    pub fn open(path: String, through: bool) -> Result<(), JsError> {
        let session = Session::open(Path::new(&path), through).map_err(js)?;
        SESSION.with_borrow_mut(|open| *open = Some(session));
        Ok(())
    }

    #[wasm_bindgen]
    pub fn close() {
        SESSION.with_borrow_mut(|open| *open = None);
    }

    #[wasm_bindgen]
    pub fn fill() -> Result<(), JsError> {
        with(|session| session.fill().map_err(js))
    }

    #[wasm_bindgen]
    pub fn change(n: u32, priority: u32) -> Result<(), JsError> {
        with(|session| session.change(n, u64::from(priority)).map_err(js))
    }

    #[wasm_bindgen]
    pub fn page() -> Result<usize, JsError> {
        with(|session| session.page().map_err(js))
    }

    #[wasm_bindgen]
    pub fn walk() -> Result<usize, JsError> {
        with(|session| session.walk().map_err(js))
    }

    #[wasm_bindgen]
    pub fn plans() -> Result<Vec<String>, JsError> {
        with(|session| session.plans().map_err(js))
    }

    /// The size in bytes of the closed database at `path`.
    #[wasm_bindgen]
    pub fn size(path: String) -> Result<f64, JsError> {
        super::size(Path::new(&path)).map(|n| n as f64).map_err(js)
    }

    #[wasm_bindgen]
    pub fn filings() -> u32 {
        super::FILINGS
    }

    /// The projects a change can name: the hub, one of two filings, and
    /// one of none.
    #[wasm_bindgen]
    pub fn projects() -> Vec<u32> {
        vec![super::HUB, super::PAIR, super::LONE]
    }
}
