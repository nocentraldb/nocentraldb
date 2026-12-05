# 2026-12-03 · NOC-766 · A rich-text binding that a refused write turns read-only gives the refusal's code as the reason

- Decided by: Carsten, 2026-12-02, in NOC-766's acceptance: after a refused write, the app reads the refusal's code from the binding's status, for every code the core refuses with; the type, `ReadOnlyReason` widened to `string`, and its release as a breaking change, Carsten, 2026-12-04, on NOC-784 (decision 2026-12-04-NOC-784-readonlyreason-is-string-and-the-refusal-code-as-reason-ships-in-0-4-as-a-breaking-change.md)
- Why: the binding writes on its own, at a pause, a hide or a close, so the app has no call whose error it could catch; without the code it cannot tell a person why their text turned read-only.
- Instead of: a `refused` callback on the binding, which pm proposed as the alternative; the status already carries the read-only state and its reason, and a callback would be a second place to learn the same thing.
- What this changes: a write the core refuses with any code other than `storageFull` and `storageFailed` makes `body.status` `{ status: "readOnly", reason: <code> }`, such as `notAllowed`, `notMember` or `tooLarge`, and the binding reloads as before. A write that fails without a code keeps the reason the binding opened with. `ReadOnlyReason` is `string`, as `nc.Error`'s `code` is.
- Topics: rich-text, rfc-0013, editor-binding
