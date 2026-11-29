# 2026-11-29 · NOC-664 · A rich-text outbox entry whose client id another writer holds is dropped and reported, not re-encoded

- Decided by: Carsten, 2026-11-29 (NOC-664, question 3)
- Why: only a writer that never read the outbox, such as a tab running an SDK from before it, can hold the id. Re-encoding the entry would rewrite the ids and origins of every item in a Yjs update, which neither Yjs nor Yrs offers and no fixture checks.
- Instead of: re-encoding the entry under a newly leased client id.
- Topics: rich-text, rfc-0013, browser, client-ids
- Supersedes: 2026-11-29-NOC-655-an-outbox-entry-whose-client-id-another-writer-holds-is-dropped-and-reported-not-re-encoded.md
