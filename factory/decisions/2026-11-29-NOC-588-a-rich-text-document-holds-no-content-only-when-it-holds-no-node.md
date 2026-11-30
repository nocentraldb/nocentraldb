# 2026-11-29 · NOC-588 · A rich-text document holds no content only when it holds no node, so fromMarkdown refuses a document with only an empty paragraph

- Decided by: Carsten (2026-11-29, NOC-588, a)
- Why: it is the conservative reading of "an empty field": a document with any node may be one someone is editing, and "no node" can be widened later without breaking an app.
- Instead of: "holds no text and no node besides empty paragraphs", which would let an import into a note someone opened and cleared succeed.
- Topics: rich-text, rfc-0013, sdk-api

A document holds no node when nothing was written to it or every block was deleted.
