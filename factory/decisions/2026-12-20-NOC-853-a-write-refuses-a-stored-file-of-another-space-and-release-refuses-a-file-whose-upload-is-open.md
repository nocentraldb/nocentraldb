# 2026-12-20 · NOC-853 · A write refuses a stored file of another space, and release refuses a file whose upload is open

- Decided by: pm, 2026-12-20, NOC-853, on #803
- Why: A stored file lies in the store of one space, under its id (RFC 0022, "At the relay"). A write that sets a file of another space's store into an object would leave a reference whose file that space's store never holds, and every other member would wait for it in vain: the write fails with `invalidValue`, and the app moves the object, which copies the file (RFC 0022, "Moving and copying an object"; NOC-954), or adds the file again in that space. `space.files.release` of a file whose upload is still open would delete its only copy before the relay holds it: it fails with `notAllowed`. Neither needs a code of its own, and nothing is lost without a word.
- Instead of: copying the file at the relay on such a write, which belongs to the move (NOC-954); or a new error code for each case.
- Topics: rfc-0022, rfc-0009, files
