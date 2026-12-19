---
type: breaking
tickets: [NOC-852]
components: [relay]
---
## Problem
The relay on AWS had no file store: it answered every request of stored files with `malformed`, so only the self-hosted relay kept files too large for a change.

## Use
The relay on AWS keeps a file store for each space, as the self-hosted relay does (RFC 0022, "At the relay"). A member uploads a sealed file straight into S3, part by part, through presigned URLs that take only the bytes of the part it announced; it resumes after a dropped connection, commits the file, and any member of the space downloads it whole or by range for 5 minutes per URL. The relay never reads the bytes. It counts each identity's stored bytes against the limit of its admission, or else the operator's limit, and refuses new files above it with `file_quota`. The construct's optional setting `fileBytes` sets that limit as `NCDB_FILE_BYTES`; without it and without a limit in the admissions there is none. Deploy the construct with the files table first.

## Migration
`ncdb_relay::conformance`'s rules of the file stores take a backend that implements `FileBackend`, which puts a part's bytes as the part's URL would. A backend that serves its own part URLs implements it with `put_through_token`:

```rust
impl FileBackend for MyBackend {
    fn put_part(&self, store: &MyStore, space: SpaceId, id: FileId, n: u64, bytes: Vec<u8>) {
        put_through_token(store, space, id, n, bytes);
    }
}
```
