//! 0.7 opens what 0.6.0-beta.4 wrote, natively (NOC-1040): two devices of
//! one account on disk under key files, the space they hold, its objects,
//! and a change the phone wrote offline that the relay has not seen. The
//! fixture in `tests/fixtures/0.6.0-beta.4/` was written by the SDK and the
//! relay server of that release, from crates.io, by
//! `scripts/upgrade-0.6/native` (its README says how to write it again).
//! Each test opens a copy, with main's code: the account, the member ids,
//! the space and its objects are the same; the pending change reaches the
//! relay and the other device, which needs no new pairing; and opening
//! again changes nothing the first open did not.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::{Config, Relay};
use ncdb_relay_server::Server;
use nocentraldb::{Db, MemberId, ObjectId, OpenOptions, SpaceId, Value};
use support::{TempDir, now};

/// Where the fixture lies.
const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/0.6.0-beta.4");

/// The lock the fixture was written with, as the app keeps it across the
/// upgrade of the SDK.
const LOCK: &str = include_str!("fixtures/0.6.0-beta.4/model.lock.json");

/// The relay id of the fixture's relay.
const RELAY_ID: [u8; 16] = [0x06; 16];

/// How long a test waits for the relay.
const WAIT: Duration = Duration::from_secs(30);

/// A copy of the fixture, and what `fixture.txt` names.
struct Fixture {
    dir: TempDir,
    names: BTreeMap<String, String>,
}

impl Fixture {
    fn copy(name: &str) -> Fixture {
        let dir = TempDir::new(name);
        copy_dir(Path::new(FIXTURE), &dir.0);
        let text = std::fs::read_to_string(dir.join("fixture.txt")).expect("fixture.txt");
        let names = text
            .lines()
            .filter_map(|line| line.split_once('='))
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect();
        Fixture { dir, names }
    }

    fn name(&self, key: &str) -> &str {
        self.names
            .get(key)
            .unwrap_or_else(|| panic!("fixture.txt names no {key}"))
    }

    fn object(&self, key: &str) -> ObjectId {
        self.name(key).parse().expect("an object id")
    }

    fn space(&self) -> SpaceId {
        self.name("space").parse().expect("a space id")
    }

    fn member(&self, device: &str) -> MemberId {
        self.name(device).parse().expect("a member id")
    }

    /// The options the app opens `device` with, as 0.6 opened it: the phone
    /// was opened for pairing, and keeps the account it has.
    fn options(&self, device: &str) -> OpenOptions {
        let options = OpenOptions::new(LOCK)
            .path(self.dir.join(device))
            .key_file(self.dir.join(&format!("{device}.keys")));
        if device == "phone" {
            options.pairing()
        } else {
            options
        }
    }

    fn open(&self, device: &str) -> Db {
        now(Db::open(self.options(device))).expect("the 0.6 database opens")
    }

    fn open_with(&self, device: &str, relay: &str) -> Db {
        now(Db::open(self.options(device).relay(relay))).expect("the 0.6 database opens")
    }

    /// Main's relay server on the relay database 0.6's relay wrote; its URL.
    fn relay(&self, runtime: &tokio::runtime::Runtime) -> String {
        let identity = hex_bytes(self.name("identity"));
        let database = self.dir.join("relay").join("relay.sqlite");
        runtime.block_on(async move {
            let store = SqliteStore::open(&database).expect("0.6's relay database opens");
            let config = Config::new(BTreeSet::from([identity]));
            let server = Server::bind("127.0.0.1:0", Relay::new(store, config), RELAY_ID)
                .await
                .expect("the relay binds");
            let addr = server.local_addr().expect("an address");
            tokio::spawn(server.run());
            format!("ws://{addr}")
        })
    }
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("a directory");
    for entry in std::fs::read_dir(from).expect("the fixture") {
        let entry = entry.expect("an entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("a type").is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).expect("a copy");
        }
    }
}

fn hex_bytes(text: &str) -> [u8; 32] {
    let bytes: Vec<u8> = (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex"))
        .collect();
    bytes.try_into().expect("32 bytes")
}

struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Runs `future` on this thread until it is ready, for the calls that wait
/// for the relay.
fn block<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut cx) {
            return output;
        }
        thread::park_timeout(Duration::from_millis(50));
    }
}

/// Waits until `check` gives a value, or fails after [`WAIT`].
fn until<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(start.elapsed() < WAIT, "never: {what}");
        thread::sleep(Duration::from_millis(50));
    }
}

/// The title and status of the task `id` in `space` on `db`, once it reads.
fn task(db: &Db, space: SpaceId, id: ObjectId) -> Option<(String, String)> {
    let space = now(db.spaces().get(space)).ok()?;
    let object = now(space.get("tasks", id)).ok()??;
    Some((
        object.get::<&str>("title").ok()??.to_owned(),
        object.get::<&str>("status").ok()??.to_owned(),
    ))
}

#[test]
fn each_device_opens_with_its_account_its_member_its_space_and_its_objects() {
    let fixture = Fixture::copy("upgrade-0-6-open");
    let space = fixture.space();

    for device in ["laptop", "phone"] {
        let db = fixture.open(device);
        assert_eq!(
            db.account().identity().as_deref(),
            Some(fixture.name("identity")),
            "{device} holds the same account"
        );
        assert_eq!(
            db.member(),
            fixture.member(device),
            "{device} is the same member"
        );
        assert!(
            now(db.account().recovery_code()).unwrap().is_none(),
            "{device} asks for no recovery code again"
        );
        let held = now(db.spaces().get(space)).expect("the space is held");
        let project = now(held.get("projects", fixture.object("project")))
            .unwrap()
            .expect("the project reads");
        assert_eq!(project.get::<&str>("name").unwrap(), Some("Upgrade to 0.7"));
        let second = now(held.get("tasks", fixture.object("task2")))
            .unwrap()
            .expect("the second task reads");
        assert_eq!(
            second.get::<&str>("title").unwrap(),
            Some("Open it with main")
        );
        assert_eq!(
            second.get::<ObjectId>("project").unwrap(),
            Some(fixture.object("project"))
        );
    }

    // The phone reads its own pending change; the laptop has not seen it.
    let phone = fixture.open("phone");
    assert_eq!(
        task(&phone, space, fixture.object("task1")),
        Some(("Write the fixture".into(), "done".into()))
    );
    assert_eq!(
        task(&phone, space, fixture.object("pending_task")),
        Some(("Written offline on 0.6".into(), "open".into()))
    );
    assert_eq!(
        phone.sync().current().unconfirmed,
        1,
        "the change still waits"
    );
    let laptop = fixture.open("laptop");
    assert_eq!(
        task(&laptop, space, fixture.object("task1")),
        Some(("Write the fixture".into(), "open".into()))
    );
    assert_eq!(task(&laptop, space, fixture.object("pending_task")), None);
}

#[test]
fn the_pending_change_reaches_the_relay_and_the_other_device_without_a_new_pairing() {
    let fixture = Fixture::copy("upgrade-0-6-sync");
    let space = fixture.space();
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let url = fixture.relay(&runtime);

    let phone = fixture.open_with("phone", &url);
    until("the relay confirmed the phone's pending change", || {
        let status = phone.sync().current();
        assert_eq!(status.refused, 0, "the relay refused none of 0.6's changes");
        assert_eq!(status.error, None, "syncing found no error");
        (status.unconfirmed == 0).then_some(())
    });
    let laptop = fixture.open_with("laptop", &url);
    let pending = until("the laptop reads the phone's pending change", || {
        task(&laptop, space, fixture.object("pending_task"))
    });
    assert_eq!(pending, ("Written offline on 0.6".into(), "open".into()));
    assert_eq!(
        task(&laptop, space, fixture.object("task1")),
        Some(("Write the fixture".into(), "done".into()))
    );

    // And back: what the laptop writes on 0.7 reaches the phone.
    let held = now(laptop.spaces().get(space)).unwrap();
    let written = block(held.create(
        "tasks",
        [
            ("title", Value::from("Written on 0.7")),
            ("status", Value::from("open")),
        ],
    ))
    .expect("the laptop writes");
    let back = until("the phone reads the laptop's change", || {
        task(&phone, space, written.ids[0])
    });
    assert_eq!(back, ("Written on 0.7".into(), "open".into()));
    assert_eq!(laptop.sync().current().error, None);
    assert_eq!(phone.sync().current().error, None);
}

/// What an open of the database at `dir` may change: its SQLite schema,
/// its `meta` table, and the key file beside it.
fn snapshot(dir: &Path, keys: PathBuf) -> (Vec<String>, Vec<(String, String)>, Vec<u8>) {
    let conn = rusqlite::Connection::open(dir.join("nocentraldb.sqlite")).expect("the database");
    let schema = conn
        .prepare("SELECT type || ' ' || name || ' ' || ifnull(sql, '') FROM sqlite_schema ORDER BY type, name")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let meta = conn
        .prepare("SELECT key, value FROM meta ORDER BY key")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    (schema, meta, std::fs::read(keys).expect("the key file"))
}

#[test]
fn the_first_open_upgrades_once_and_a_second_open_changes_nothing() {
    let fixture = Fixture::copy("upgrade-0-6-twice");

    for device in ["laptop", "phone"] {
        let at = || {
            snapshot(
                &fixture.dir.join(device),
                fixture.dir.join(&format!("{device}.keys")),
            )
        };
        drop(fixture.open(device));
        let first = at();
        let db = fixture.open(device);
        assert_eq!(
            db.view().current().rebuild,
            None,
            "{device}'s second open rebuilds nothing"
        );
        drop(db);
        assert_eq!(at(), first, "{device}'s second open changes nothing");
    }
}
