# 2026-12-05 · NOC-790 · A move or copy carries a stored file by a relay-side copy under the same id and key

- Decided by: Carsten, 2026-12-05, NOC-790 (option 1, comments 859616e3 and a8598c1f)
- Why: The app neither downloads nor uploads a file of up to 1 GiB, and the moving member need not hold it; file-copy needs a member of the old space and a writer of the new one and counts against the new space's quota. The relay then sees that the two spaces hold the same file. A personal reference is sealed again under the new space's person key. A move back of a written file field is refused until NOC-581, as for rich text, and once NOC-581 lifts that it needs no copy, since the old store already holds the file.
- Instead of: Sealing the file again under a new key and uploading it, downloading it first where it is not local.
- Topics: rfc-0022, files, move, rfc-0016
