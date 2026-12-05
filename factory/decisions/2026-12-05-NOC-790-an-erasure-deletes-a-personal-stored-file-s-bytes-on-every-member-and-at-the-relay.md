# 2026-12-05 · NOC-790 · An erasure deletes a personal stored file's bytes on every member and at the relay

- Decided by: Carsten, 2026-12-05, NOC-790 (option 1, comment 859616e3)
- Why: The shred already makes the file unreadable; deleting the bytes frees the storage, at the cost that the relay learns which files belonged to the erased person, though not who it is.
- Instead of: Leaving the files in place as unreadable ciphertext.
- Topics: rfc-0022, files, erasure, privacy
