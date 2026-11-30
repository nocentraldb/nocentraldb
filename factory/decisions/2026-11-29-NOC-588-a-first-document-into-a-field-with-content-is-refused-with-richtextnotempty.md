# 2026-11-29 · NOC-588 · A first document written into a rich-text field with content is refused with richTextNotEmpty, ErrorCode::RichTextNotEmpty in Rust

- Decided by: Carsten (2026-11-29, NOC-588, a)
- Why: an app must tell this refusal from a bad value or a missing right, since replacing a document others may edit would overwrite their edits.
- Instead of: changing the name before rich text ships in a release (b).
- Topics: rich-text, rfc-0013, errors, public-names
