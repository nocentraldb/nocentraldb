# 2026-12-14 · NOC-852 · A part's `n` in a `file-upload` answer counts the sealed file's parts from 0

- Decided by: pm, 2026-12-14, NOC-852, filling a gap in RFC 0007 and RFC 0022 under the owner's decisions of RFC 0022 (NOC-790)
- Why: the answer's `{n, url}` named no base. RFC 0022's format numbers the parts from 0 ("part j = bytes 8,388,608 × j"), so `n` is that index; on AWS the relay maps it to S3's `PartNumber`, n + 1, inside the relay.
- Instead of: counting from 1, as S3 counts.
- Topics: rfc-0007, rfc-0022, files, relay, format
