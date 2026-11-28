# 2026-11-28 · NOC-608 · space.status counts the rich-text updates parked for their author's account under the reason richTextOtherAccount

- Decided by: Carsten (2026-11-28, NOC-608, point 2, A); the name as NOC-606 proposes it, for the owner's review of its PR
- Why: the same distinction as the error's: these updates fold once the rule is lifted, unlike malformed ones.
- Instead of: counting them under an existing reason, such as malformed arguments.
- What this changes: the core's `OperationParkReason::RichTextOtherAccount`, stored as `rich_text_other_account`; `ParkReason::RichTextOtherAccount` in the Rust SDK and `parked.richTextOtherAccount` in TypeScript.
- Topics: rich-text, rfc-0013, rfc-0009, status, accounts
