# 2026-12-17 · NOC-852 · The AWS `uploads` table also holds each stored file's upload, under its space id and file id

- Decided by: pm, 2026-12-17, NOC-852; the owner approves it with #777
- Why: RFC 0007, "How stored files go to S3", records a stored file's upload as an item in `uploads`, but the table's row named only the uploads of large changes. A stored file's upload is keyed by its space id and file id, 48 bytes, which no 16-byte upload id of a large change can be, so the two kinds of item never meet. It holds the space id, the member id, the size, each part's SHA-256 hash in order, when it began, the S3 multipart upload's id, and `ttl`, 7 days after it began. A takeover of the upload replaces the multipart upload's id.
- Instead of: a table of its own for stored files' uploads, which the deployment would have to create and grant as well.
- Topics: rfc-0007, files, relay, aws, format
