# 2026-12-05 · NOC-793 · Four statements of RFC 0013 "A member of another account" that no decision stated are decided as written

- Decided by: Carsten, 2026-12-05, on NOC-793 (option 1, "Option 1", https://linear.app/nocentraldb/issue/NOC-793#comment-42f2f5aa)
- Why: the design review of #641 (NOC-766) found four statements in RFC 0013, "A member of another account", that describe what the shipped SDK does and that no decision states. They follow from the decided read-only status of such a member's binding and from a rule that is temporary, and they are decided as RFC 0013 states them:
  1. "`ncEditor` makes the editor read-only.";
  2. the binding opens "with `writable` false" for a member of another account than the space's creating account;
  3. after a write refused with `richTextOtherAccount`, "the SDK reloads the `Y.Doc` from the core's state";
  4. "Once the rule is lifted, the SDK writes again".
- Instead of: deciding them except named points, each named point getting its own ticket (option 2).
- Topics: rich-text, rfc-0013, editor-binding, accounts
