# 2026-11-29 · NOC-646 · The view keeps a rich-text field's decoded state and its Yrs document between folds, and writes the state's bytes when the transaction ends

- Decided by: Carsten (2026-11-29, NOC-646, A)
- Why: each fold decoded and encoded the field's whole state, one record per operation (1.2 MB at 10,000 operations against 133 KB for the document), so the cost per change grew with the document. Keeping the state needs no change to the state's format or to what is canonical (NOC-540), and the bytes written are the same.
- Instead of: moving the per-operation records out of the state into rows of their own (B), an on-disk format change with a migration and a change to RFC 0013 on what is canonical, which stays open until a measurement after A shows growth that matters; or leaving it (C).
- What this changes: a receive keeps up to two rich-text fields in memory between folds (NOC-653), each about 3.2 MB at 10,000 operations and 32 MB at 100,000. It drops them when its transaction rolls back, when the person keys change, when a rebuild steps, and before a receive whenever the database changed since the last receive committed. A rebuild, a migration and a refold at open fold as before.
- Topics: rich-text, rfc-0013, performance, view
- Follow-up: the owner's idea of merging a field's run of changes into one document for a new device is the rich-text case of compaction; it moves to the compaction RFC (NOC-546), as the proposed answer to the rich-text-state choice of NOC-634.
