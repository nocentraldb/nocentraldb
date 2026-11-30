# 2026-11-29 · NOC-530 · An app brings Yjs documents into a rich-text field through Markdown only, with fromMarkdown, and the SDK takes no Yjs update as a first document

- Decided by: Carsten (2026-11-29, NOC-530, 1)
- Why: the path is decided and safe, and readRichText lets the app check the result; no foreign client ids or unchecked Yjs bytes enter the log.
- Instead of: nc.richText.fromYjs(update), re-encoded under the core's client ids (2), or accepting the Yjs update as it is (3).
- Topics: rich-text, rfc-0013, import, sdk-api

What Markdown cannot hold is lost in such an import, and mentions must be written as references. fromYjs can come later as its own RFC change, once a real document shows a loss Markdown cannot avoid and the rich-text guard is complete.
