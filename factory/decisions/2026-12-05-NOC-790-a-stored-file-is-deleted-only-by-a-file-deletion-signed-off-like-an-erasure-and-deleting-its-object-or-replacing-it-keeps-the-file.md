# 2026-12-05 · NOC-790 · A stored file is deleted only by a file deletion signed off like an erasure, and deleting its object or replacing it keeps the file

- Decided by: Carsten, 2026-12-05, NOC-790 (option 1, comment 859616e3)
- Why: A deleted object can be restored and an old value or a lost conflict may still be wanted, so a file outlives its value; deleting a file cannot be undone, so a writer performs it and a second account signs it off by the shred's rules, provisional for 7 days in a space with one account. It need not ship in the first release of files.
- Instead of: Deletion by any writer alone; by any admin alone; no file deletion until compaction or the space's deletion.
- Topics: rfc-0022, files, deletion, erasure
