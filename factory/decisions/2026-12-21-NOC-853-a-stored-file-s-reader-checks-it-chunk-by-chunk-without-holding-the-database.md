# 2026-12-21 · NOC-853 · A stored file's reader checks it chunk by chunk without holding the database

- Decided by: pm, 2026-12-21, NOC-853, for A2b
- Why: `space.files().reader` read a local file whole into memory and checked it while it held the database's lock, so a file of 1 GiB held the lock and its whole plaintext at once; pm set reading without the lock as part of A2b. The reader now takes the lock only to read the next sealed chunk from the store and checks and decrypts each chunk outside it (RFC 0022, "The sealed file": each chunk carries its own tag). It checks the first chunk before it is returned, so a file damaged there still fails `reader` with `fileDamaged`; a later chunk that does not open fails the read with `std::io::ErrorKind::InvalidData`, after the chunks before it were read. `save` of a local file reads through it.
- Instead of: checking the whole file before the first byte, which needs the whole plaintext in memory or a second pass over the file; or reading under the lock chunk by chunk, which holds every other call of the database for the length of the read.
- Topics: rfc-0009, rfc-0022, files
