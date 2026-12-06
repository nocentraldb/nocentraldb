# 2026-12-06 · NOC-815 · `space.compare` refuses a version of another space, or a text that is no version, with `invalidValue`

- Decided by: Carsten, 2026-12-06, NOC-815 Q4 C
- Why: `invalidValue` is the code the SDK already uses for a malformed argument, and such a version is a bug in the app, not a state of the copy.
- Instead of: answering `"unknown"` for these too, which hides the bug; a new error code.
- Topics: rfc-0009, sdk-api, errors
