---
type: feature
tickets: [NOC-665]
components: [sdk-rust, sdk-ts]
---
## Problem
A device or an agent learned its own member id only after an admin had added it to a space, by finding itself in `members.list()`. A sub-agent that had just opened its database, or a tool that shows which member it runs as, had no id to show until then.

## Use
The id is readable as soon as the database is open, and it is the id an admin's `members.list()` shows once it added the member. It is public: a hash of the member's two public keys.

```ts
const me = db.member;                      // 64 lowercase hex digits
(await db.invitation()).member === me;     // true
```

```rust
let me = db.member();
assert_eq!(db.invitation().await.member(), me);
```

An invitation read back with `nc.invitation(text)` has no `member` in TypeScript; Rust's `Invitation::member()` reads it from any invitation, one parsed from its text included.
