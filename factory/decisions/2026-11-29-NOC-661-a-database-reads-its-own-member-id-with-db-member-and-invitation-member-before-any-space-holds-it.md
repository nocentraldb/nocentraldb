# 2026-11-29 · NOC-661, NOC-665 · A database reads its own member id with `db.member` and `invitation.member` before any space holds it

- Decided by: Carsten, 2026-11-29, on NOC-661, through pm
- Why: a sub-agent or a tool that shows which member it runs as needs its id between opening its database and being added; "who am I" is a question about the database, and the invitation an admin is handed holds the id anyway.
- Instead of: only `Invitation::member()` / `invitation.member` (A), which a later command that only opens the database cannot reach without storing the id itself; or only `Db::member()` / `db.member` (B), which leaves the invitation without the id RFC 0009 says it holds.
- What this changes: Rust has `Db::member() -> MemberId` and `Invitation::member() -> MemberId`, the latter for any invitation, one parsed from its text included. TypeScript has `db.member: string`, read at open, and `invitation.member?: string`, set on `db.invitation()` and unset on one read with `nc.invitation(text)`, as `fingerprint` is. Both are the id `members.list()` shows once an admin added the member. The id is public: a hash of the member's two public keys.
- Topics: sdk, members, invitation, sub-agents, rfc-0009
