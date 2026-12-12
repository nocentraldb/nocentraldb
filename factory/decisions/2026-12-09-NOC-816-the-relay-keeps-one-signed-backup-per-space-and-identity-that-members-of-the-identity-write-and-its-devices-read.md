# 2026-12-09 · NOC-816 · The relay keeps one signed backup per space and identity, which current members of that identity write and delete and a device certificate of the identity reads

- Decided by: Carsten, 2026-12-09, NOC-816 Q4 ("Dann stimme ich allen Empfehlungen zu.")
- Why: as recommended on NOC-816: one record per space and identity, holding the generation ids and the sealed keys, signed by the writer's member key. Only a current member of the space whose certificate names that identity writes or deletes it; the relay deletes it too once no member of that identity is current in the space; only a connection that shows a valid device certificate for the identity reads it, as follow-mailbox does in RFC 0019. It is kept only for spaces the relay holds; on AWS in a table `backups`, partitioned by identity with the space id as sort key.
- Instead of: an unsigned backup, which the relay could not check; one item per head, more items for nothing gained.
- Topics: rfc-0010, rfc-0007, relay, aws, recovery
