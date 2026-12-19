# 2026-12-17 · NOC-953 · A stored file's bytes stay ciphertext on the member's disk, while its database holds the file key of every non-personal reference

- Decided by: pm, 2026-12-17, NOC-953, in the design review of the format PR; the owner approves it with that PR, as every format change
- Why: RFC 0022 said that a file a member releases or deletes is ciphertext wherever a copy of the disk survives, without its limit. The member keeps a stored file's bytes sealed, so they stay ciphertext. Its database file holds the reference of every stored file it references, and with it the file key, as it holds that field's other values, for a field that is not personal. A personal file's reference is kept only while its person key is held, and a copy of the disk made before the person's shred keeps what it held, as it keeps every personal field. RFC 0022 now states this plainly, as GENESIS principle 4 asks.
- Instead of: leaving the sentence without its limit.
- Topics: rfc-0022, files, format, privacy
