//! RFC 0007, "Keys and the person-key store": a relay that withholds a
//! control change from a `keys` answer only delays what the pull then
//! brings. Every backend answers `keys` with every control change of the
//! range it reads (NOC-666; on DynamoDB the control numbers close the
//! index's lag, NOC-833 Q1), so this is what a member sees from a relay
//! that holds one back, which GENESIS.md says a relay can always do.

mod support;

use ncdb_core::ids::SpaceId;
use ncdb_core::membership::Role;
use ncdb_relay::conformance::block_on;
use ncdb_relay::page::Downloads;
use ncdb_relay::store::{Entry, RelayStore};
use ncdb_relay::wire::Item;
use ncdb_relay::{ErrorCode, Pushed, Relay};
use support::space::{Space, id};
use support::withholding::Withholding;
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
fn a_control_change_a_relay_withholds_from_keys_comes_with_the_pull() {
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
    // A relay that withholds the writer's envelope, at position 4.
    let withholding = Relay::new(Withholding::new(dir.store(), [4]), config());
    let epoch = block_on(withholding.store().epoch()).expect("the epoch");

    let keys = block_on(withholding.keys(&Urls, id(WRITER), space.space, epoch, 0, u64::MAX))
        .expect("the writer reads its keys");
    assert!(keys.envelopes.is_empty(), "the relay withheld it");
    assert_eq!(positions(&keys.controls), [1, 2]);
    assert_eq!(keys.next, None, "the answer moves past it");

    let pulled = block_on(withholding.pull(id(WRITER), space.space, epoch, 0, 100))
        .expect("the writer pulls");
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
