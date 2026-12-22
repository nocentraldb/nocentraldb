# 2026-12-22 · NOC-954 · A move copies its stored files first, and a failed copy writes no move

- Decided by: pm, 2026-12-22, NOC-954
- Why: RFC 0022, "Moving and copying an object", has the SDK ask `file-copy` for each stored file before it writes the move. pm settled what it left open:
  1. The move's own checks (role, stopped space, the objects, a move back) come before any copy. A copy the relay refuses, a relay out of reach, a connection that ends while the move waits, or a copy that keeps failing on the way leaves the move unwritten, and `space.move` fails: `file_quota` as `fileQuota`, `not_member`, `removed_member` and `not_allowed` as `notAllowed`, no relay as `unavailable`. `ErrorCode::FileQuota` is new in Rust, owner-confirmed under NOC-1013; RFC 0009 already lists `fileQuota`.
  2. A file whose upload is open in the old space goes up first, with the push's logic, and is copied then. One whose upload the relay refused ends the move at once with that refusal (`fileQuota`, `notAllowed`, `fileTooLarge`), and one the upload gave up on as `unavailable`.
  3. A copy that fails on the way waits as an upload does, at least the `retry_after` the relay asked for, is asked again within the call a bounded number of times, and is then `unavailable`. A code a copy asked again would meet again (`file_missing`, `unknown_request`, and `unknown_space` once the new space's genesis is at the relay) ends it at once as `unavailable`. Copies made before a failure stay: the relay answers a copy its store holds already without counting it twice, so the next move asks for it again harmlessly.
  4. A device that holds the file whole keeps a copy of its own of the sealed bytes in the new space's store, natively with `std::fs::copy` (a reflink where the file system has one), recorded committed through the same atomic path as an add; no hard link, and the old space's copy stays. A device that does not hold it reads it `remote` in the new space; under `FilePolicy::All` the next pass loads it.
  5. A move back keeps its refusal (`notAllowed`, NOC-581), checked before any copy.
  6. The copies go one after another, not in parallel: the session waits for one answer at a time, and a copy is one round trip with no bytes.
  7. A file set on a moved object while the copies run is copied once more before the move is written; set again, the move gives up as `unavailable`.
- Instead of: a second change in the new space that waits for the copy; a hard link between the two stores; copies in parallel.
- Topics: rfc-0022, rfc-0016, rfc-0009, files
