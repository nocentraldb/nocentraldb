# 2026-12-14 · NOC-852 · Another member's `file-upload` for an upload already begun is refused with `not_allowed`

- Decided by: pm, 2026-12-14, NOC-852, filling a gap in RFC 0007 and RFC 0022 under the owner's decisions of RFC 0022 (NOC-790)
- Why: RFC 0022 refuses a call by another member for an upload already begun without naming the error. `not_allowed` already means that the member may not do what it asks; no new code is needed.
- Instead of: a new error code, `file_busy`.
- Topics: rfc-0007, rfc-0022, files, relay
