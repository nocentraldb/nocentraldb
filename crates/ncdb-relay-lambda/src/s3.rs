//! The URLs of large changes on AWS: presigned S3 URLs, as RFC 0007 says
//! ("How large changes go to S3"). An upload's frame goes to
//! `uploads/<upload id>` through a PUT URL valid for 15 minutes, with its
//! size fixed in the signature, so S3 refuses a body of any other length.
//! An entry's frame comes from `frames/<space id>/<change id>` through a
//! GET URL valid for 5 minutes, so large frames never pass through Lambda
//! on the way out. A stored file's part goes into the upload's multipart
//! upload under `files/<space id>/<file id>` through an `UploadPart` URL
//! valid for 15 minutes that signs the part's size and its SHA-256
//! checksum, the hash the member announced, so S3 takes only that part's
//! bytes; the committed file comes from there through a GET URL valid for
//! 5 minutes, which a member resumes with `Range` (RFC 0007, "How stored
//! files go to S3"). Presigning signs locally; it calls no AWS API.
//!
//! The relay core's tokens play no part here: the AWS backend's `tokens`
//! table, which serves them on a deployment that serves its own URLs, is
//! not used by a relay behind API Gateway.

use std::time::Duration;

use aws_sdk_s3::Client;
use aws_sdk_s3::presigning::PresigningConfig;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ncdb_core::ids::SpaceId;
use ncdb_relay::store::{Entry, FileId, RelayStore, Token, UploadId};
use ncdb_relay::{
    DOWNLOAD_URL_VALID_FOR, ErrorCode, FILE_URL_VALID_FOR, GrantedPart, PART_URL_VALID_FOR, Relay,
    UPLOAD_URL_VALID_FOR,
};
use ncdb_relay_aws::{AwsStore, file_key, frame_key, upload_key};

use crate::handler::{FileUrls, Urls};

/// The presigned URLs of the bucket `bucket`, signed with the client's
/// credentials.
#[derive(Clone)]
pub struct S3Urls {
    s3: Client,
    bucket: String,
}

impl std::fmt::Debug for S3Urls {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("S3Urls")
            .field("bucket", &self.bucket)
            .finish_non_exhaustive()
    }
}

impl S3Urls {
    /// The URLs of `bucket`, presigned by `s3`.
    pub fn new(s3: Client, bucket: impl Into<String>) -> S3Urls {
        S3Urls {
            s3,
            bucket: bucket.into(),
        }
    }
}

impl S3Urls {
    /// The `UploadPart` URL of `part` of the multipart upload `upload_id`
    /// of `id` in `space`: S3 numbers parts from 1, and the signature
    /// fixes the part's size and its SHA-256 checksum, which the member
    /// sends as the header `x-amz-checksum-sha256`.
    pub async fn part_url(
        &self,
        space: SpaceId,
        id: FileId,
        upload_id: &str,
        part: &GrantedPart,
    ) -> Result<String, ErrorCode> {
        let number = i32::try_from(part.n + 1).map_err(|_| ErrorCode::FileTooLarge)?;
        let size = i64::try_from(part.size).map_err(|_| ErrorCode::FileTooLarge)?;
        let presigned = self
            .s3
            .upload_part()
            .bucket(&self.bucket)
            .key(file_key(space, id))
            .upload_id(upload_id)
            .part_number(number)
            .content_length(size)
            .checksum_sha256(STANDARD.encode(part.hash))
            .presigned(valid_for(PART_URL_VALID_FOR)?)
            .await
            .map_err(|_| ErrorCode::Unavailable)?;
        Ok(presigned.uri().to_owned())
    }

    /// The GET URL of the committed file `id` of `space`.
    pub async fn file_url(&self, space: SpaceId, id: FileId) -> Result<String, ErrorCode> {
        let presigned = self
            .s3
            .get_object()
            .bucket(&self.bucket)
            .key(file_key(space, id))
            .presigned(valid_for(FILE_URL_VALID_FOR)?)
            .await
            .map_err(|_| ErrorCode::Unavailable)?;
        Ok(presigned.uri().to_owned())
    }
}

/// The relay core's tokens play no part here either: a part's URL names
/// the upload's multipart upload, which the AWS backend records.
impl FileUrls<AwsStore> for S3Urls {
    async fn part(
        &self,
        relay: &Relay<AwsStore>,
        space: SpaceId,
        id: FileId,
        part: &GrantedPart,
    ) -> Result<String, ErrorCode> {
        let upload_id = relay
            .store()
            .file_upload_id(space, id)
            .await?
            .ok_or(ErrorCode::Unavailable)?;
        self.part_url(space, id, &upload_id, part).await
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

/// The S3 client the function presigns with and stores through, from
/// the function's AWS configuration. The tests presign with it too, so a
/// change of the client's settings shows in the URLs they inspect
/// (NOC-348).
pub fn client(aws: &aws_config::SdkConfig) -> Client {
    Client::new(aws)
}

fn valid_for(ms: u64) -> Result<PresigningConfig, ErrorCode> {
    PresigningConfig::expires_in(Duration::from_millis(ms)).map_err(|_| ErrorCode::Unavailable)
}

impl<S: RelayStore> Urls<S> for S3Urls {
    async fn upload(&self, id: UploadId, _: Token, size: u64) -> Result<String, ErrorCode> {
        let size = i64::try_from(size).map_err(|_| ErrorCode::TooLarge)?;
        let presigned = self
            .s3
            .put_object()
            .bucket(&self.bucket)
            .key(upload_key(id))
            .content_length(size)
            .presigned(valid_for(UPLOAD_URL_VALID_FOR)?)
            .await
            .map_err(|_| ErrorCode::Unavailable)?;
        Ok(presigned.uri().to_owned())
    }

    async fn download(
        &self,
        _: &Relay<S>,
        space: SpaceId,
        entry: &Entry,
    ) -> Result<String, ErrorCode> {
        let presigned = self
            .s3
            .get_object()
            .bucket(&self.bucket)
            .key(frame_key(space, entry.change))
            .presigned(valid_for(DOWNLOAD_URL_VALID_FOR)?)
            .await
            .map_err(|_| ErrorCode::Unavailable)?;
        Ok(presigned.uri().to_owned())
    }
}
