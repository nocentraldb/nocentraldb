# 2026-12-01 · NOC-748 · RFC 0009 keeps storageFailed for a write a crashed owning tab never answered, until NOC-357 is built

- Decided by: Carsten, 2026-12-01, on NOC-748 (option 1, https://linear.app/nocentraldb/issue/NOC-748#comment-282d4d2b)
- Why: the shipped TypeScript SDK still has an owning tab (`packages/sdk/src/tabs.ts`), because NOC-357 is not built yet. NOC-357 superseded the NOC-177 decision this rests on and put no rule in its place. So until NOC-357 is built, RFC 0009 keeps its sentence: in a browser tab, a write that the owning tab took and never answered, because its tab ended without giving the database up, as when it crashed, fails with `storageFailed`; the message says the write may or may not have run, and the SDK does not send it again, which could apply it twice; the app reads and decides. A new error code for that case, such as `ownerClosed`, was not taken. The NOC-357 build removes or replaces the sentence.
- Instead of: dropping the sentence now, which would leave RFC 0009 silent on a case the shipped SDK has (option 2).
- Topics: rfc-0009, browser, tabs, errors, sdk-ts
