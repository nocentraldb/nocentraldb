//! Writes the native upgrade fixture (NOC-1040) with the Rust SDK as
//! 0.6.0-beta.4 shipped it: two devices of one account, on disk under key
//! files, a space they both hold with a project and tasks the relay has
//! confirmed, and on the phone a change the relay has not seen yet. The
//! relay is the relay server of the same release, on SQLite; its database
//! is part of the fixture, so the test starts main's relay on what this
//! relay stored.
//!
//!   cargo run --locked --manifest-path scripts/upgrade-0.6/native/Cargo.toml -- <out dir>
//!
//! `<out dir>` must not exist. It receives `laptop/`, `laptop.keys`,
//! `phone/`, `phone.keys`, `relay/relay.sqlite` and `fixture.txt`, which
//! names what the test checks: the account's identity, each device's
//! member id, the space, the objects and their titles, and the pending
//! change's object.

use std::collections::BTreeSet;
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
use nocentraldb::{Db, OpenOptions, PairKind, PairingAnswer, Value};

/// The lock the fixture is written with, which the test opens it with.
const LOCK: &str =
    include_str!("../../../../crates/nocentraldb/tests/fixtures/0.6.0-beta.4/model.lock.json");

/// The relay id of the fixture's relay; the test's relay takes the same.
const RELAY_ID: [u8; 16] = [0x06; 16];

/// How long the writer waits for the relay.
const WAIT: Duration = Duration::from_secs(30);

struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Runs `future` on this thread until it is ready.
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

/// Waits until `check` holds, or fails after [`WAIT`].
fn until(what: &str, mut check: impl FnMut() -> bool) {
    let start = Instant::now();
    while !check() {
        assert!(start.elapsed() < WAIT, "never: {what}");
        thread::sleep(Duration::from_millis(50));
    }
}

/// The options of the device `name` in `out`, as an app opens it each time.
fn device(out: &Path, name: &str) -> OpenOptions {
    OpenOptions::new(LOCK)
        .path(out.join(name))
        .key_file(out.join(format!("{name}.keys")))
}

fn hex_bytes(text: &str) -> [u8; 32] {
    let bytes: Vec<u8> = (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex"))
        .collect();
    bytes.try_into().expect("32 bytes")
}

fn synced(db: &Db) -> bool {
    let status = db.sync().current();
    status.unconfirmed == 0 && status.refused == 0 && status.error.is_none()
}

fn main() {
    let out = PathBuf::from(std::env::args().nth(1).expect("the out directory"));
    assert!(!out.exists(), "{} exists", out.display());
    std::fs::create_dir_all(out.join("relay")).expect("the out directory");

    // The laptop creates the account; the person stored the recovery code.
    let identity = {
        let laptop = block(Db::open(device(&out, "laptop"))).expect("the laptop opens");
        let code = block(laptop.account().recovery_code())
            .expect("the code")
            .expect("a new account has a code");
        let words = code.words();
        let answers = code.challenge().map(|position| words[position - 1]);
        block(code.confirm(answers)).expect("the code is confirmed");
        laptop.account().identity().expect("the account's identity")
    };

    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let url = runtime.block_on(async {
        let store = SqliteStore::open(&out.join("relay").join("relay.sqlite"))
            .expect("the relay's database");
        let config = Config::new(BTreeSet::from([hex_bytes(&identity)]));
        let server = Server::bind("127.0.0.1:0", Relay::new(store, config), RELAY_ID)
            .await
            .expect("the relay binds");
        let addr = server.local_addr().expect("an address");
        tokio::spawn(server.run());
        format!("ws://{addr}")
    });

    // The laptop creates the project space and writes into it.
    let laptop = block(Db::open(device(&out, "laptop").relay(&url))).expect("the laptop opens");
    let space = block(laptop.spaces().create()).expect("a space");
    let project = block(space.create("projects", [("name", Value::from("Upgrade to 0.7"))]))
        .expect("a project")
        .ids[0];
    let mut tasks = Vec::new();
    for (title, priority) in [("Write the fixture", 1i64), ("Open it with main", 2)] {
        let written = block(space.write(|tx| {
            tx.create(
                "tasks",
                [
                    ("title", Value::from(title)),
                    ("status", Value::from("open")),
                    ("priority", Value::from(priority)),
                    ("project", Value::from(project)),
                ],
            )?;
            Ok(())
        }))
        .expect("a task");
        tasks.push((written.ids[0], title));
    }

    // The phone is paired into the account by text, and holds the space.
    let phone =
        block(Db::open(device(&out, "phone").pairing().relay(&url))).expect("the phone opens");
    let invitation = block(phone.invitation())
        .to_string()
        .parse()
        .expect("an invitation");
    let paired = block(laptop.account().pair(PairKind::Device, &invitation)).expect("paired");
    let answer: PairingAnswer = paired.answer.to_string().parse().expect("an answer");
    block(phone.account().complete_pairing(&answer)).expect("the pairing completes");
    until("the phone holds the space and the tasks", || {
        block(phone.spaces().get(space.id()))
            .ok()
            .and_then(|held| block(held.get("tasks", tasks[1].0)).ok().flatten())
            .is_some()
    });
    until("the relay confirmed every change", || {
        synced(&laptop) && synced(&phone)
    });
    let laptop_member = laptop.member();
    let phone_member = phone.member();
    drop(phone);
    drop(laptop);

    // Offline, the phone marks a task done and adds one: the pending change.
    let phone = block(Db::open(device(&out, "phone").pairing())).expect("the phone reopens");
    let held = block(phone.spaces().get(space.id())).expect("the phone holds the space");
    let pending = block(held.write(|tx| {
        tx.update("tasks", tasks[0].0, [("status", Value::from("done"))])?;
        tx.create(
            "tasks",
            [
                ("title", Value::from("Written offline on 0.6")),
                ("status", Value::from("open")),
                ("priority", Value::from(3i64)),
            ],
        )?;
        Ok(())
    }))
    .expect("the pending change");
    assert_eq!(phone.sync().current().unconfirmed, 1, "one change waits");
    drop(phone);
    drop(runtime);

    let fixture = [
        "version=0.6.0-beta.4".to_owned(),
        format!("identity={identity}"),
        format!("laptop={laptop_member}"),
        format!("phone={phone_member}"),
        format!("space={}", space.id()),
        format!("project={project}"),
        format!("task1={}", tasks[0].0),
        format!("task2={}", tasks[1].0),
        format!("pending_change={}", pending.change),
        format!("pending_task={}", pending.ids[0]),
    ];
    std::fs::write(out.join("fixture.txt"), fixture.join("\n") + "\n").expect("fixture.txt");
    println!("wrote {}", out.display());
}
