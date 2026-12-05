# 2026-12-05 · NOC-790 · A stored file may be up to 1 GiB and travels in resumable 8 MiB parts, its id a hash over the parts' hashes

- Decided by: Carsten, 2026-12-05, NOC-790 (option 1, comment 859616e3)
- Why: Scans, recordings and videos exceed 100 MiB; at most 129 parts of 8 MiB, the file id SHA-256 over the parts' SHA-256 hashes so the relay can check it from S3's part checksums, an upload resuming with the parts still missing, a download with a range request from the first chunk that did not verify, and an unfinished upload dropped after 7 days.
- Instead of: Up to 100 MiB in one upload, the id the SHA-256 of the whole sealed file.
- Topics: rfc-0022, files, relay, format, aws
