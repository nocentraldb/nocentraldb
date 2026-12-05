# 2026-12-05 · NOC-790 · The relay checks an upload from S3's per-part SHA-256 checksums without reading the bytes

- Decided by: Carsten, 2026-12-05, NOC-790 (option 1, comment 859616e3)
- Why: S3 refuses a part whose bytes do not match the checksum its presigned URL fixes, and the relay computes the file id from the checksums at commit; reading 1 GiB in Lambda would take minutes.
- Instead of: The relay reading and hashing every upload; no check, leaving members to find a damaged file.
- Topics: rfc-0022, files, relay, aws
