# 2026-11-29 · NOC-664 · db.durability reports the outbox edits a tab dropped as droppedEdits, with the reasons clientIdTaken, refused and unreadable

- Decided by: Carsten, 2026-11-29 (NOC-664, question 2)
- Why: a dropped edit is something this user loses, which is what `db.durability` answers. Each entry `{ space, collection, id, field, reason, code }` names where the edit was and why it was dropped, never its text. `code` is set only for `refused`.
- Instead of: an event or a report of its own for one list.
- Topics: rich-text, rfc-0013, rfc-0006, rfc-0009, sdk-ts, public-names
