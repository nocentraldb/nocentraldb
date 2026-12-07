//! RFC 0007, "Keys and the person-key store": a backend may read `keys`
//! from an index that lags behind the log, as DynamoDB's control-only
//! index does (NOC-660). A control change the index does not hold yet is
//! missing from the answer, and the answer moves past it; the member gets
//! it from its pull, which reads the log itself.

mod support;

use ncdb_core::ids::SpaceId;
use ncdb_core::membership::Role;
use ncdb_relay::conformance::block_on;
use ncdb_relay::page::Downloads;
use ncdb_relay::store::{Entry, RelayStore};
use ncdb_relay::wire::Item;
use ncdb_relay::{ErrorCode, Pushed, Relay};
use support::lagging::Lagging;
use support::space::{Space, id};
use support::{config, push, relay};

const CREATOR: u8 = 0;
const WRITER: u8 = 1;

struct Urls;

impl Downloads for Urls {
    async fn url(&self, _: SpaceId, entry: &Entry) -> Result<String, ErrorCode> {
        Ok(format!("https://frames.invalid/{}", entry.position))
    }
}

fn positions(items: &[Item]) -> Vec<u64> {
    items.iter().map(|item| item.position).collect()
}

#[test]
fn a_control_change_the_index_does_not_hold_yet_comes_with_the_pull() {
    let (writing, dir) = relay();
    let mut space = Space::new(CREATOR);
    let genesis = space.genesis.clone();
    let writer = space.add(CREATOR, WRITER, Role::Writer, &[&genesis]);
    let sealed = space.sealed(CREATOR, Vec::new());
    let envelope = space.envelope(CREATOR, WRITER, &[&writer]);
    let later = space.sealed(CREATOR, Vec::new());
    let log = [&genesis, &writer, &sealed, &envelope, &later];
    for result in push(&writing, CREATOR, space.space, &log) {
        assert!(matches!(result, Pushed::Accepted(_)), "{result:?}");
    }
    // The writer's envelope, at position 4, is not in the index yet.
    let lagging = Relay::new(Lagging::new(dir.store(), [4]), config());
    let epoch = block_on(lagging.store().epoch()).expect("the epoch");

    let keys = block_on(lagging.keys(&Urls, id(WRITER), space.space, epoch, 0, u64::MAX))
        .expect("the writer reads its keys");
    assert!(keys.envelopes.is_empty(), "the lagging index misses it");
    assert_eq!(positions(&keys.controls), [1, 2]);
    assert_eq!(keys.next, None, "the answer moves past it");

    let pulled =
        block_on(lagging.pull(id(WRITER), space.space, epoch, 0, 100)).expect("the writer pulls");
    let at_four = pulled
        .entries
        .iter()
        .find(|entry| entry.position == 4)
        .expect("the pull brings position 4");
    assert_eq!(at_four.frame, envelope.bytes());
    assert_eq!(
        pulled
            .entries
            .iter()
            .map(|e| e.position)
            .collect::<Vec<_>>(),
        [1, 2, 3, 4, 5]
    );
}
