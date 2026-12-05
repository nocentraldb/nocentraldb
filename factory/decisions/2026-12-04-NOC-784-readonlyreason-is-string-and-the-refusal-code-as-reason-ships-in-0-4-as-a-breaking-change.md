# 2026-12-04 · NOC-784 · ReadOnlyReason is string, and the refusal's code as the read-only reason ships in 0.4 as a breaking change

- Decided by: Carsten, 2026-12-04, on NOC-784 (comment 4701aae8: "Q1 (A). Q2 ja."), agreeing with pm's recommendation
- Why: `string` matches `nc.Error`'s `code`, so a new code in the core needs no change to the SDK's types.
- Instead of: B, a closed union of the refusal codes kept in step with the Rust `ErrorCode`, which gives apps exhaustive checks but makes each new code a type change.
- What this changes: `ReadOnlyReason`, the type of `reason` in `{ status: "readOnly", reason }`, widens from `"richTextOtherAccount"` to `string`. The change ships in 0.4 as a breaking change: its change fragment is of type `breaking`, with a Migration section that tells apps to compare `reason` with `"richTextOtherAccount"` rather than read any reason as another account (NOC-766, #641).
- Topics: rich-text, rfc-0013, editor-binding, sdk-api
