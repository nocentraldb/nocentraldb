---
type: feature
tickets: [NOC-586, NOC-682]
components: [core, sdk-rust, sdk-ts]
---
## Problem
After `nc.open`, an app could not tell whether this device created the account or joined it by pairing or recovery. An app that seeds its first data, such as its own spaces and default records, had to guess from whether the device still held an unconfirmed recovery code, and a paired device risked seeding a second time.

## Use
Read `db.account.origin`, or `db.account().origin()` in Rust: `"created"` where the device drew the account, `"paired"` after a pairing (a linked database included), `"recovered"` after `recover`, and `null` while the database waits to be paired.

```ts
const db = await nc.open({ model, lock, relay });
if (db.account.origin === "created") {
  await seed(db); // only the device that created the account seeds
}
```

A database from before this release works its origin out once, at its first open, from what its copy shows: `"paired"` if it kept the pairing's `joined` row or another device created its account space, `"created"` otherwise. A device recovered before this release cannot be told apart and reads `"created"` or `"paired"`.
