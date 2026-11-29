# 2026-11-28 · NOC-567 · An agent's `{ after: quote, insert }` adds its blocks after the top-level block that holds the quote's end

- Decided by: Carsten (2026-11-27, NOC-567, A)
- Why: an agent reads Markdown, where the top-level block is what it sees as one unit, so "after" lands where it expects, and the edit never writes into a nested block the agent did not quote; as #518 built it. A quote that ends in a list item adds its blocks after the whole list; to add an item, the agent replaces the last item with itself and the new one. RFC 0013 states it in "An agent: anchored edits".
- Instead of: after the innermost block that holds the quote's end (B), which puts blocks inside a list item whenever the quote touches its text; or after the quote's end, splitting its block (C), which `replace` already does more clearly.
- Topics: rich-text, rfc-0013, agents
