# 2026-11-28 · NOC-608 · The binding of a member of another account than the space's creating account is read-only with the reason richTextOtherAccount

- Decided by: Carsten (2026-11-28, NOC-608, point 3, A); the name as NOC-606 proposes it, for the owner's review of its PR
- Why: an app can say why the field is read-only, as distinct from a reader, and point to the rule rather than to a role.
- Instead of: a plain `"readOnly"`, as for a reader.
- What this changes: `body.status` is `{ status: "readOnly", reason: "richTextOtherAccount" }` from the start and after a write refused with that code; a reader's binding stays `{ status: "readOnly" }`; the bridge answers `richText.open` with `readOnly: "richTextOtherAccount"`.
- Topics: rich-text, rfc-0013, editor-binding, accounts
