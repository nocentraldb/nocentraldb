//! The view keeps a rich-text field's decoded state and its Yrs document
//! between folds of the same field, and writes the state's bytes when the
//! fold's transaction ends (NOC-653, NOC-646 A). A run of folds reads the
//! field's state from `fs_<collection>` once and writes it once per
//! transaction; the bytes it writes are those a fold that reads the stored
//! bytes before every change writes, in every order of arrival, through a
//! refold in stamp order and an un-fold. A receive that rolls back, new
//! person keys, a rebuild and a write by another connection drop what the
//! view kept.
#![cfg(ncdb_rich_text)]

mod rich_text_support;
mod support;

#[path = "support/space.rs"]
mod space;
#[path = "support/view.rs"]
mod view_support;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::cbor::{Key, Value};
use ncdb_core::change::{Change, Operation};
use ncdb_core::checks::SealChecks;
use ncdb_core::field::FieldType;
use ncdb_core::field_op;
use ncdb_core::ids::{ObjectId, SpaceId};
use ncdb_core::membership::Role;
use ncdb_core::model_lock::{self, ModelLock};
use ncdb_core::rich_text::{RichText, client_id};
use ncdb_core::view::{FieldState, View};

use rich_text_support::{add_block, apply, bold, delete_text, doc, plain_text, type_text};
use space::Space;
use view_support::*;

const ALICE: u8 = 1;
const BOB: u8 = 2;
const CAROL: u8 = 3;
const T: ObjectId = ObjectId([0x11; 16]);
const BODY: &str = "body";
const NONCE: [u8; 8] = [3; 8];

/// The view tests' lock, with a rich-text body on tasks.
fn lock_with_body() -> ModelLock {
    let mut lock = lock();
    let mut field = lock.field(TASK, RANK).unwrap().clone();
    field.kind = model_lock::Kind::RichText;
    field.rule = 1;
    let task = lock.collections.get_mut(TASK).unwrap();
    task.fields.insert(BODY.into(), field);
    lock
}

/// [`lock_with_body`] one version before, without the tasks' rank: an
/// app rolled back to it rebuilds the view.
fn older_with_body() -> ModelLock {
    let mut lock = lock_with_body();
    let task = lock.collections.get_mut(TASK).unwrap();
    task.fields.remove(RANK).unwrap();
    task.indexes
        .retain(|_, index| index.fields.iter().all(|f| f.field != RANK));
    lock.model.version -= 1;
    lock
}

fn client(who: u8) -> u64 {
    client_id(&space::id(who), &NONCE)
}

/// Operation 5 on the task's body, listing `who`'s client id when the
/// update adds items.
fn body_op(who: u8, update: &[u8]) -> Operation {
    let adds = !ncdb_core::rich_text::update::read(update)
        .unwrap()
        .runs
        .is_empty();
    let clients = match adds {
        true => [(Key::Unsigned(client(who)), Value::Bytes(NONCE.to_vec()))].into(),
        false => Default::default(),
    };
    Operation::new(
        T,
        TASK.to_owned(),
        Some(BODY.to_owned()),
        5,
        Some(Value::Map(
            [
                (Key::Unsigned(1), Value::Bytes(update.to_vec())),
                (Key::Unsigned(2), Value::Map(clients)),
            ]
            .into(),
        )),
    )
}

/// The changes of a session on the body: Alice types, deletes and bolds
/// in her paragraph, and Carol, who saw Alice's first block, types into a
/// paragraph of her own between Alice's changes.
struct Session {
    space: Space,
    /// The control changes and the create, which every view receives first.
    setup: Vec<Change>,
    alice: Vec<Change>,
    carol: Vec<Change>,
}

fn session(alices: u32) -> Session {
    let mut space = Space::new(ALICE);
    let genesis = space.genesis.clone();
    let bob = space.add(ALICE, BOB, Role::Writer, &[&genesis]);
    let carol = space.add(ALICE, CAROL, Role::Writer, &[&bob]);
    let envelope = space.envelope(ALICE, BOB, &[&carol]);
    let create = space.sealed_at(ALICE, 100 << 16, vec![field_op::create(T, TASK)]);
    let setup = vec![genesis, bob, carol, envelope, create];

    let alice_doc = doc(client(ALICE));
    let first = add_block(&alice_doc, "paragraph", "A");
    let carol_doc = doc(client(CAROL));
    apply(&carol_doc, &first);
    let words = ["Ship ", "it ", "on ", "Friday ", "please, ", "or ", "not. "];
    let mut alice = vec![space.sealed_at(ALICE, 101 << 16, vec![body_op(ALICE, &first)])];
    let mut carol = Vec::new();
    let mut len = 1u32;
    for n in 1..alices {
        let update = match n {
            n if n % 17 == 0 && len > 3 => {
                len -= 2;
                delete_text(&alice_doc, 0, len - 1, 2)
            }
            n if n % 11 == 0 && len > 6 => bold(&alice_doc, 0, len - 5, 4),
            n => {
                let word = words[n as usize % words.len()];
                len += word.len() as u32;
                type_text(&alice_doc, 0, len - word.len() as u32, word)
            }
        };
        // Stamps interleave: Alice's even, Carol's odd.
        let stamp = (102 + 2 * u64::from(n)) << 16;
        alice.push(space.sealed_at(ALICE, stamp, vec![body_op(ALICE, &update)]));
        if n % 4 == 0 {
            let update = match n {
                4 => add_block(&carol_doc, "paragraph", "C"),
                _ => type_text(&carol_doc, 1, 1, "c"),
            };
            carol.push(space.sealed_at(CAROL, stamp + (1 << 16), vec![body_op(CAROL, &update)]));
        }
    }
    Session {
        space,
        setup,
        alice,
        carol,
    }
}

impl Session {
    /// Every change, in the order the authors wrote them.
    fn written(&self) -> Vec<&Change> {
        let mut changes: Vec<&Change> = self.setup.iter().collect();
        let mut carol = self.carol.iter();
        for (n, change) in self.alice.iter().enumerate() {
            changes.push(change);
            if n > 0 && n % 4 == 0 {
                changes.extend(carol.next());
            }
        }
        changes
    }

    fn checks(&self) -> SealChecks {
        SealChecks::new(self.space.space, space::key(BOB))
    }
}

/// The body's stored state bytes and its text.
fn body(view: &View, space: SpaceId) -> (Vec<u8>, String) {
    let row = view.get(space, TASK, T).unwrap().expect("the task");
    let Some(FieldState::RichText(state)) = row.fields.get(BODY) else {
        panic!("the body holds no rich-text state");
    };
    (RichText.state_bytes(state), plain_text(state.document()))
}

/// The body after `changes`, each received by a view opened for it alone,
/// so that every fold reads the state's stored bytes.
fn reference(session: &Session, changes: &[&Change]) -> (Vec<u8>, String) {
    let db = TempDb::new("rich-text-cache-reference");
    for change in changes {
        let mut view = View::open(&db.0, &lock_with_body()).unwrap();
        view.receive(change.bytes(), &mut session.checks()).unwrap();
    }
    let view = View::open(&db.0, &lock_with_body()).unwrap();
    body(&view, session.space.space)
}

/// The body after `changes`, received in batches of `batch` by one view.
fn kept(session: &Session, changes: &[&Change], batch: usize) -> (Vec<u8>, String) {
    let mut view = View::open_in_memory(&lock_with_body()).unwrap();
    let mut checks = session.checks();
    for part in changes.chunks(batch) {
        let frames: Vec<&[u8]> = part.iter().map(|c| c.bytes()).collect();
        view.receive_all(&frames, &mut checks).unwrap();
    }
    body(&view, session.space.space)
}

#[test]
fn a_batch_of_changes_to_one_field_reads_and_writes_its_state_once() {
    let session = session(40);
    let mut view = View::open_in_memory(&lock_with_body()).unwrap();
    let mut checks = session.checks();
    let (first, rest) = session.alice.split_at(1);
    for change in session.setup.iter().chain(first) {
        view.receive(change.bytes(), &mut checks).unwrap();
    }
    let frames: Vec<&[u8]> = rest.iter().map(|c| c.bytes()).collect();
    view.receive_all(&frames, &mut checks).unwrap();
    let work = view.fold_work();
    assert_eq!((work.state_reads, work.state_writes), (0, 1));
}

#[test]
fn changes_received_one_by_one_read_the_fields_state_once() {
    let session = session(20);
    let db = TempDb::new("rich-text-cache-one-by-one");
    let mut view = View::open(&db.0, &lock_with_body()).unwrap();
    let mut checks = session.checks();
    for change in &session.setup {
        view.receive(change.bytes(), &mut checks).unwrap();
    }
    let mut reads = Vec::new();
    for change in &session.alice {
        view.receive(change.bytes(), &mut checks).unwrap();
        let work = view.fold_work();
        assert_eq!(work.state_writes, 1, "each transaction writes the state");
        reads.push(work.state_reads);
    }
    // The first fold finds no state; every later one finds it kept.
    assert!(reads.iter().all(|&n| n == 0), "{reads:?}");
    // What the view wrote is what it kept.
    drop(view);
    let view = View::open(&db.0, &lock_with_body()).unwrap();
    let changes: Vec<&Change> = session.setup.iter().chain(&session.alice).collect();
    assert_eq!(
        body(&view, session.space.space),
        reference(&session, &changes)
    );
}

#[test]
fn a_run_of_folds_writes_the_bytes_a_fold_from_the_stored_bytes_writes() {
    let session = session(60);
    let written = session.written();
    let expected = reference(&session, &written);
    assert!(expected.1.contains("Ship"), "{}", expected.1);
    assert!(expected.1.contains('C'), "{}", expected.1);
    for batch in [1, 7, written.len()] {
        assert_eq!(
            kept(&session, &written, batch),
            expected,
            "batches of {batch}"
        );
    }
}

#[test]
fn a_refold_in_stamp_order_writes_the_bytes_a_fold_from_the_stored_bytes_writes() {
    let session = session(40);
    // Carol's changes come last: each is earlier than Alice's latest, so
    // the field folds again in stamp order.
    let late: Vec<&Change> = session
        .setup
        .iter()
        .chain(&session.alice)
        .chain(&session.carol)
        .collect();
    let expected = reference(&session, &session.written());
    assert_eq!(reference(&session, &late), expected);
    for batch in [1, 5, late.len()] {
        assert_eq!(kept(&session, &late, batch), expected, "batches of {batch}");
    }
}

#[test]
fn an_unfold_writes_the_bytes_a_fold_from_the_stored_bytes_writes() {
    let mut session = session(30);
    let removal = session.space.remove(ALICE, CAROL, 0, &[&session.setup[3]]);
    let mut late = session.written();
    late.push(&removal);
    let mut early: Vec<&Change> = session.setup.iter().collect();
    early.push(&removal);
    early.extend(session.alice.iter().chain(&session.carol));
    let expected = reference(&session, &early);
    assert!(!expected.1.contains('C'), "{}", expected.1);
    assert_eq!(reference(&session, &late), expected);
    for batch in [1, 6, late.len()] {
        assert_eq!(kept(&session, &late, batch), expected, "batches of {batch}");
    }
}

#[test]
fn a_receive_that_rolls_back_drops_what_it_folded() {
    let session = session(12);
    let db = TempDb::new("rich-text-cache-rollback");
    let mut view = View::open(&db.0, &lock_with_body()).unwrap();
    let mut checks = session.checks();
    let alice = &session.alice;
    for change in session.setup.iter().chain(&alice[..4]) {
        view.receive(change.bytes(), &mut checks).unwrap();
    }
    // The log refuses Carol's first change, so a batch that holds it
    // rolls back after it folded Alice's fifth.
    let failing = &session.carol[0];
    let hex: String = failing.id().0.iter().map(|b| format!("{b:02x}")).collect();
    let conn = rusqlite::Connection::open(&db.0).unwrap();
    conn.execute_batch(&format!(
        "CREATE TRIGGER refuse BEFORE INSERT ON log WHEN NEW.change_id = X'{hex}'
         BEGIN SELECT RAISE(ABORT, 'refused'); END"
    ))
    .unwrap();
    view.receive(alice[4].bytes(), &mut checks).unwrap();
    let batch = [alice[5].bytes(), failing.bytes()];
    assert!(view.receive_all(&batch, &mut checks).is_err());
    // Alice's sixth change is not in the log, so the body holds none of it.
    view.receive(alice[6].bytes(), &mut checks).unwrap();
    assert_eq!(view.fold_work().state_reads, 1, "the state is read again");
    let mut changes: Vec<&Change> = session.setup.iter().chain(&alice[..5]).collect();
    changes.push(&alice[6]);
    assert_eq!(
        body(&view, session.space.space),
        reference(&session, &changes)
    );
}

#[test]
fn a_write_by_another_connection_drops_what_the_view_kept() {
    let session = session(8);
    let db = TempDb::new("rich-text-cache-other-connection");
    let mut view = View::open(&db.0, &lock_with_body()).unwrap();
    let mut checks = session.checks();
    for change in session.setup.iter().chain(&session.alice[..4]) {
        view.receive(change.bytes(), &mut checks).unwrap();
    }
    let conn = rusqlite::Connection::open(&db.0).unwrap();
    conn.execute_batch("CREATE TABLE other (x INTEGER)")
        .unwrap();
    view.receive(session.alice[4].bytes(), &mut checks).unwrap();
    assert_eq!(view.fold_work().state_reads, 1, "the state is read again");
}

#[test]
fn new_person_keys_drop_what_the_view_kept() {
    let session = session(8);
    let mut view = View::open_in_memory(&lock_with_body()).unwrap();
    let mut checks = session.checks();
    for change in session.setup.iter().chain(&session.alice[..4]) {
        view.receive(change.bytes(), &mut checks).unwrap();
    }
    view.set_person_keys(session.space.space, Default::default())
        .unwrap();
    view.receive(session.alice[4].bytes(), &mut checks).unwrap();
    assert_eq!(view.fold_work().state_reads, 1, "the state is read again");
}

#[test]
fn a_rebuild_drops_what_the_view_kept() {
    let session = session(12);
    let db = TempDb::new("rich-text-cache-rebuild");
    let mut checks = session.checks();
    {
        let mut view = View::open(&db.0, &lock_with_body()).unwrap();
        for change in session.setup.iter().chain(&session.alice[..4]) {
            view.receive(change.bytes(), &mut checks).unwrap();
        }
    }
    let space = session.space.space;
    let mut view = View::open_with(&db.0, &older_with_body(), move |_| {
        SealChecks::new(space, space::key(BOB))
    })
    .unwrap();
    assert!(view.rebuild_progress().is_some(), "a rebuild runs");
    for change in &session.alice[4..8] {
        view.receive(change.bytes(), &mut checks).unwrap();
    }
    while view.rebuild_step(3).unwrap().is_some() {}
    view.receive(session.alice[8].bytes(), &mut checks).unwrap();
    assert_eq!(view.fold_work().state_reads, 1, "the state is read again");
    let changes: Vec<&Change> = session.setup.iter().chain(&session.alice[..9]).collect();
    assert_eq!(body(&view, space), reference(&session, &changes));
}
