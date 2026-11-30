# 2026-11-30 · NOC-684 · members.list() gives a sub-agent's parent, the member id of the agent that signed its certificate, as MemberInfo.parent and parent?

- Decided by: Carsten, 2026-11-30, on NOC-684 (Option A)
- Why: the sub-agent's certificate already holds its parent's member id (key 4), so both SDKs read it from there and stay alike: Rust's `MemberInfo.parent: Option<MemberId>` and TypeScript's `parent?: string` in `members.list()`, `None` or absent for devices and agents. `MemberInfo` is `#[non_exhaustive]`, so the field breaks no app.
- Instead of: the field in Rust only, with TypeScript following when asked; no field, with the app keeping the link in its own records.
- Topics: rfc-0009, members, public-names, sdk-rust, sdk-ts
