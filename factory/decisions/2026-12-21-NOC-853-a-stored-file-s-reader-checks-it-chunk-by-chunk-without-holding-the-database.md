# 2026-12-21 · NOC-853 · A stored file's reader checks it chunk by chunk without holding the database

- Decided by: pm, 2026-12-21, NOC-853, for A2b
- Why: pm set reading a stored file without holding the database as part of A2b. `space.files().reader` reads the file chunk by chunk, checks each chunk before it hands out its bytes, and holds the database only to read each chunk from the store. It checks the first chunk before it is returned, so a file damaged there fails `reader` with `fileDamaged`; a later chunk that does not open fails the read with `std::io::ErrorKind::InvalidData`. `save` of a local file reads through it.
- Instead of: checking the whole file before the first byte; or reading under the database's lock chunk by chunk.
- Topics: rfc-0009, rfc-0022, files
