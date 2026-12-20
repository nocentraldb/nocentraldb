//! A member's requests of stored files (RFC 0007, "Stored files"), as the
//! WebSocket server answers them (`ncdb-relay-server`,
//! `connection/file.rs`). Every check runs in the relay core; the
//! deployment's [`FileUrls`] make the URLs: presigned S3 URLs on AWS.

use ncdb_core::ids::MemberId;
use ncdb_relay::store::file::FileStore;
use ncdb_relay::store::pairing::PairingStore;
use ncdb_relay::wire::{self, FileRequest, Part};
use ncdb_relay::{ErrorCode, Granted};

use super::{FileUrls, Handler, Urls};
use crate::connections::{ConnectionApi, Connections};

impl<S, C, A, U> Handler<S, C, A, U>
where
    S: PairingStore + FileStore,
    C: Connections,
    A: ConnectionApi,
    U: Urls<S> + FileUrls<S>,
{
    /// The answer to a request of stored files of `member`: every check
    /// runs in the relay core; the deployment's [`FileUrls`] make the URLs.
    pub(super) async fn file(
        &self,
        member: MemberId,
        request: FileRequest,
    ) -> Result<Vec<u8>, ErrorCode> {
        let relay = &self.relay;
        let req = request.req();
        match request {
            FileRequest::Upload {
                space,
                id,
                size,
                hashes,
                ..
            } => match relay.file_upload(member, space, id, size, hashes).await? {
                Granted::Stored => Ok(wire::file_upload_stored(req)),
                Granted::Parts(granted) => {
                    let urls = self.urls.parts(relay, space, id, &granted).await?;
                    let parts: Vec<Part> = granted
                        .iter()
                        .zip(urls)
                        .map(|(part, url)| Part { n: part.n, url })
                        .collect();
                    Ok(wire::file_upload_parts(req, &parts).0)
                }
            },
            FileRequest::Commit { space, id, .. } => {
                relay.file_commit(member, space, id).await?;
                Ok(wire::file_commit(req))
            }
            FileRequest::Fetch { space, id, .. } => {
                let (token, size) = relay.file_fetch(member, space, id).await?;
                let url = self.urls.file(relay, space, id, token).await?;
                Ok(wire::file_fetch(req, &url, size))
            }
            FileRequest::Copy { from, to, id, .. } => {
                relay.file_copy(member, from, to, id).await?;
                Ok(wire::file_copy(req))
            }
        }
    }
}
