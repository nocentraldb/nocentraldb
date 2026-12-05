# 2026-12-05 · NOC-804 · An inline file's value is `InlineFile` in Rust and `{ bytes: Uint8Array, name?, type }` in TypeScript

- Decided by: Carsten, 2026-12-05, NOC-804 option 1
- Why: RFC 0022 names SDK types only for stored files; these follow the SDKs' existing value types (`Reference`, `Date`, `Timestamp`) and RFC 0022's `{ bytes, name, type }`. In Rust a `#[non_exhaustive]` struct `InlineFile` holds the bytes, an optional name and the media type, is written with `Value::from`, read with `get::<InlineFile>`, gives `size()`, and `InlineFile::new` refuses more than 256 KiB. In TypeScript the bytes are a `Uint8Array`, `type` defaults to `"application/octet-stream"`, and `name` reads `undefined` when unset.
- Instead of: another Rust type name, or a `Blob` in TypeScript.
- Topics: rfc-0009, files, sdk-api
