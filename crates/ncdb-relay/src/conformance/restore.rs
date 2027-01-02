//! The suite's rule for what a restore reads (RFC 0007, "Restores and the
//! relay epoch"; NOC-890): the spaces that hold person-key records, so
//! that the relay re-applies the shreds of those spaces' logs and reads no
//! other space.

use super::{Backend, block_on, person_key, put, space};
use crate::store::{PersonKeyId, PutOutcome, RelayStore};

/// The spaces that hold at least one person-key record come in space id
/// order, each once, after the space given and at most as many as asked
/// for. A space whose records were all deleted is not one of them.
pub fn the_spaces_with_person_key_records_are_listed_in_pages<B: Backend>(backend: &B) {
    let store = backend.connect();
    assert!(
        block_on(store.person_key_spaces(None, 10))
            .unwrap()
            .is_empty(),
        "an empty relay holds no records"
    );
    for (at, ids) in [(4, &[1, 2][..]), (1, &[7]), (9, &[3]), (6, &[5])] {
        let records: Vec<_> = ids.iter().map(|&id| (person_key(id, 1), None)).collect();
        assert_eq!(put(&store, space(at), &records), PutOutcome::Stored);
    }
    block_on(store.delete_person_keys(space(6), vec![PersonKeyId([5; 16])])).unwrap();

    let fresh = backend.connect();
    assert_eq!(
        block_on(fresh.person_key_spaces(None, 10)).unwrap(),
        [space(1), space(4), space(9)],
        "space 4 once for its two records, space 6 not once its record is gone"
    );
    assert_eq!(
        block_on(fresh.person_key_spaces(None, 2)).unwrap(),
        [space(1), space(4)]
    );
    assert_eq!(
        block_on(fresh.person_key_spaces(Some(space(4)), 2)).unwrap(),
        [space(9)]
    );
    assert_eq!(
        block_on(fresh.person_key_spaces(Some(space(2)), 1)).unwrap(),
        [space(4)],
        "after a space that holds no records"
    );
    assert!(
        block_on(fresh.person_key_spaces(Some(space(9)), 10))
            .unwrap()
            .is_empty()
    );
}
