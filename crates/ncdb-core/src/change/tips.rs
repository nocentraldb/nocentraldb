//! What the tips of a log read of a payload: its clock and its
//! dependencies, read without decoding its operations (NOC-855). The one pass
//! over a log after a reopen reads them of every folded sealed change, and
//! decoding each change's operations too cost about a sixth of it.

use std::collections::BTreeSet;

use super::{ChangeError, Payload, stream};
use crate::clock::Hlc;
use crate::ids::ChangeId;

/// A payload's clock (key 2) and dependencies (key 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PayloadTips {
    /// Key 2: the hybrid logical clock.
    pub clock: Hlc,
    /// Key 3: the author's heads when it wrote.
    pub dependencies: BTreeSet<ChangeId>,
}

impl PayloadTips {
    /// The clock and the dependencies of the payload map `bytes`, read as
    /// [`Payload::decode`] reads the map, except that each item of key 4
    /// is only checked to be canonical CBOR, not decoded as an
    /// operation. Bytes this does not take are decoded as a whole
    /// [`Payload`], which says why they are no payload.
    pub fn decode(bytes: &[u8]) -> Result<PayloadTips, ChangeError> {
        match stream::decode_without_operations(bytes) {
            Some(payload) => Ok(PayloadTips::from(payload)),
            None => Payload::decode(bytes).map(PayloadTips::from),
        }
    }
}

impl From<Payload> for PayloadTips {
    fn from(payload: Payload) -> PayloadTips {
        PayloadTips {
            clock: payload.clock,
            dependencies: payload.dependencies,
        }
    }
}
