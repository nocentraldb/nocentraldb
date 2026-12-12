# 2026-12-07 · NOC-850 · A `file-upload` answer carries as many part URLs as fit into one message, and the member asks again for the rest

- Decided by: pm, 2026-12-07, NOC-850, under the owner's decisions of RFC 0022 (NOC-790) and NOC-849
- Why: a presigned S3 URL from the relay's function carries its session token and runs to more than a kilobyte, while RFC 0007 caps every message at 23 KiB before base64, so the 129 URLs of a file of 1 GiB never fit into one answer. The answer keeps RFC 0022's shape and carries as many URLs as fit; the member uploads those parts and calls `file-upload` again for the rest, through the path that already resumes an upload. No new message and no new field.
- Instead of: a new message or field that pages the URLs; URLs that travel outside the WebSocket.
- Topics: rfc-0007, rfc-0022, files, relay
