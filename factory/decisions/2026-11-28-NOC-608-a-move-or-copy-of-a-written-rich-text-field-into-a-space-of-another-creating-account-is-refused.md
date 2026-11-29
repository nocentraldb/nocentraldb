# 2026-11-28 · NOC-608 · A move or copy of a written rich-text field into a space whose creating account is not the mover's is refused with richTextOtherAccount

- Decided by: Carsten (2026-11-28, NOC-608, point 4, A)
- Why: a move or copy re-creates the document there under the mover's client id, which every member there would park; refusing matches `moveRichTextBackLater`, which refuses rather than drops.
- Instead of: moving the object without the field.
- What this changes: the SDK refuses before it leases a client id or records the move, so nothing is written in either space.
- Topics: rich-text, rfc-0013, rfc-0016, moves, accounts
