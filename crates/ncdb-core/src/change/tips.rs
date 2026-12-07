//! What the tips of a log read of a payload: its clock and its
//! dependencies, decoded without its operations (NOC-855). The one pass
//! over a log after a reopen reads them of every folded sealed change, and
//! decoding each change's operations too cost about a sixth of it.

use std::collections::BTreeSet;

use minicbor::Decoder;

use super::fields::{dependencies, unsigned};
use super::{ChangeError, PAYLOAD_DEPTH, Payload};
use crate::cbor;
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
    /// The clock and the dependencies of the payload map `bytes`, its
    /// other entries skipped undecoded. Bytes this does not read are
    /// decoded as a whole [`Payload`], which says why they are no payload.
    pub fn decode(bytes: &[u8]) -> Result<PayloadTips, ChangeError> {
        match streamed(bytes) {
            Some(tips) => Ok(tips),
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

/// Keys 2 and 3 of the payload map, each decoded on its own, every other
/// entry skipped.
fn streamed(bytes: &[u8]) -> Option<PayloadTips> {
    let mut decoder = Decoder::new(bytes);
    let entries = decoder.map().ok()??;
    let (mut clock, mut deps) = (None, None);
    for _ in 0..entries {
        let key = decoder.u64().ok()?;
        let start = decoder.position();
        decoder.skip().ok()?;
        if key != 2 && key != 3 {
            continue;
        }
        let value = cbor::decode_at(&bytes[start..decoder.position()], PAYLOAD_DEPTH + 1).ok()?;
        match key {
            2 => clock = Some(Hlc(unsigned((key, value)).ok()?)),
            _ => deps = Some(dependencies((key, value)).ok()?),
        }
    }
    Some(PayloadTips {
        clock: clock?,
        dependencies: deps?,
    })
}
