---
type: feature
tickets: [NOC-862]
components: [sdk-rust, sdk-ts]
---
## Problem
An app had no way to prove to its own backend, or to anyone else, that it acts for a NoCentralDB account.

## Use
A device of the account signs bytes the app chooses, such as a fresh challenge from its backend, under a context the app names. Whoever knows the account's identity verifies the signature, with no database.

```ts
// On a device of the account:
const signature = await db.account.sign("nexflow.it/agent-login", challenge);
// Anywhere, with no database; the number of the account key that signed, or null:
const number = await nc.verifyAccountSignature(identity, "nexflow.it/agent-login", challenge, signature);
```

In Rust: `db.account().sign(context, &bytes)` and `nocentraldb::verify_account_signature(&identity, context, &bytes, &signature)`. The context is 1 to 64 printable ASCII characters other than the space, and the bytes at most 64 KiB. A signature never verifies under another context, nor as a NoCentralDB record. Only a device that holds the account key signs: a paired agent, a sub-agent and a database waiting to be paired get `notAllowed`. Verification answers the number of the account key that signed, `Option<u64>` in Rust: 1 for the account's first account key, higher for each later one. A signature by an account key that was replaced after a device was lost still verifies, with its lower number, so a backend that keeps the highest number it has seen for an account refuses it. A signature carries no time: sign a fresh challenge to refuse a replay.
