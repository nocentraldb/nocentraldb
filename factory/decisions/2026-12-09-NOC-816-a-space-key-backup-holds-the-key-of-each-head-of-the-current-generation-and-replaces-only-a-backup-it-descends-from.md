# 2026-12-09 · NOC-816 · A space-key backup holds the key of each head of the current generation, and the relay replaces a backup only with one that descends from it

- Decided by: Carsten, 2026-12-09, NOC-816 Q3 ("Dann stimme ich allen Empfehlungen zu.")
- Why: as recommended on NOC-816: the key chain opens every earlier generation, so past changes stay readable from the current key; a device of the account that learns a newer generation writes the backup again, and the relay takes it only if its generations descend from the stored one's, the same rule as for person-key records.
- Instead of: every generation, which grows with each rotation; only the generation at opt-in, which goes stale at the first removal.
- Topics: rfc-0010, rfc-0007, keys, recovery
