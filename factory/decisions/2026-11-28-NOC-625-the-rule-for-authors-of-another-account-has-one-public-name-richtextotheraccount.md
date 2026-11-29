# 2026-11-28 · NOC-625 · The rule for authors of another account has one public name, richTextOtherAccount, for its error code, its park reason and its read-only reason

- Decided by: Carsten (2026-11-28, NOC-625, A)
- Why: it is one temporary rule, so an app matches one string in its error handler, its status view and its editor.
- Instead of: a name of its own for each, such as `otherAccount` for the read-only reason.
- What this changes: `richTextOtherAccount` and `ErrorCode::RichTextOtherAccount`; `parked.richTextOtherAccount` and `ParkReason::RichTextOtherAccount`; `{ status: "readOnly", reason: "richTextOtherAccount" }`, while a reader keeps `{ status: "readOnly" }`.
- Topics: rich-text, rfc-0013, rfc-0009, naming, accounts
