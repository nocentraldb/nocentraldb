//! `keys` (RFC 0007, "Keys and the person-key store"): the control changes
//! a member reads before its first pull of a space it joins. One answer is
//! one page: every control change of the log after `after`, whatever its
//! verdict, in position order, sorted into the key envelopes addressed to
//! the member, the key chain entries and every other control change. The
//! member folds them itself.
//!
//! A page reads the log up to a bound the backend sets, `span` positions
//! after `after`, so that one answer stays within its time limits however
//! few of those positions are control changes, and it stops before it would
//! outgrow one message. `next` is then the last position it read, and the
//! member asks again after it; an answer without `next` is the last. A page
//! may hold no entry, when the range it read held no control change the
//! member gets (NOC-658).
//!
//! **What it leaves out.** The sealed changes, which come with the pull.

use ncdb_core::change::Change;
use ncdb_core::ids::{MemberId, SpaceId};
use ncdb_core::membership::{ControlBody, Entry as ControlEntry};

use crate::page::Downloads;
use crate::store::{Entry, Epoch, Position, RelayStore};
use crate::wire::{self, Carried, Item, MAX_INLINE, MAX_MESSAGE};
use crate::{ErrorCode, Relay};

/// The most control entries read from the log at once.
const CHUNK: u32 = 64;

/// One answer to `keys`: its three lists, each in position order, and
/// where to ask again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    /// The key envelopes whose recipient is the member that asks.
    pub envelopes: Vec<Item>,
    /// Every key chain entry.
    pub chain: Vec<Item>,
    /// Every other control change: the genesis, an equivocated one too,
    /// membership entries, envelopes to other members, person-key entries,
    /// shreds, account key statement entries, erasure decisions and entry
    /// types this relay does not read.
    pub controls: Vec<Item>,
    /// The last position the answer read, to ask again after; none when
    /// the answer reached the head of the log.
    pub next: Option<Position>,
}

impl Keys {
    fn is_empty(&self) -> bool {
        self.envelopes.is_empty() && self.chain.is_empty() && self.controls.is_empty()
    }
}

/// The list of an answer to `reader` that a control change goes into.
#[derive(Clone, Copy)]
enum List {
    Envelopes,
    Chain,
    Controls,
}

/// The list `frame` goes into: every control change goes into one, since
/// any of them may be in the causal past of the ones after it (RFC 0008,
/// "Glossary": causal past), and a member folds a control change whose
/// causal past it lacks as if that past did not hold it.
fn list(frame: &[u8], reader: MemberId) -> List {
    let body = Change::decode(frame)
        .ok()
        .and_then(|change| ControlBody::decode(&change.header().payload).ok());
    match body.map(|body| body.entry) {
        Some(ControlEntry::KeyEnvelope(envelope)) if envelope.recipient == reader => {
            List::Envelopes
        }
        Some(ControlEntry::KeyChain(_)) => List::Chain,
        _ => List::Controls,
    }
}

/// `entry` as an answer carries it: inline, or as a download when its
/// frame does not fit into a message.
async fn item<D: Downloads>(
    downloads: &D,
    space: SpaceId,
    entry: Entry,
) -> Result<Item, ErrorCode> {
    let carried = if entry.frame.len() > MAX_INLINE {
        Carried::Download {
            url: downloads.url(space, &entry).await?,
            size: entry.frame.len() as u64,
        }
    } else {
        Carried::Frame(entry.frame)
    };
    Ok(Item {
        position: entry.position,
        accepted_at: entry.accepted_at,
        carried,
    })
}

impl<S: RelayStore> Relay<S> {
    /// `keys`: one page of the control changes of `space` after `after`
    /// that `reader` gets, reading no further than `span` positions after
    /// `after`, in relay epoch `epoch`. `downloads` makes the URL of a
    /// frame too large to carry inline.
    pub async fn keys<D: Downloads>(
        &self,
        downloads: &D,
        reader: MemberId,
        space: SpaceId,
        epoch: Epoch,
        after: Position,
        span: u64,
    ) -> Result<Keys, ErrorCode> {
        if self.store().epoch().await? != epoch {
            return Err(ErrorCode::EpochChanged);
        }
        let Some(head) = self.store().head(space).await? else {
            return Err(ErrorCode::UnknownSpace);
        };
        self.check_uploader(reader, space).await?;
        if after > head {
            return Err(ErrorCode::BadCursor);
        }
        let until = after.saturating_add(span).min(head);
        let mut keys = Keys::default();
        let mut size = wire::keys_overhead(space);
        let mut read = after;
        loop {
            let page = self
                .store()
                .read_controls_until(space, read, until, CHUNK)
                .await?;
            let last = page.len() < CHUNK as usize;
            for entry in page {
                let list = list(&entry.frame, reader);
                let item = item(downloads, space, entry).await?;
                let grown = size + wire::item_size(&item);
                if grown > MAX_MESSAGE && !keys.is_empty() {
                    keys.next = Some(read);
                    return Ok(keys);
                }
                size = grown;
                read = item.position;
                match list {
                    List::Envelopes => keys.envelopes.push(item),
                    List::Chain => keys.chain.push(item),
                    List::Controls => keys.controls.push(item),
                }
            }
            if last {
                break;
            }
        }
        if until < head {
            keys.next = Some(until);
        }
        Ok(keys)
    }
}
