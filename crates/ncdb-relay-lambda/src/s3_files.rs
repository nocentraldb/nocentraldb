//! The URLs of stored files on AWS (RFC 0007, "How stored files go to
//! S3"), for the handler: [`S3Urls`] presigns them, and a part's URL names
//! the upload's S3 multipart upload, which the AWS backend records. The
//! relay core's tokens play no part here.

use ncdb_core::ids::SpaceId;
use ncdb_relay::store::{FileId, Token};
use ncdb_relay::{ErrorCode, GrantedPart, Relay};
use ncdb_relay_aws::AwsStore;

use crate::handler::FileUrls;
use crate::s3::S3Urls;

impl FileUrls<AwsStore> for S3Urls {
    async fn parts(
        &self,
        relay: &Relay<AwsStore>,
        space: SpaceId,
        id: FileId,
        parts: &[GrantedPart],
    ) -> Result<Vec<String>, ErrorCode> {
        if parts.is_empty() {
            return Ok(Vec::new());
        }
        let upload_id = relay
            .store()
            .file_upload_id(space, id)
            .await?
            .ok_or(ErrorCode::Unavailable)?;
        let mut urls = Vec::with_capacity(parts.len());
        for part in parts {
            urls.push(self.part_url(space, id, &upload_id, part).await?);
        }
        Ok(urls)
    }

    async fn file(
        &self,
        _: &Relay<AwsStore>,
        space: SpaceId,
        id: FileId,
        _: Token,
    ) -> Result<String, ErrorCode> {
        self.file_url(space, id).await
    }
}
