---
type: feature
tickets: [NOC-983]
components: [sdk-ts, sdk-rust]
---
## Problem
On a device of the account, a pairing request from `db.account.pairingRequests()` showed its kind and fingerprint but not which member asked, so an app could not name the device or agent it paired, or the one the person declined.

## Use
Each request carries the requesting member's id, the same id `members.list()` shows once the member is added and `members.remove` takes:

```ts
db.account.pairingRequests().subscribe((requests) => {
  for (const r of requests) show(r.kind, r.memberId, r.fingerprintWords);
});
```

In Rust, `IncomingPairing::member_id()` returns a `MemberId`.
