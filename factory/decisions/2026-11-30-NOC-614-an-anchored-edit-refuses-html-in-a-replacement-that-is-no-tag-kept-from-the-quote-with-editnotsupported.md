# 2026-11-30 · NOC-614, NOC-695 · An anchored edit refuses HTML in a replacement that is no tag kept from the quote with `editNotSupported`

- Decided by: Carsten (2026-11-30, NOC-614, Q2 A)
- Why: a tag the replacement writes anew would need its attribute types guessed, and a name outside the field's vocabulary would create parts the app does not declare. Writing such a tag as a node or mark of the field's vocabulary, limited to declared names, may come later.
- Instead of: writing the tag as the node or mark it names (B); writing it as literal text (C).
- Topics: rich-text, rfc-0013, agents
