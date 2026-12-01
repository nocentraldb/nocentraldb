# 2026-11-28 · NOC-569 · An edge's id hashes the collection's name as UTF-8 and each end's 32 bytes with nothing between them

- Decided by: coding agent, carrying out RFC 0018's "Unique per pair" as pm confirmed (NOC-569)
- Why: The account space's record ids concatenate their parts the same way, and the ends have a fixed length at the end, so the name needs no length or separator.
- Instead of: A length prefix or a separator after the collection's name, which RFC 0010's record ids do not use.
- Topics: rfc-0018, edges, ids, format, rfc-0005

`crates/nocentraldb/src/edge.rs` derives it: SHA-256 of `nocentraldb/edge`, the collection's name, then each end's space id and object id in the order of `edge` in the lock, cut to 16 bytes.
