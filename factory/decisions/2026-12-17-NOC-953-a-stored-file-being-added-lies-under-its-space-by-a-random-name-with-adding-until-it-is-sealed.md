# 2026-12-17 · NOC-953 · A stored file being added lies under its space by a random name with `.adding` until it is sealed

- Decided by: pm, 2026-12-17, NOC-953; the owner approves it with the format PR that builds it, as every format change
- Why: a file's id is the hash of its sealed parts, so it is known only once the last chunk is sealed, and `space.files.add` must not hold a file of up to 1 GiB in memory meanwhile. It seals the file at `<space id>/<16 random bytes>.adding`, both in lowercase hex, and gives it the name `<space id>/<file id>` once it is sealed. A leftover `.adding`, from a crash or an app that was killed, holds no file a write could name, so the store removes it on its next open, as it removes the `.part` of a failed download.
- Instead of: leaving the name of a file being added to each implementation.
- Topics: rfc-0022, files, format
