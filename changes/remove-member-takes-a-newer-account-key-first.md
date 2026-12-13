---
type: feature
tickets: [NOC-938]
components: [core, sdk-rust, sdk-ts]
---
## Problem
When another device of the account had already renewed the account key, `db.account.removeMember(memberId, { recover })` on a device that had not taken the newer key yet failed with `invalidValue`, the same code as a wrong recovery code. An app could not tell the two apart, and could only ask the user.

## Use
Nothing to change: the call now takes the newer account key itself, from the account space it holds or after the next sync, and removes the member on top of it. Only when it cannot take the key in time does it fail, with the new code `accountKeyNotTaken` (`ErrorCode::AccountKeyNotTaken` in Rust); the app retries on its own after the next sync, without asking the user:

```ts
try {
  await db.account.removeMember(lost, { recover: words });
} catch (error) {
  if (error instanceof nc.Error && error.code === "accountKeyNotTaken") {
    // retry silently after the next sync
  } else throw error;
}
```

Words that are not a recovery code still fail with `invalidValue`.
