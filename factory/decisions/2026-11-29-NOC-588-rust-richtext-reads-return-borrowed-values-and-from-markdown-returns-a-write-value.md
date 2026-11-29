# 2026-11-29 · NOC-588 · Rust's RichText reads return &str, &Data and &[Reference], and RichText::from_markdown returns a write Value

- Decided by: Carsten (2026-11-29, NOC-588, a)
- Why: these are the signatures built in #524 (RFC 0013 step 6); the first document is written as a field value, like any other, and the reads borrow from the read object.
- Instead of: changing the signatures before rich text ships in a release (b).
- Topics: rich-text, rfc-0013, sdk-rust, public-names

`markdown()` and `plain_text()` return `&str`, `tree()` returns `&Data`, and `mentions()` returns `&[Reference]`.
