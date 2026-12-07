//! The causal version of objects (RFC 0009, "The causal version of
//! objects"; NOC-827): of the folded changes of a space that write one of
//! the objects, those that no other of them happened after, named with the
//! space in the text `v1.` and unpadded base64url. Two versions compare as
//! before, after, equal, concurrent, or unknown when this copy cannot
//! tell; a version of another space, or a text that is no version, is
//! refused.

#[path = "support/member.rs"]
mod member;

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so every test runs on both targets (NOC-10).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use std::collections::BTreeSet;

use ncdb_core::causal::{self, Order, Refused, Version};
use ncdb_core::change::{Change, Operation, Payload};
use ncdb_core::clock::Hlc;
use ncdb_core::ids::{ChangeId, ObjectId, SpaceId};
use ncdb_core::log::NoFrames;

use member::*;

const A: u8 = 0xa1;
const B: u8 = 0xb2;

fn object(n: u8) -> ObjectId {
    ObjectId([n; 16])
}

/// An operation on a field the recorder does not know, which the fold
/// parks on its own inside a folded change.
fn set_unknown_field(n: u8) -> Operation {
    Operation::new(object(n), COLLECTION.into(), Some("later".into()), 1, None)
}

/// A change of `author` at `clock` that depends on `after`.
fn change(author: u8, sequence: u64, after: &[&[u8]], operations: Vec<Operation>) -> Vec<u8> {
    let dependencies = after.iter().map(|f| id(f)).collect();
    let payload = Payload::new(Hlc(sequence), dependencies, operations).encode();
    frame(sealed_header(author, sequence, 0, payload), GOOD)
}

fn id(frame: &[u8]) -> ChangeId {
    Change::decode(frame).unwrap().id()
}

/// A member of the space, with every key, that receives `frames` in this
/// order.
fn copy(frames: &[&[u8]]) -> Member {
    let mut m = Member::default();
    m.control.keys.insert(0);
    m.control.members = (0..4).map(|n| (member(n), 0)).collect();
    for frame in frames {
        m.receive(frame);
    }
    m
}

fn version(m: &Member, objects: &[u8]) -> Version {
    let ids: BTreeSet<ObjectId> = objects.iter().map(|n| object(*n)).collect();
    causal::version(&m.log, &m.control, &mut NoFrames, &ids)
}

fn compare(m: &Member, a: &Version, b: &Version) -> Order {
    causal::compare(&m.log, &m.control, &mut NoFrames, a, b).expect("one space")
}

fn changes(v: &Version) -> Vec<ChangeId> {
    v.changes().iter().copied().collect()
}

#[test]
fn a_version_names_the_latest_change_that_writes_the_object() {
    let first = change(1, 1, &[], vec![set_title(A)]);
    let second = change(1, 2, &[&first], vec![set_title(A)]);
    let m = copy(&[&first, &second]);
    assert_eq!(changes(&version(&m, &[A])), vec![id(&second)]);
}

#[test]
fn a_version_names_every_concurrent_latest_change_sorted_by_bytes() {
    let base = change(1, 1, &[], vec![set_title(A)]);
    let left = change(1, 2, &[&base], vec![set_title(A)]);
    let right = change(2, 1, &[&base], vec![set_title(A)]);
    let m = copy(&[&base, &left, &right]);
    let mut expected = vec![id(&left), id(&right)];
    expected.sort();
    assert_eq!(changes(&version(&m, &[A])), expected);
}

#[test]
fn a_change_that_writes_only_another_object_does_not_count() {
    let first = change(1, 1, &[], vec![set_title(A)]);
    let other = change(1, 2, &[&first], vec![set_title(B)]);
    let m = copy(&[&first, &other]);
    assert_eq!(changes(&version(&m, &[A])), vec![id(&first)]);
    assert_eq!(changes(&version(&m, &[A, B])), vec![id(&other)]);
}

#[test]
fn an_id_with_no_change_adds_nothing_and_no_change_gives_the_empty_version() {
    let first = change(1, 1, &[], vec![set_title(A)]);
    let m = copy(&[&first]);
    assert_eq!(changes(&version(&m, &[A, 0x77])), vec![id(&first)]);
    let empty = version(&m, &[0x77]);
    assert!(empty.changes().is_empty());
    assert_eq!(empty.space(), SPACE);
}

#[test]
fn a_change_whose_operation_on_the_object_was_parked_still_counts() {
    let first = change(1, 1, &[], vec![set_title(A)]);
    let parked = change(1, 2, &[&first], vec![set_unknown_field(A)]);
    let m = copy(&[&first, &parked]);
    assert_eq!(changes(&version(&m, &[A])), vec![id(&parked)]);
}

#[test]
fn every_copy_gives_the_same_version_in_any_order_of_arrival() {
    let base = change(1, 1, &[], vec![set_title(A)]);
    let left = change(1, 2, &[&base], vec![set_title(A)]);
    let right = change(2, 1, &[&base], vec![set_title(A)]);
    let one = version(&copy(&[&base, &left, &right]), &[A]);
    let two = version(&copy(&[&right, &left, &base]), &[A]);
    assert_eq!(one, two);
    assert_eq!(one.to_string(), two.to_string());
}

#[test]
fn the_text_is_v1_and_unpadded_base64url_of_the_space_and_the_changes() {
    let first = change(1, 1, &[], vec![set_title(A)]);
    let m = copy(&[&first]);
    let text = version(&m, &[A]).to_string();
    assert_eq!(text.len(), 67);
    let mut bytes = SPACE.0.to_vec();
    bytes.extend_from_slice(&id(&first).0);
    let expected = format!("v1.{}", base64url(&bytes));
    assert_eq!(text, expected);
    assert_eq!(text.parse::<Version>().unwrap(), version(&m, &[A]));
    let empty = version(&m, &[0x77]).to_string();
    assert_eq!(empty, format!("v1.{}", base64url(&SPACE.0)));
    assert_eq!(empty.len(), 25);
}

/// Unpadded base64url, written out here so the test does not share the
/// core's encoder.
fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().fold(0u32, |n, b| (n << 8) | u32::from(*b)) << (8 * (3 - chunk.len()));
        for i in 0..=chunk.len() {
            out.push(char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]));
        }
    }
    out
}

#[test]
fn a_text_that_is_no_version_is_refused() {
    let space = base64url(&SPACE.0);
    let one = base64url(&[SPACE.0.as_slice(), &[3; 32]].concat());
    let unsorted = base64url(&[SPACE.0.as_slice(), &[9; 32], &[3; 32]].concat());
    let twice = base64url(&[SPACE.0.as_slice(), &[3; 32], &[3; 32]].concat());
    let short = base64url(&[SPACE.0.as_slice(), &[3; 31]].concat());
    assert!(format!("v1.{one}").parse::<Version>().is_ok());
    for text in [
        String::new(),
        format!("v2.{one}"),
        format!("V1.{one}"),
        one.clone(),
        format!("v1.{one}="),
        format!("v1.{}+", &one[..one.len() - 1]),
        format!("v1.{}", &space[..20]),
        format!("v1.{short}"),
        format!("v1.{unsorted}"),
        format!("v1.{twice}"),
        format!("v1.{one} "),
    ] {
        assert!(text.parse::<Version>().is_err(), "{text:?} is no version");
    }
}

#[test]
fn equal_versions_compare_equal() {
    let first = change(1, 1, &[], vec![set_title(A)]);
    let m = copy(&[&first]);
    let v = version(&m, &[A]);
    assert_eq!(compare(&m, &v, &v.clone()), Order::Equal);
    let empty = version(&m, &[0x77]);
    assert_eq!(compare(&m, &empty, &empty), Order::Equal);
}

#[test]
fn an_older_version_comes_before_a_newer_one_and_after_the_other_way_round() {
    let first = change(1, 1, &[], vec![set_title(A)]);
    let m1 = copy(&[&first]);
    let old = version(&m1, &[A]);
    let middle = change(1, 2, &[&first], vec![set_title(B)]);
    let second = change(2, 1, &[&middle], vec![set_title(A)]);
    let m = copy(&[&first, &middle, &second]);
    let new = version(&m, &[A]);
    assert_eq!(compare(&m, &old, &new), Order::Before);
    assert_eq!(compare(&m, &new, &old), Order::After);
}

#[test]
fn the_empty_version_comes_before_every_other_version() {
    let first = change(1, 1, &[], vec![set_title(A)]);
    let m = copy(&[&first]);
    let empty = version(&m, &[0x77]);
    let v = version(&m, &[A]);
    assert_eq!(compare(&m, &empty, &v), Order::Before);
    assert_eq!(compare(&m, &v, &empty), Order::After);
}

#[test]
fn versions_that_each_miss_the_others_changes_are_concurrent() {
    let base = change(1, 1, &[], vec![set_title(A)]);
    let left = change(1, 2, &[&base], vec![set_title(A)]);
    let right = change(2, 1, &[&base], vec![set_title(A)]);
    let only_left = version(&copy(&[&base, &left]), &[A]);
    let only_right = version(&copy(&[&base, &right]), &[A]);
    let m = copy(&[&base, &left, &right]);
    assert_eq!(compare(&m, &only_left, &only_right), Order::Concurrent);
    assert_eq!(compare(&m, &only_right, &only_left), Order::Concurrent);
    let both = version(&m, &[A]);
    assert_eq!(compare(&m, &only_left, &both), Order::Before);
}

#[test]
fn a_version_that_names_a_change_this_copy_does_not_hold_is_unknown() {
    let first = change(1, 1, &[], vec![set_title(A)]);
    let second = change(1, 2, &[&first], vec![set_title(A)]);
    let ahead = version(&copy(&[&first, &second]), &[A]);
    let behind = copy(&[&first]);
    let mine = version(&behind, &[A]);
    assert_eq!(compare(&behind, &mine, &ahead), Order::Unknown);
    assert_eq!(compare(&behind, &ahead, &mine), Order::Unknown);
}

#[test]
fn a_walk_that_needs_a_dependency_this_copy_does_not_hold_is_unknown() {
    let first = change(1, 1, &[], vec![set_title(A)]);
    let gap = change(1, 2, &[&first], vec![set_title(B)]);
    let last = change(2, 1, &[&gap], vec![set_title(A)]);
    let old = version(&copy(&[&first]), &[A]);
    let full = copy(&[&first, &gap, &last]);
    let new = version(&full, &[A]);
    assert_eq!(changes(&new), vec![id(&last)]);
    assert_eq!(compare(&full, &old, &new), Order::Before);
    let m = copy(&[&first, &last]);
    assert_eq!(compare(&m, &old, &new), Order::Unknown);
}

#[test]
fn a_change_held_but_not_folded_is_not_counted_and_compares_unknown() {
    let first = change(1, 1, &[], vec![set_title(A)]);
    let garbled = frame(sealed_header(1, 2, 0, GARBLED.to_vec()), GOOD);
    let m = copy(&[&first, &garbled]);
    assert_eq!(changes(&version(&m, &[A])), vec![id(&first)]);
    let mut bytes = SPACE.0.to_vec();
    bytes.extend_from_slice(&id(&garbled).0);
    let naming: Version = format!("v1.{}", base64url(&bytes)).parse().unwrap();
    assert_eq!(compare(&m, &version(&m, &[A]), &naming), Order::Unknown);
}

#[test]
fn a_version_of_another_space_is_refused() {
    let first = change(1, 1, &[], vec![set_title(A)]);
    let m = copy(&[&first]);
    let other: Version = format!("v1.{}", base64url(&SpaceId([2; 16]).0))
        .parse()
        .unwrap();
    let mine = version(&m, &[A]);
    assert_eq!(
        causal::compare(&m.log, &m.control, &mut NoFrames, &mine, &other),
        Err(Refused::AnotherSpace)
    );
    assert_eq!(
        causal::compare(&m.log, &m.control, &mut NoFrames, &other, &other),
        Err(Refused::AnotherSpace)
    );
}

#[test]
fn a_dependency_on_a_control_change_the_copy_holds_is_no_gap() {
    let entry = genesis();
    let first = change(1, 1, &[&entry], vec![set_title(A)]);
    let second = change(1, 2, &[&first, &entry], vec![set_title(A)]);
    let old = version(&copy(&[&entry, &first]), &[A]);
    let m = copy(&[&entry, &first, &second]);
    let new = version(&m, &[A]);
    assert_eq!(compare(&m, &old, &new), Order::Before);
    let left = change(2, 1, &[&entry], vec![set_title(A)]);
    let m = copy(&[&entry, &first, &left]);
    let only_left = version(&copy(&[&entry, &left]), &[A]);
    assert_eq!(compare(&m, &old, &only_left), Order::Concurrent);
}

/// The recorder of a member whose lock is of another model than `MODEL`.
#[derive(Default)]
struct OtherModel(Recorder);

impl ncdb_core::receive::Fold for OtherModel {
    fn model_id(&self) -> [u8; 16] {
        [0x0f; 16]
    }
    fn knows_collection(&self, collection: &str) -> bool {
        self.0.knows_collection(collection)
    }
    fn knows_field(&self, collection: &str, field: &str) -> bool {
        self.0.knows_field(collection, field)
    }
    fn fold(
        &mut self,
        origin: ncdb_core::field_op::Origin,
        operation: &Operation,
    ) -> Result<(), ncdb_core::log::OperationParkReason> {
        self.0.fold(origin, operation)
    }
    fn fold_object(&mut self, object: ObjectId, operation: &ncdb_core::object::ObjectOperation) {
        self.0.fold_object(object, operation)
    }
    fn clear_field(&mut self, object: ObjectId, collection: &str, field: &str) {
        self.0.clear_field(object, collection, field)
    }
    fn clear_object(&mut self, object: ObjectId) {
        self.0.clear_object(object)
    }
}

#[test]
fn a_change_one_member_folds_and_another_parks_as_another_model_compares_unknown_there() {
    use ncdb_core::change::WriterModel;
    use ncdb_core::log::{ParkReason, State};
    use ncdb_core::receive::Fold;

    let first = change(1, 1, &[], vec![set_title(A)]);
    let mut payload = Payload::new(Hlc(2), [id(&first)].into(), vec![set_title(A)]);
    payload.set_writer_model(WriterModel {
        id: MODEL,
        version: 1,
    });
    let of_model = frame(sealed_header(1, 2, 0, payload.encode()), GOOD);

    // A member of MODEL folds both changes.
    let folding = copy(&[&first, &of_model]);
    let of_folding = version(&folding, &[A]);
    assert_eq!(changes(&of_folding), vec![id(&of_model)]);

    // A member whose lock is of another model parks the second whole.
    let mut parking = copy(&[]);
    let mut fold = OtherModel::default();
    assert_ne!(fold.model_id(), MODEL);
    for frame in [&first, &of_model] {
        parking
            .log
            .receive(frame, &mut parking.control, &mut fold)
            .expect("appended");
    }
    assert_eq!(
        parking.log.state(id(&of_model)),
        Some(&State::Parked(ParkReason::AnotherModel))
    );
    let of_parking = version(&parking, &[A]);
    assert_eq!(changes(&of_parking), vec![id(&first)]);
    assert_eq!(compare(&parking, &of_parking, &of_folding), Order::Unknown);
    assert_eq!(compare(&folding, &of_parking, &of_folding), Order::Before);
}

/// Three changes, the middle one of MODEL: the first and the last write
/// `A`, the middle `B`; each depends on the one before.
fn three_with_a_parked_middle() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    use ncdb_core::change::WriterModel;
    let first = change(1, 1, &[], vec![set_title(A)]);
    let mut payload = Payload::new(Hlc(2), [id(&first)].into(), vec![set_title(B)]);
    payload.set_writer_model(WriterModel {
        id: MODEL,
        version: 1,
    });
    let middle = frame(sealed_header(1, 2, 0, payload.encode()), GOOD);
    let last = change(1, 3, &[&middle], vec![set_title(A)]);
    (first, middle, last)
}

/// A member whose lock is of another model, which parks a change of MODEL
/// whole, that receives `frames`.
fn parking(frames: &[&[u8]]) -> Member {
    let mut m = copy(&[]);
    let mut fold = OtherModel::default();
    for frame in frames {
        m.log
            .receive(frame, &mut m.control, &mut fold)
            .expect("appended");
    }
    m
}

#[test]
fn a_comparison_that_cannot_see_past_a_parked_change_answers_unknown_on_that_member() {
    let (first, middle, last) = three_with_a_parked_middle();
    let folding = copy(&[&first, &middle, &last]);
    let parks = parking(&[&first, &middle, &last]);
    let of_folding = version(&folding, &[A]);
    let of_parking = version(&parks, &[A]);
    assert_eq!(changes(&of_folding), vec![id(&last)]);
    // The parking member cannot see that the first change lies behind the
    // last: its version names both.
    assert_eq!(changes(&of_parking).len(), 2);

    assert_eq!(compare(&folding, &of_parking, &of_folding), Order::Equal);
    assert_eq!(compare(&parks, &of_parking, &of_folding), Order::Unknown);
    assert_eq!(compare(&parks, &of_folding, &of_parking), Order::Unknown);
}

#[test]
fn equal_versions_that_name_a_parked_change_answer_unknown() {
    let (first, middle, _) = three_with_a_parked_middle();
    let naming_middle: Version = {
        let mut bytes = SPACE.0.to_vec();
        bytes.extend_from_slice(&id(&middle).0);
        format!("v1.{}", base64url(&bytes)).parse().unwrap()
    };
    let parks = parking(&[&first, &middle]);
    assert_eq!(
        compare(&parks, &naming_middle, &naming_middle),
        Order::Unknown
    );
    let folding = copy(&[&first, &middle]);
    assert_eq!(
        compare(&folding, &naming_middle, &naming_middle),
        Order::Equal
    );
}

#[test]
fn a_walk_follows_the_dependencies_a_control_change_names() {
    let first = change(1, 1, &[], vec![set_title(A)]);
    let control = control_entry(&[&first]);
    let last = change(1, 2, &[&control], vec![set_title(A)]);
    let m = copy(&[&first, &control, &last]);
    let old = version(&copy(&[&first]), &[A]);
    let new = version(&m, &[A]);
    assert_eq!(changes(&new), vec![id(&last)]);
    assert_eq!(compare(&m, &old, &new), Order::Before);
}

/// A control change of `FOUNDER` whose body, an entry this test does not
/// read, depends on `after`.
fn control_entry(after: &[&[u8]]) -> Vec<u8> {
    use ncdb_core::membership::{ControlBody, Entry};
    let body = ControlBody::new(
        after.iter().map(|f| id(f)).collect(),
        Entry::Other {
            entry_type: 6,
            fields: Default::default(),
        },
    );
    frame(control_header(FOUNDER, 1, body.encode()), GOOD)
}

/// A control change of `FOUNDER` whose body is the genesis of RFC 0008's
/// vectors: a control change with no dependencies.
fn genesis() -> Vec<u8> {
    let text = include_str!("vectors/membership/genesis.body.hex");
    let hex: String = text.split_whitespace().collect();
    let body: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    frame(control_header(FOUNDER, 1, body), GOOD)
}
