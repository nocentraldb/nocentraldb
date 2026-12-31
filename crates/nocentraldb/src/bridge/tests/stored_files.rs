//! A stored file through the bridge (RFC 0009, "Files"; RFC 0022, "On a
//! member"; NOC-853, part 1). `files.add` seals the bytes the TypeScript
//! SDK passes and answers the file as `{ "$file": id, "space": id, "size",
//! "type", "name"? }`, as a read gives it too. The file's key stays in the
//! worker: a write or a `files.*` call names the file by that form, and the
//! bridge takes the file it gave out under the space and the id. A form
//! naming a file the bridge never gave out is `invalidValue`.

use ncdb_core::cbor::{self, Value};

use super::fields::{fields, op, opened_with, write};
use super::{Bridge, LOCK, as_text, code, field, map, ok, send, settled, text};

/// The test model with `tasks.original`, a stored file.
fn lock() -> String {
    let lock = LOCK.replacen(
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },"#,
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },
        "original": { "rule": 1, "since": 1, "type": "ncdb/file" },"#,
        1,
    );
    assert!(lock.contains(r#""original""#));
    lock
}

fn bytes(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

/// What `files.add` answers for `len` bytes named "whiteboard.jpg".
fn add(bridge: &mut Bridge, space: &Value, len: usize) -> Value {
    ok(
        bridge,
        "files.add",
        map(&[
            ("space", space.clone()),
            ("bytes", Value::Bytes(bytes(len))),
            ("name", text("whiteboard.jpg")),
            ("type", text("image/jpeg")),
        ]),
    )
}

/// The arguments of a `files.*` call on `file`.
fn on(space: &Value, file: &Value) -> Value {
    map(&[("space", space.clone()), ("file", file.clone())])
}

#[test]
fn an_added_file_answers_its_id_space_size_type_and_name() {
    let mut bridge = opened_with(&lock());
    let space = ok(&mut bridge, "spaces.create", map(&[]));
    let file = add(&mut bridge, &space, 100_000);
    let id = as_text(field(&file, "$file").expect("the file's id"));
    assert_eq!(id.len(), 64, "the file id in hex: {id}");
    assert_eq!(field(&file, "space"), Some(&space));
    assert_eq!(field(&file, "size"), Some(&Value::Unsigned(100_000)));
    assert_eq!(field(&file, "type"), Some(&text("image/jpeg")));
    assert_eq!(field(&file, "name"), Some(&text("whiteboard.jpg")));
    let Value::Map(entries) = &file else {
        panic!("a map")
    };
    assert_eq!(entries.len(), 5, "and nothing else, no key: {file:?}");
}

#[test]
fn a_written_file_reads_back_as_the_same_form_and_null_clears_it() {
    let mut bridge = opened_with(&lock());
    let space = ok(&mut bridge, "spaces.create", map(&[]));
    let file = add(&mut bridge, &space, 3_000);
    let task = write(
        &mut bridge,
        &space,
        vec![op(
            "create",
            "tasks",
            None,
            map(&[("original", file.clone())]),
        )],
    )
    .remove(0);
    let read = fields(&mut bridge, &space, "tasks", &task);
    assert_eq!(field(&read, "original"), Some(&file));

    write(
        &mut bridge,
        &space,
        vec![op(
            "update",
            "tasks",
            Some(&task),
            map(&[("original", Value::Null)]),
        )],
    );
    let read = fields(&mut bridge, &space, "tasks", &task);
    assert_eq!(field(&read, "original"), Some(&Value::Null));
}

#[test]
fn a_file_the_bridge_never_gave_out_is_refused() {
    let mut bridge = opened_with(&lock());
    let space = ok(&mut bridge, "spaces.create", map(&[]));
    let file = add(&mut bridge, &space, 10);
    let Value::Map(mut forged) = file.clone() else {
        panic!("a map")
    };
    forged.insert(
        ncdb_core::cbor::Key::Text("$file".into()),
        text(&"ab".repeat(32)),
    );
    let forged = Value::Map(forged);
    let create = |values| {
        map(&[
            ("space", space.clone()),
            (
                "ops",
                Value::Array(vec![op("create", "tasks", None, values)]),
            ),
        ])
    };
    assert_eq!(
        code(
            &mut bridge,
            "write",
            create(map(&[("original", forged.clone())]))
        ),
        "invalidValue"
    );
    assert_eq!(
        code(&mut bridge, "files.open", on(&space, &forged)),
        "invalidValue"
    );
    // Nor any other value in a stored-file field.
    assert_eq!(
        code(
            &mut bridge,
            "write",
            create(map(&[("original", text("x"))]))
        ),
        "invalidValue"
    );
}

#[test]
fn an_added_file_is_here_and_reads_its_bytes_and_info() {
    let mut bridge = opened_with(&lock());
    let space = ok(&mut bridge, "spaces.create", map(&[]));
    let file = add(&mut bridge, &space, 70_000);
    assert_eq!(
        ok(&mut bridge, "files.open", on(&space, &file)),
        map(&[("size", Value::Unsigned(70_000)), ("state", text("here"))])
    );
    let info = ok(&mut bridge, "files.info", on(&space, &file));
    assert_eq!(field(&info, "size"), Some(&Value::Unsigned(70_000)));
    assert_eq!(field(&info, "local"), Some(&Value::Bool(true)));
    assert_eq!(field(&info, "lastOpened"), Some(&Value::Null));

    assert_eq!(
        ok(&mut bridge, "files.read", on(&space, &file)),
        Value::Bytes(bytes(70_000))
    );
    let info = ok(&mut bridge, "files.info", on(&space, &file));
    assert!(
        matches!(field(&info, "lastOpened"), Some(Value::Unsigned(_))),
        "a read notes the file as opened, in milliseconds: {info:?}"
    );
    assert!(matches!(
        ok(&mut bridge, "files.localSize", map(&[])),
        Value::Unsigned(n) if n >= 70_000
    ));
}

#[test]
fn keep_of_a_local_file_resolves_and_release_before_its_upload_is_not_allowed() {
    let mut bridge = opened_with(&lock());
    let space = ok(&mut bridge, "spaces.create", map(&[]));
    let file = add(&mut bridge, &space, 1_000);
    assert_eq!(
        field(&settled(&mut bridge, "files.keep", on(&space, &file)), "ok"),
        Some(&Value::Null)
    );
    // No relay took the file: this device holds the only copy.
    assert_eq!(
        code(&mut bridge, "files.release", on(&space, &file)),
        "notAllowed"
    );
    assert_eq!(
        field(&ok(&mut bridge, "files.open", on(&space, &file)), "state"),
        Some(&text("here"))
    );
}

/// The worker's events since the last take, decoded.
fn events(bridge: &Bridge) -> Vec<Value> {
    bridge
        .events()
        .expect("an open database")
        .take()
        .iter()
        .map(|bytes| ncdb_core::cbor::decode(bytes).unwrap())
        .collect()
}

#[test]
fn a_space_status_counts_the_files_waiting_for_the_relay() {
    let mut bridge = opened_with(&lock());
    let space = ok(&mut bridge, "spaces.create", map(&[]));
    let status = ok(
        &mut bridge,
        "space.status",
        map(&[("space", space.clone())]),
    );
    assert_eq!(field(&status, "filesWaiting"), Some(&Value::Unsigned(0)));
    assert_eq!(field(&status, "fileQuota"), Some(&Value::Bool(false)));

    let file = add(&mut bridge, &space, 10);
    write(
        &mut bridge,
        &space,
        vec![op("create", "tasks", None, map(&[("original", file)]))],
    );
    let status = ok(
        &mut bridge,
        "space.status",
        map(&[("space", space.clone())]),
    );
    assert_eq!(field(&status, "filesWaiting"), Some(&Value::Unsigned(1)));
}

/// The space's status a write changes reaches the page before the
/// write's answer (NOC-1098): a page that reads
/// `space.status.current().filesWaiting` when a write with a new stored
/// file resolves already counts the file.
#[test]
fn the_files_waiting_a_write_adds_reach_the_page_before_its_answer() {
    let mut bridge = opened_with(&lock());
    let space = ok(&mut bridge, "spaces.create", map(&[]));
    ok(
        &mut bridge,
        "space.status",
        map(&[("space", space.clone())]),
    );
    let file = add(&mut bridge, &space, 10);
    events(&bridge);

    let ops = vec![op("create", "tasks", None, map(&[("original", file)]))];
    let request = map(&[
        ("id", Value::Unsigned(7)),
        ("call", text("write")),
        ("args", map(&[("space", space), ("ops", Value::Array(ops))])),
    ]);
    let sent: Vec<Value> = super::now(bridge.handle_in_order(&cbor::encode(&request)))
        .iter()
        .map(|bytes| cbor::decode(bytes).unwrap())
        .collect();
    let answer = sent
        .iter()
        .position(|message| field(message, "id") == Some(&Value::Unsigned(7)))
        .expect("the answer");
    let heard = sent
        .iter()
        .position(|message| {
            field(message, "event") == Some(&text("spaceStatus"))
                && field(message, "status").and_then(|status| field(status, "filesWaiting"))
                    == Some(&Value::Unsigned(1))
        })
        .unwrap_or_else(|| panic!("a spaceStatus event with the file: {sent:?}"));
    assert!(heard < answer, "before the write's answer: {sent:?}");
}

#[test]
fn open_takes_files_all_and_refuses_another_policy() {
    let open = |files: Value| {
        let mut bridge = Bridge::new();
        let args = map(&[
            ("lock", text(&lock())),
            ("inMemory", Value::Bool(true)),
            ("files", files),
        ]);
        (super::send(&mut bridge, 1, "open", args), bridge)
    };
    let (answer, _) = open(text("all"));
    assert!(field(&answer, "ok").is_some(), "{answer:?}");
    let (answer, _) = open(text("some"));
    let error = field(&answer, "error").expect("refused");
    assert_eq!(field(error, "code"), Some(&text("invalidValue")));
}

#[test]
fn a_subscribed_file_reports_its_state_until_it_is_unsubscribed() {
    let mut bridge = opened_with(&lock());
    let space = ok(&mut bridge, "spaces.create", map(&[]));
    let file = add(&mut bridge, &space, 10);
    events(&bridge);
    assert_eq!(
        ok(&mut bridge, "files.subscribe", on(&space, &file)),
        Value::Null
    );
    let reported: Vec<Value> = events(&bridge)
        .into_iter()
        .filter(|event| field(event, "event") == Some(&text("fileState")))
        .collect();
    assert_eq!(
        reported,
        vec![map(&[
            ("event", text("fileState")),
            ("file", field(&file, "$file").unwrap().clone()),
            ("space", space.clone()),
            (
                "state",
                map(&[("size", Value::Unsigned(10)), ("state", text("here"))])
            ),
        ])]
    );
    assert_eq!(
        ok(&mut bridge, "files.unsubscribe", on(&space, &file)),
        Value::Null
    );
    assert_eq!(
        ok(&mut bridge, "files.follow", map(&[])),
        Value::Null,
        "the database's loads, reported as fileLoaded events"
    );
}

#[test]
fn a_reader_hands_out_a_local_file_in_chunks_until_null() {
    let mut bridge = opened_with(&lock());
    let space = ok(&mut bridge, "spaces.create", map(&[]));
    let file = add(&mut bridge, &space, 150_000);
    let reader = ok(&mut bridge, "files.readerOpen", on(&space, &file));
    let mut read = Vec::new();
    loop {
        match ok(
            &mut bridge,
            "files.readerNext",
            map(&[("reader", reader.clone()), ("max", Value::Unsigned(40_000))]),
        ) {
            Value::Bytes(chunk) => {
                assert!(
                    !chunk.is_empty() && chunk.len() <= 40_000,
                    "{}",
                    chunk.len()
                );
                read.extend(chunk);
            }
            Value::Null => break,
            other => panic!("bytes or null: {other:?}"),
        }
    }
    assert_eq!(read, bytes(150_000));
    assert_eq!(
        ok(
            &mut bridge,
            "files.readerClose",
            map(&[("reader", reader.clone())])
        ),
        Value::Null
    );
    assert_eq!(
        code(&mut bridge, "files.readerNext", map(&[("reader", reader)])),
        "invalidValue",
        "a closed reader is gone"
    );
}

#[test]
fn a_file_added_in_parts_seals_what_the_parts_held() {
    let mut bridge = opened_with(&lock());
    let space = ok(&mut bridge, "spaces.create", map(&[]));
    let adding = ok(
        &mut bridge,
        "files.addBegin",
        map(&[("space", space.clone()), ("size", Value::Unsigned(200_000))]),
    );
    let whole = bytes(200_000);
    for part in whole.chunks(64 * 1024) {
        assert_eq!(
            ok(
                &mut bridge,
                "files.addPart",
                map(&[
                    ("adding", adding.clone()),
                    ("bytes", Value::Bytes(part.to_vec()))
                ]),
            ),
            Value::Null
        );
    }
    let file = ok(
        &mut bridge,
        "files.add",
        map(&[
            ("space", space.clone()),
            ("adding", adding.clone()),
            ("name", text("scan.pdf")),
            ("type", text("application/pdf")),
        ]),
    );
    assert_eq!(field(&file, "size"), Some(&Value::Unsigned(200_000)));
    assert_eq!(
        ok(&mut bridge, "files.read", on(&space, &file)),
        Value::Bytes(whole)
    );
    // The parts went with the file.
    assert_eq!(
        code(
            &mut bridge,
            "files.addPart",
            map(&[("adding", adding), ("bytes", Value::Bytes(vec![1]))]),
        ),
        "invalidValue"
    );
}

#[test]
fn an_addition_in_parts_takes_its_size_first_and_holds_no_more() {
    let mut bridge = opened_with(&lock());
    let space = ok(&mut bridge, "spaces.create", map(&[]));
    let begin = |size: u64| map(&[("space", space.clone()), ("size", Value::Unsigned(size))]);
    // Above 1 GiB, refused before a byte arrives.
    assert_eq!(
        code(&mut bridge, "files.addBegin", begin((1 << 30) + 1)),
        "fileTooLarge"
    );
    let adding = ok(&mut bridge, "files.addBegin", begin(10));
    let part = |len: usize| {
        map(&[
            ("adding", adding.clone()),
            ("bytes", Value::Bytes(vec![1; len])),
        ])
    };
    ok(&mut bridge, "files.addPart", part(6));
    assert_eq!(
        code(&mut bridge, "files.addPart", part(5)),
        "invalidValue",
        "a part beyond the size is refused"
    );
    // An addition the page gives up is dropped.
    assert_eq!(
        ok(
            &mut bridge,
            "files.addAbort",
            map(&[("adding", adding.clone())])
        ),
        Value::Null
    );
    assert_eq!(code(&mut bridge, "files.addPart", part(1)), "invalidValue");
}

#[test]
fn unsubscribe_needs_only_the_space_and_the_id() {
    let mut bridge = opened_with(&lock());
    let space = ok(&mut bridge, "spaces.create", map(&[]));
    // A file no field refers to and no add returned here.
    let gone = map(&[
        ("$file", text(&"cd".repeat(32))),
        ("space", space.clone()),
        ("size", Value::Unsigned(1)),
        ("type", text("image/jpeg")),
    ]);
    assert_eq!(
        ok(&mut bridge, "files.unsubscribe", on(&space, &gone)),
        Value::Null
    );
}

/// Two cores of one database, as before and after another tab takes it
/// over: each numbers its readers, additions and later calls from a
/// random start below 2^48, so a handle of one core is unknown to the other
/// and never names a file there.
#[test]
fn handles_of_one_core_are_unknown_to_another() {
    let mut old = opened_with(&lock());
    let mut new = opened_with(&lock());
    let space = ok(&mut old, "spaces.create", map(&[]));
    let file = add(&mut old, &space, 10);
    let reader = ok(&mut old, "files.readerOpen", on(&space, &file));
    let space_new = ok(&mut new, "spaces.create", map(&[]));
    let file_new = add(&mut new, &space_new, 10);
    ok(&mut new, "files.readerOpen", on(&space_new, &file_new));
    assert_eq!(
        code(&mut new, "files.readerNext", map(&[("reader", reader)])),
        "invalidValue"
    );

    let begin = |space: &Value| map(&[("space", space.clone()), ("size", Value::Unsigned(4))]);
    let adding = ok(&mut old, "files.addBegin", begin(&space));
    ok(&mut new, "files.addBegin", begin(&space_new));
    assert_eq!(
        code(
            &mut new,
            "files.addPart",
            map(&[("adding", adding), ("bytes", Value::Bytes(vec![1]))]),
        ),
        "invalidValue"
    );

    let later = |bridge: &mut Bridge, space: &Value, file: &Value| {
        let kept = ok(bridge, "files.keep", on(space, file));
        match field(&kept, "later") {
            Some(Value::Unsigned(n)) => *n,
            other => panic!("a later number: {other:?}"),
        }
    };
    let (a, b) = (
        later(&mut old, &space, &file),
        later(&mut new, &space_new, &file_new),
    );
    assert_ne!(a, b, "two cores never count their later calls alike");
    assert!(a < 1 << 48 && b < 1 << 48, "JavaScript holds them exactly");
}

// Native: two sessions share a database through `Databases`, as two
// windows of a desktop app do.
#[cfg(not(target_arch = "wasm32"))]
/// Another session of the same database, as a tab that takes the database
/// over, or the page itself after a reload, holds a new core: a file the
/// first session added and no write set yet must still be writable there.
#[test]
fn a_file_one_session_added_is_written_by_another_session_of_the_database() {
    use super::shared::Dir;
    use crate::bridge::{Databases, VERSION};
    let dir = Dir::new("added");
    let databases = Databases::with_key_files(&dir.0);
    let args = map(&[
        ("lock", text(&lock())),
        ("name", text("notes")),
        ("version", text(VERSION)),
    ]);
    let mut first = databases.session();
    ok(&mut first, "open", args.clone());
    let space = ok(&mut first, "spaces.create", map(&[]));
    let file = add(&mut first, &space, 3_000);
    let mut second = databases.session();
    ok(&mut second, "open", args);
    let task = write(
        &mut second,
        &space,
        vec![op(
            "create",
            "tasks",
            None,
            map(&[("original", file.clone())]),
        )],
    )
    .remove(0);
    let read = fields(&mut second, &space, "tasks", &task);
    assert_eq!(field(&read, "original"), Some(&file));
}

// Native: two sessions share a database through `Databases`, as two
// windows of a desktop app do.
#[cfg(not(target_arch = "wasm32"))]
/// Two sessions of the database `notes` in `dir`, on the test model with
/// `tasks.original` and `projects.scan`, a personal stored file.
fn two_sessions(dir: &super::shared::Dir) -> (Bridge, Bridge) {
    use crate::bridge::{Databases, VERSION};
    let lock = lock().replacen(
        r#""name": { "rule": 1, "since": 1, "type": "ncdb/string" }"#,
        r#""name": { "rule": 1, "since": 1, "type": "ncdb/string" },
        "scan": { "personal": { "person": "self" }, "rule": 1, "since": 1, "type": "ncdb/file" }"#,
        1,
    );
    let databases = Databases::with_key_files(&dir.0);
    let args = map(&[
        ("lock", text(&lock)),
        ("name", text("notes")),
        ("version", text(VERSION)),
    ]);
    let mut first = databases.session();
    ok(&mut first, "open", args.clone());
    let mut second = databases.session();
    ok(&mut second, "open", args);
    (first, second)
}

// Native: two sessions share a database through `Databases`, as two
// windows of a desktop app do.
#[cfg(not(target_arch = "wasm32"))]
/// Once a write set a file, the database keeps its key only in the field:
/// after the person's shred, another session cannot name the personal file
/// by the value the page held (NOC-1075).
#[test]
fn after_a_shred_another_session_refuses_the_page_s_old_value_of_a_personal_file() {
    let dir = super::shared::Dir::new("personal");
    let (mut first, mut second) = two_sessions(&dir);
    let space = ok(&mut first, "spaces.create", map(&[]));
    let scan = add(&mut first, &space, 2_000);
    let project = write(
        &mut first,
        &space,
        vec![op(
            "create",
            "projects",
            None,
            map(&[("scan", scan.clone())]),
        )],
    )
    .remove(0);
    let request = ok(
        &mut first,
        "erasureRequest",
        map(&[
            ("space", space.clone()),
            ("collection", text("projects")),
            ("id", project),
        ]),
    );
    let signed = ok(
        &mut first,
        "account.signOff",
        map(&[("request", request.clone())]),
    );
    let sign_offs = field(&signed, "signOffs").expect("signOffs").clone();
    ok(
        &mut first,
        "erase",
        map(&[("request", request), ("signOffs", sign_offs)]),
    );
    let written = send(
        &mut second,
        8,
        "write",
        map(&[
            ("space", space.clone()),
            (
                "ops",
                Value::Array(vec![op(
                    "create",
                    "tasks",
                    None,
                    map(&[("original", scan.clone())]),
                )]),
            ),
        ]),
    );
    let error = field(&written, "error").expect("refused");
    assert_eq!(field(error, "code"), Some(&text("invalidValue")));
}

// Native: two sessions share a database through `Databases`, as two
// windows of a desktop app do.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_file_one_session_added_is_not_named_under_another_space() {
    let dir = super::shared::Dir::new("other-space");
    let (mut first, mut second) = two_sessions(&dir);
    let space = ok(&mut first, "spaces.create", map(&[]));
    let other = ok(&mut first, "spaces.create", map(&[]));
    let file = add(&mut first, &space, 100);
    let Value::Map(mut entries) = file else {
        panic!("a map")
    };
    for (key, value) in &mut entries {
        if *key == ncdb_core::cbor::Key::Text("space".into()) {
            *value = other.clone();
        }
    }
    assert_eq!(
        code(&mut second, "files.info", on(&other, &Value::Map(entries))),
        "invalidValue"
    );
}
