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
  } else if (error instanceof nc.Error && error.code === "removalOverdue") {
    // tell the user: the member is not removed yet
  } else throw error;
}
```

The silent retries have an end: once 2 minutes have passed since the open database first refused the member with `accountKeyNotTaken`, the call fails with `removalOverdue` (`ErrorCode::RemovalOverdue`), and the app tells the user plainly that the member is not removed yet. On a device whose own record the account space marks removed, which never gets a newer key, the call fails at once with `notAllowed`. A refused call removes no one and writes no statement of its own; a newer key it took stays, as sync would take it.

Words that are not a recovery code still fail with `invalidValue`.
