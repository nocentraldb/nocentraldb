//! One connection's requests of stored files (RFC 0007, "Stored files").
//! Every check runs in the relay core; this module turns the tokens it
//! grants into the server's URLs, `/parts/<token>` and `/files/<token>`,
//! and answers.

use ncdb_core::ids::MemberId;
use ncdb_relay::Granted;
use ncdb_relay::store::TokenUrls;
use ncdb_relay::store::file::FileTokenUrls;
use ncdb_relay::store::pairing::PairingStore;
use ncdb_relay::wire::{self, FileRequest, Part};

use super::{Connection, blocking};
use crate::http::{FILES, PARTS, hex};

impl<S: TokenUrls + PairingStore + FileTokenUrls + 'static> Connection<S> {
    /// A request of stored files of `member`. The connection stays open
    /// whatever the answer.
    pub(super) async fn file(&mut self, member: MemberId, request: FileRequest) -> bool {
        let relay = self.shared.relay.clone();
        let base_url = self.shared.base_url.clone();
        let req = request.req();
        let answer = match request {
            FileRequest::Upload {
                space,
                id,
                size,
                hashes,
                ..
            } => blocking(async move { relay.file_upload(member, space, id, size, hashes).await })
                .await
                .map(|granted| match granted {
                    Granted::Stored => wire::file_upload_stored(req),
                    Granted::Parts(parts) => {
                        let parts: Vec<Part> = parts
                            .iter()
                            .map(|part| Part {
                                n: part.n,
                                url: format!("{base_url}{PARTS}{}", hex(&part.token)),
                            })
                            .collect();
                        wire::file_upload_parts(req, &parts).0
                    }
                }),
            FileRequest::Commit { space, id, .. } => {
                blocking(async move { relay.file_commit(member, space, id).await })
                    .await
                    .map(|()| wire::file_commit(req))
            }
            FileRequest::Fetch { space, id, .. } => {
                blocking(async move { relay.file_fetch(member, space, id).await })
                    .await
                    .map(|(token, size)| {
                        wire::file_fetch(req, &format!("{base_url}{FILES}{}", hex(&token)), size)
                    })
            }
            FileRequest::Copy { from, to, id, .. } => {
                blocking(async move { relay.file_copy(member, from, to, id).await })
                    .await
                    .map(|()| wire::file_copy(req))
            }
        };
        self.answer(req, answer).await
    }
}
