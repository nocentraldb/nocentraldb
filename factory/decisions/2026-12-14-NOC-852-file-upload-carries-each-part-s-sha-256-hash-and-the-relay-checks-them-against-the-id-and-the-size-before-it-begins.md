# 2026-12-14 · NOC-852 · `file-upload` carries each part's SHA-256 hash, and the relay checks them against the id and the size before it begins

- Decided by: pm, 2026-12-14, NOC-852, filling a gap in RFC 0007 and RFC 0022 under the owner's decisions of RFC 0022 (NOC-790)
- Why: RFC 0022 has each part URL fix the part's SHA-256 checksum, "the hash the member computed", and on AWS the presigned `UploadPart` URL signs `x-amz-checksum-sha256` with its value, but `file-upload` carried no field that gives the relay those hashes. The request gains key 6, `hashes`, an array of each part's 32-byte SHA-256 hash, part 0 first, on every call. The relay refuses with `file_mismatch`, before it begins anything, hashes whose number is not the size's number of parts or that do not hash to the id.
- Instead of: part URLs that sign only the size and the checksum algorithm, not the hash, so that S3 checks each part against whatever hash the member sends and a wrong part is found only at `file-commit`.
- Topics: rfc-0007, rfc-0022, files, relay, format
