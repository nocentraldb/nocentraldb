# 2026-11-28 · NOC-608 · A rich-text write by a member of another account than the space's creating account is refused with richTextOtherAccount, not notAllowed

- Decided by: Carsten (2026-11-28, NOC-608, point 1, A); the name as NOC-606 proposes it, for the owner's review of its PR
- Why: an app can tell a temporary rule, which only the dependency update lifts, from a missing role, which an admin can change; the cause and the fix differ.
- Instead of: `notAllowed`, the code for a role without the right.
- What this changes: `ErrorCode::RichTextOtherAccount` in Rust and `richTextOtherAccount` in TypeScript, for the binding's writes, `nc.richText.edit`, `nc.richText.fromMarkdown`, `RichTextEdit` and `RichText::from_markdown`; a write that touches no rich-text field is not refused.
- Topics: rich-text, rfc-0013, rfc-0009, errors, accounts
