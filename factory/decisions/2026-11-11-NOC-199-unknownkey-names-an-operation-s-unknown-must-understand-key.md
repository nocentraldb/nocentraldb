# 2026-11-11 · NOC-199 · `ParkReason::UnknownKey` names an operation that carries an unknown "must understand" key

- Decided by: Carsten, 2026-11-11, on NOC-199 (option A), by ticking #180, which built it
- Why: RFC 0002's step 7 lists the case, but no RFC named a reason for it. `UnknownKey` matches the core's own name and stands next to RFC 0004's `UnknownOperation`, `UnknownArgument` and `MalformedArguments`. Recorded as a decision file by NOC-709; RFC 0009, "The Rust SDK", carries it.
- Instead of: counting it under `UnknownArgument` (option B), which names a key of the operation's arguments, not of the operation, so an app could not tell the two apart
- Topics: public-names, sdk-rust, rfc-0009
