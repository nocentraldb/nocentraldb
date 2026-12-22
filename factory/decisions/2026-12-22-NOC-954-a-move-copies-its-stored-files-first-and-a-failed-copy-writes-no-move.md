# 2026-12-22 · NOC-954 · A move copies its stored files first, and a failed copy writes no move

- Decided by: pm, 2026-12-22, NOC-954
- Why: RFC 0022, "Moving and copying an object", has the SDK ask `file-copy` for each stored file before it writes the move. pm settled what it left open:
  1. A copy the relay refuses, a relay out of reach, or a copy that keeps failing on the way leaves the move unwritten, and `space.move` fails with the codes that exist: `file_quota` as `fileQuota`, `not_member`, `removed_member` and `not_allowed` as `notAllowed`, no relay as `unavailable`. No new public name.
  2. A file whose upload is open in the old space goes up first, with the push's logic, and is copied then.
  3. A copy that fails on the way is asked again within the call, a bounded number of times, and is then `unavailable`. Copies made before a failure stay: the relay answers a copy its store holds already without counting it twice, so the next move asks for it again harmlessly.
  4. A device that holds the file whole keeps a copy of its own of the sealed bytes in the new space's store, natively with `std::fs::copy` (a reflink where the file system has one), recorded committed through the same atomic path as an add; no hard link, and the old space's copy stays. A device that does not hold it reads it `remote` in the new space; under `FilePolicy::All` the next pass loads it.
  5. A move back keeps its refusal (`notAllowed`, NOC-581).
- Instead of: a second change in the new space that waits for the copy; a hard link between the two stores.
- Topics: rfc-0022, rfc-0016, rfc-0009, files
