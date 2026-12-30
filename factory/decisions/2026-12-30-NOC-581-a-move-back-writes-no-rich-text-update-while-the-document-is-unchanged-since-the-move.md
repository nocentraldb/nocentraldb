# 2026-12-30 · NOC-581 · A move back writes no rich-text update while the document is unchanged since the move

- Decided by: pm, 2026-12-30, on NOC-581 (the common case the first consumer names: a note moved to the wrong space and straight back); the RFC text stands once Carsten merges it
- Why: The space moved back into folds its own document again from its log, so when each written rich-text field reads as that space read it in the causal past of the winning move (as NOC-562 does for basic values), writing nothing keeps its items and who wrote them, and a later edit there shows as a concurrent edit. The comparison covers every node, attribute, text and mark, a node TipTap does not know included; anything the SDK cannot vouch for (an operation that parks, an item id given other content, a rejected change in that past, a value Yrs does not give plainly) counts as changed, and the move stays refused.
- Instead of: comparing with the document the old space would fold back, later edits included, which would refuse the common case whenever an offline edit reached the old space after the move.
- Topics: rfc-0016, rfc-0013, moves, rich-text
