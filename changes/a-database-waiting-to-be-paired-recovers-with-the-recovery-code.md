---
type: feature
tickets: [NOC-710]
components: [sdk-rust, sdk-ts]
---
## Problem

A database opened with `pairing: "request"` refused a recovery code with `invalidValue`, so a person with no device of the account at hand could only recover under a second database name, and the waiting database stayed in storage for good.

## Use

Open the same name again with the recovery code. The SDK drops the member key it drew for the pairing, recovers the account onto that database, and `db.account.origin` reads `"recovered"`:

```ts
const waiting = await nc.open({ model, lock, name: "default", pairing: "request" });
// The person has no paired device at hand and types the recovery code.
await waiting.close();
const db = await nc.open({ model, lock, name: "default", recover: words });
db.account.origin; // "recovered"
```

In Rust, `OpenOptions::recover(words)` does the same on a database opened with `pairing()`. A pairing answer that arrives later for the dropped member key fails with `invalidCertificate`. A database that holds an account still refuses the code, and so does a waiting database that a device of the account already added to spaces.
