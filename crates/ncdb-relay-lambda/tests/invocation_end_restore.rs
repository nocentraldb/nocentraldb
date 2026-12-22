//! NOC-890 (names decided on NOC-1006): the operator's event
//! `{"ncdb-relay":"end-restore"}` ends a restore of the relay on AWS (RFC
//! 0007, "Restores and the relay epoch"). It re-applies every accepted
//! shred in the restored log, then draws a new epoch. A run that reaches
//! its deadline first stops after a space, draws no epoch and names that
//! space as `after`; the operator invokes `{"ncdb-relay":"end-restore",
//! "after":"<space hex>"}` to continue. Each run writes a start line and an
//! end line, as the backfill does, so a run the timeout cut off shows as a
//! start without an end.

#[path = "../../ncdb-core/tests/support/space.rs"]
mod space;

use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use ncdb_core::change::Change;
use ncdb_core::ids::SpaceId;
use ncdb_core::membership::{self, Role};
use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::store::{
    Entry, PersonKeyId, PersonKeyPut, PersonKeyRecord, PutOutcome, RelayStore, StoreError, Token,
    UploadId,
};
use ncdb_relay::{Config, ErrorCode, Pushed, Relay};
use ncdb_relay_lambda::invocation::{END_RESTORE_INPUT, Indexed, Sweep, Swept, invoke};
use ncdb_relay_lambda::{ConnectionApi, Handler, MemoryConnections, Posted, Urls};
use serde_json::{Value, json};
use space::{Space, account, id, key, other_account, person, wrapped};

const CREATOR: u8 = 0;
const WRITER: u8 = 1;
/// An admin of a second account, who signs off the shred.
const SECOND: u8 = 3;
const NOW: u64 = 1_800_000_000_000;

/// The log lines an invocation wrote, in order.
#[derive(Default)]
struct Log(Mutex<Vec<String>>);

impl Log {
    fn write(&self, line: &str) {
        self.0.lock().unwrap().push(line.to_owned());
    }

    fn lines(&self) -> Vec<Value> {
        let lines = self.0.lock().unwrap();
        lines
            .iter()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn take(&self) -> Vec<Value> {
        let lines = self.lines();
        self.0.lock().unwrap().clear();
        lines
    }
}

/// A sweep and backfill that must never run here.
struct Never;

impl Sweep for Never {
    async fn sweep(&self, _: u64, _: u64, _: Instant) -> Result<Swept, StoreError> {
        panic!("ending a restore runs no sweep")
    }
    async fn index_controls(&self, _: Instant) -> Result<Indexed, StoreError> {
        panic!("ending a restore runs no backfill")
    }
}

struct Nowhere;

impl ConnectionApi for Nowhere {
    async fn post(&self, _: &str, _: Vec<u8>) -> Result<Posted, StoreError> {
        Ok(Posted::Sent)
    }
    async fn close(&self, _: &str) -> Result<(), StoreError> {
        Ok(())
    }
}

struct NoUrls;

impl<S: RelayStore> Urls<S> for NoUrls {
    async fn upload(&self, _: UploadId, _: Token, _: u64) -> Result<String, ErrorCode> {
        Ok(String::from("http://uploads.invalid/"))
    }
    async fn download(&self, _: &Relay<S>, _: SpaceId, _: &Entry) -> Result<String, ErrorCode> {
        Ok(String::from("http://frames.invalid/"))
    }
}

impl<S: Sync> ncdb_relay_lambda::FileUrls<S> for NoUrls {
    async fn parts(
        &self,
        _: &Relay<S>,
        _: SpaceId,
        _: ncdb_relay::store::FileId,
        parts: &[ncdb_relay::GrantedPart],
    ) -> Result<Vec<String>, ErrorCode> {
        Ok(vec![String::from("http://parts.invalid/"); parts.len()])
    }
    async fn file(
        &self,
        _: &Relay<S>,
        _: SpaceId,
        _: ncdb_relay::store::FileId,
        _: Token,
    ) -> Result<String, ErrorCode> {
        Ok(String::from("http://files.invalid/"))
    }
}

type Tested = Handler<SqliteStore, MemoryConnections, Nowhere, NoUrls>;

fn handler() -> Tested {
    let mut name = [0u8; 8];
    getrandom::fill(&mut name).unwrap();
    let dir = std::env::temp_dir().join(format!(
        "ncdb-relay-lambda-{}",
        name.iter().map(|b| format!("{b:02x}")).collect::<String>()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let store = SqliteStore::open(&dir.join("relay.sqlite")).unwrap();
    let mut config = Config::new(BTreeSet::from([account().verifying_key().to_bytes()]));
    config.clock = || NOW;
    Handler::new(
        Relay::new(store, config),
        [0x5e; 16],
        MemoryConnections::default(),
        Nowhere,
        NoUrls,
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn record(space: &Space, who: u8) -> PersonKeyRecord {
    let generation = space.first_generation;
    let wrapped = wrapped(who, generation);
    let signature =
        membership::sign_record(&key(WRITER), space.space, person(who), generation, &wrapped);
    PersonKeyRecord {
        id: PersonKeyId(person(who)),
        generation,
        writer: id(WRITER),
        wrapped,
        signature: signature.to_vec(),
    }
}

/// A space created by `creator` as a restore can leave it: its log
/// accepted the shred of person 1's key, and person 1's record is stored
/// again beside person 2's.
async fn restored(relay: &Relay<SqliteStore>, creator: u8) -> SpaceId {
    let mut space = Space::new(creator);
    let genesis = space.genesis.clone();
    let writer = space.add(creator, WRITER, Role::Writer, &[&genesis]);
    space.certify_by(SECOND, other_account(1));
    let second = space.add(creator, SECOND, Role::Admin, &[&writer]);
    let one = space.person_key(WRITER, 1, 0xc1, &[&second]);
    let two = space.person_key(WRITER, 2, 0xc2, &[&one]);
    let changes: Vec<&Change> = vec![&genesis, &writer, &second, &one, &two];
    let frames = changes.iter().map(|c| c.bytes().to_vec()).collect();
    let pushed = relay.push(id(creator), space.space, frames).await.results;
    assert!(pushed.iter().all(|p| matches!(p, Pushed::Accepted(_))));
    let records = vec![record(&space, 1), record(&space, 2)];
    relay
        .put_person_keys(id(WRITER), space.space, records)
        .await
        .expect("both are stored");
    let shred = space.shred(WRITER, 1, &other_account(1), &[&two]);
    let pushed = relay
        .push(id(WRITER), space.space, vec![shred.bytes().to_vec()])
        .await;
    assert!(matches!(pushed.results[..], [Pushed::Accepted(_)]));
    let put = PersonKeyPut {
        record: record(&space, 1),
        replaces: None,
    };
    let outcome = relay.store().put_person_keys(space.space, vec![put]).await;
    assert_eq!(outcome.unwrap(), PutOutcome::Stored);
    space.space
}

async fn stored(relay: &Relay<SqliteStore>, space: SpaceId) -> Vec<[u8; 16]> {
    let records = relay.store().person_keys(space).await.unwrap();
    records.into_iter().map(|r| r.id.0).collect()
}

/// An invocation's deadline, as Lambda gives it: 29 seconds from now.
fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(29)
}

#[tokio::test]
async fn the_operator_s_event_ends_a_restore_and_logs_the_new_epoch() {
    let handler = handler();
    let relay = handler.relay();
    let space = restored(relay, CREATOR).await;
    let before = relay.store().epoch().await.unwrap();
    let log = Log::default();
    assert_eq!(END_RESTORE_INPUT, r#"{"ncdb-relay":"end-restore"}"#);
    let input: Value = serde_json::from_str(END_RESTORE_INPUT).unwrap();

    let failed = invoke(&handler, &Never, input, NOW, deadline(), &|l| log.write(l)).await;

    assert!(!failed);
    let epoch = relay.store().epoch().await.unwrap();
    assert_ne!(epoch, before);
    assert_eq!(stored(relay, space).await, [person(2)]);
    let lines = log.lines();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[0]["restore"], "end");
    assert_eq!(lines[0]["phase"], "start");
    assert_eq!(lines[0]["at"], NOW);
    let end = &lines[1];
    assert_eq!(end["restore"], "end");
    assert_eq!(end["phase"], "end");
    assert_eq!(end["state"], "done");
    assert_eq!(end["epoch"], hex(&epoch.0));
    assert_eq!(end["spaces"], 1);
    assert_eq!(end["deleted"], 1);
    assert!(end.get("after").is_none(), "{end}");
    assert!(end.get("failed").is_none(), "{end}");
}

#[tokio::test]
async fn a_run_out_of_time_names_the_space_it_stopped_after_and_the_next_continues() {
    let handler = handler();
    let relay = handler.relay();
    let mut spaces = vec![restored(relay, CREATOR).await, restored(relay, 4).await];
    spaces.sort();
    let before = relay.store().epoch().await.unwrap();
    let log = Log::default();
    let input: Value = serde_json::from_str(END_RESTORE_INPUT).unwrap();

    // Its deadline lies within the margin the run keeps, so it stops after
    // the first space.
    let failed = invoke(&handler, &Never, input, NOW, Instant::now(), &|l| {
        log.write(l)
    })
    .await;

    assert!(!failed);
    let end = log.take().pop().unwrap();
    assert_eq!(end["state"], "paused", "{end}");
    assert_eq!(end["after"], hex(&spaces[0].0));
    assert_eq!(
        (end["spaces"].clone(), end["deleted"].clone()),
        (json!(1), json!(1))
    );
    assert!(end.get("epoch").is_none(), "{end}");
    assert_eq!(relay.store().epoch().await.unwrap(), before);
    assert_eq!(stored(relay, spaces[1]).await, [person(1), person(2)]);

    let next = json!({"ncdb-relay": "end-restore", "after": hex(&spaces[0].0)});
    let failed = invoke(&handler, &Never, next, NOW, deadline(), &|l| log.write(l)).await;

    assert!(!failed);
    let lines = log.take();
    assert_eq!(
        lines[0]["after"],
        hex(&spaces[0].0),
        "the start line names it"
    );
    let end = &lines[1];
    assert_eq!(end["state"], "done", "{end}");
    assert_eq!(
        (end["spaces"].clone(), end["deleted"].clone()),
        (json!(1), json!(1))
    );
    let epoch = relay.store().epoch().await.unwrap();
    assert_ne!(epoch, before);
    assert_eq!(end["epoch"], hex(&epoch.0));
    assert_eq!(stored(relay, spaces[1]).await, [person(2)]);
}

#[tokio::test]
async fn an_end_restore_event_of_another_shape_is_refused_and_changes_nothing() {
    let handler = handler();
    let relay = handler.relay();
    let space = restored(relay, CREATOR).await;
    let before = relay.store().epoch().await.unwrap();
    let log = Log::default();
    let others = [
        json!({"ncdb-relay": "end-restore", "after": "zz"}),
        json!({"ncdb-relay": "end-restore", "after": "0102"}),
        json!({"ncdb-relay": "end-restore", "after": 5}),
        json!({"ncdb-relay": "end-restore", "after": null}),
        json!({"ncdb-relay": "end-restore", "budget": 1}),
        json!({"ncdb-relay": "end-restore", "after": hex(&[0; 16]), "budget": 1}),
        json!({"ncdb-relay": "end_restore"}),
    ];

    for other in others {
        let failed = invoke(&handler, &Never, other.clone(), NOW, deadline(), &|l| {
            log.write(l)
        })
        .await;
        assert!(!failed);
        let line = log.take().pop().unwrap();
        assert!(line.get("refused").is_some(), "{other}: {line}");
    }
    assert_eq!(relay.store().epoch().await.unwrap(), before);
    assert_eq!(stored(relay, space).await, [person(1), person(2)]);
}
