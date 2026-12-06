# 2026-11-30 · NOC-614, NOC-695 · A mention or hard break that an anchored edit writes in the middle of a run of text splits the run only when the side rewritten lies inside the quote, and is refused with `editNotSupported` otherwise

- Decided by: Carsten (2026-11-30, NOC-614, Q3 B)
- Why: a node in the middle of a Yjs text splits it, and the characters on one side of the node are deleted and written anew. Splitting only when that side lies inside the quote never writes outside what the agent quoted, as GENESIS asks never to overwrite more than you change, and makes the common case work: `Ask about` → `Ask @x about` rewrites only `Ask `. A person's concurrent keystrokes on the rewritten side may land on the other side of the node, and a concurrent deletion there is undone; RFC 0013's "What it does not do" says so. It supersedes the NOC-462 decision's refusal of a node that would split a text.
- Instead of: splitting always and rewriting the shorter side (A), which can rewrite text the agent did not quote; refusing every node in the middle of a run of text (C).
- Topics: rich-text, rfc-0013, agents, yjs
- Supersedes: 2026-11-27-NOC-462-an-anchored-edit-reads-back-only-the-blocks-its-quote-touches-and-is-refused-when-they-do-not-read-back-as-the-document.md
