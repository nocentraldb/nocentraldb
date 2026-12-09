# 2026-11-30 · NOC-614, NOC-695 · An anchored edit does not edit inside a tag: one that changes what a tag holds is refused with `editNotSupported`, and the agent quotes around it

- Decided by: Carsten (2026-11-30, NOC-614, Q1 A)
- Why: RFC 0013 shows parts outside the vocabulary as HTML tags so that an agent can quote around them, and the core keeps a tag only as a whole, byte for byte. Editing inside a tag whose opening and closing stay byte for byte, which matters most for comment marks over text, must be supported, but later (NOC-696).
- Instead of: editing inside a tag now, when its opening and closing stay byte for byte and its attributes stay untouched (B).
- Topics: rich-text, rfc-0013, agents
