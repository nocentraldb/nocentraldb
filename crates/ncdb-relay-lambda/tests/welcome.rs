//! A member added to a space while its connection opens (NOC-1022), on the
//! handler that runs on AWS: another invocation's push adds the member
//! after `welcome` read the member's spaces and before the connection is
//! stored as the member's, where that push looks for the member's
//! connections to send `added`. The member still learns of the space on
//! that connection, in `welcome`.

#[path = "../../ncdb-relay-server/tests/support/mod.rs"]
mod support;

use std::collections::BTreeSet;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Mutex;

use ncdb_core::cbor::{self, Value};
use ncdb_core::ids::{MemberId, SpaceId};
use ncdb_core::membership::Role;
use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::store::{Entry, FileId, RelayStore, StoreError, Token, UploadId};
use ncdb_relay::{Config, ErrorCode, GrantedPart, Relay};
use ncdb_relay_lambda::connections::{Connection, Connections, Stage, Subscription};
use ncdb_relay_lambda::{Body, ConnectionApi, Event, FileUrls, Handler, MemoryConnections};
use ncdb_relay_lambda::{Posted, Route, Urls};
use support::space::{self, Space, account};
use support::{TempDir, array, auth, bytes, field, kind, message};

/// What runs once, when the connection is first stored as the member's.
type Rival = Pin<Box<dyn Future<Output = ()> + Send>>;

/// The in-memory connections, which run the rival right before the
/// connection of `member` is first stored as acting as that member.
struct Interleaved {
    inner: MemoryConnections,
    member: MemberId,
    rival: Mutex<Option<Rival>>,
}

impl Connections for Interleaved {
    async fn put(&self, id: &str, connection: Connection) -> Result<(), StoreError> {
        if connection.stage == Stage::Member(self.member) {
            let rival = self.rival.lock().unwrap().take();
            if let Some(rival) = rival {
                rival.await;
            }
        }
        self.inner.put(id, connection).await
    }

    async fn get(&self, id: &str) -> Result<Option<Connection>, StoreError> {
        self.inner.get(id).await
    }

    async fn remove(&self, id: &str) -> Result<(), StoreError> {
        self.inner.remove(id).await
    }

    async fn subscribe(
        &self,
        id: &str,
        space: SpaceId,
        subscription: Subscription,
    ) -> Result<(), StoreError> {
        self.inner.subscribe(id, space, subscription).await
    }

    async fn unsubscribe(&self, id: &str, space: SpaceId) -> Result<(), StoreError> {
        self.inner.unsubscribe(id, space).await
    }

    async fn subscribers(&self, space: SpaceId) -> Result<Vec<(String, Subscription)>, StoreError> {
        self.inner.subscribers(space).await
    }

    async fn of_member(&self, member: MemberId) -> Result<Vec<String>, StoreError> {
        self.inner.of_member(member).await
    }

    async fn follow(&self, id: &str, identity: [u8; 32]) -> Result<(), StoreError> {
        self.inner.follow(id, identity).await
    }

    async fn unfollow(&self, id: &str) -> Result<(), StoreError> {
        self.inner.unfollow(id).await
    }

    async fn following(&self, id: &str) -> Result<Option<[u8; 32]>, StoreError> {
        self.inner.following(id).await
    }

    async fn followers(&self, identity: [u8; 32]) -> Result<Vec<String>, StoreError> {
        self.inner.followers(identity).await
    }
}

/// A connection API that records what is posted, decoded.
#[derive(Default)]
struct Recording(Mutex<Vec<(String, Value)>>);

impl ConnectionApi for Recording {
    async fn post(&self, id: &str, message: Vec<u8>) -> Result<Posted, StoreError> {
        let text = std::str::from_utf8(&message).expect("a post is text");
        let bytes = ncdb_relay::wire::from_text(text).expect("a post is base64");
        let value = cbor::decode(&bytes).expect("canonical CBOR");
        self.0.lock().unwrap().push((id.to_owned(), value));
        Ok(Posted::Sent)
    }

    async fn close(&self, _: &str) -> Result<(), StoreError> {
        Ok(())
    }
}

impl Recording {
    /// The messages posted to the connection `id`.
    fn to(&self, id: &str) -> Vec<Value> {
        let posts = self.0.lock().unwrap();
        posts
            .iter()
            .filter(|(to, _)| to == id)
            .map(|(_, value)| value.clone())
            .collect()
    }
}

/// No large changes or files in this test.
struct NoUrls;

impl<S: RelayStore> Urls<S> for NoUrls {
    async fn upload(&self, _: UploadId, _: Token, _: u64) -> Result<String, ErrorCode> {
        Err(ErrorCode::Unavailable)
    }
    async fn download(&self, _: &Relay<S>, _: SpaceId, _: &Entry) -> Result<String, ErrorCode> {
        Err(ErrorCode::Unavailable)
    }
}

impl<S: Sync> FileUrls<S> for NoUrls {
    async fn parts(
        &self,
        _: &Relay<S>,
        _: SpaceId,
        _: FileId,
        _: &[GrantedPart],
    ) -> Result<Vec<String>, ErrorCode> {
        Err(ErrorCode::Unavailable)
    }
    async fn file(
        &self,
        _: &Relay<S>,
        _: SpaceId,
        _: FileId,
        _: Token,
    ) -> Result<String, ErrorCode> {
        Err(ErrorCode::Unavailable)
    }
}

/// A relay core on the SQLite database at `path`, for the test account.
fn relay(path: &Path) -> Relay<SqliteStore> {
    let store = SqliteStore::open(path).expect("the database opens");
    let allowed = BTreeSet::from([account().verifying_key().to_bytes()]);
    Relay::new(store, Config::new(allowed))
}

/// An event on the connection `id`, now.
fn event(id: &str, route: Route, body: Body) -> Event {
    let now = ncdb_relay_lambda::contract::now();
    Event {
        route,
        connection: id.to_owned(),
        body,
        at: now,
        connected_at: now,
    }
}

fn sent(value: &Value) -> Body {
    Body::Message(cbor::encode(value))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_added_while_its_connection_opens_learns_of_the_space() {
    let dir = TempDir::new();
    let mut space = Space::new(0);
    let genesis = space.genesis.clone();
    let add = space.add(0, 1, Role::Writer, &[&genesis]);
    // Another invocation, on the same tables: the creator's push of the
    // genesis, and later of the add.
    let other = relay(&dir.database());
    let pushed = other
        .push(space::id(0), space.space, vec![genesis.bytes().to_vec()])
        .await;
    assert_eq!(pushed.results.len(), 1);

    let (id, target) = ("member", space.space);
    let rival: Rival = Box::pin(async move {
        let pushed = other
            .push(space::id(0), target, vec![add.bytes().to_vec()])
            .await;
        assert_eq!(pushed.added, [space::id(1)], "the push adds the member");
    });
    let connections = Interleaved {
        inner: MemoryConnections::default(),
        member: space::id(1),
        rival: Mutex::new(Some(rival)),
    };
    let handler = Handler::new(
        relay(&dir.database()),
        support::RELAY_ID,
        connections,
        Recording::default(),
        NoUrls,
    );

    handler.handle(event(id, Route::Connect, Body::None)).await;
    let versions = Value::Array(vec![Value::Unsigned(1)]);
    let hello = message("hello", None, &[(3, versions)]);
    handler
        .handle(event(id, Route::Message, sent(&hello)))
        .await;
    let challenge = handler.api().to(id).pop().expect("a challenge");
    assert_eq!(kind(&challenge), "challenge");
    let relay_id = bytes(field(&challenge, 4)).to_vec();
    let nonce: [u8; 32] = bytes(field(&challenge, 5)).try_into().unwrap();
    let auth = auth(1, &relay_id, &nonce);
    handler.handle(event(id, Route::Message, sent(&auth))).await;

    let posts = handler.api().to(id);
    let welcome = &posts[1];
    assert_eq!(kind(welcome), "welcome", "{welcome:?}");
    // This covers an add that lands before the connection is stored as the
    // member's: the read after the store holds it. It does not cover an add
    // after the store, whose push sends `added`, nor that `added` reaching
    // the member before `welcome`.
    let listed = array(field(welcome, 5))
        .iter()
        .any(|listed| bytes(listed) == target.0);
    assert!(listed, "`welcome` names the space: {posts:?}");
}
