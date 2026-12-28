---
type: breaking
tickets: [NOC-1049]
components: [relay, sdk-rust, sdk-ts]
---
## Problem
When the process that asked to pair a new device ended (Ctrl-C or a crash), its request or its wait for a scan stayed open at the relay, and the relay refused a new request or wait from the same device for up to 10 minutes. A new process could neither withdraw the old request nor learn its state.

## Use
Ask again. A device's new pairing request or wait replaces its open request or wait: the relay closes the open one and takes the new one, on the self-hosted relay and on AWS. The account's devices that follow `pairingRequests()` see a replaced request leave the list, and `challenge()`, `accept()` or `decline()` on it fail with `pairingExpired` and the reason `"replaced"`; a replaced wait was never in the list.

```ts
// A new run of the app, after the last one ended with its request open:
const request = await db.account.requestPairing({ identity });
// or, for one scan:
const wait = await db.account.waitForPairing({ identity });
```

## Migration
TypeScript code that switches over `NcError.reason` without a default handles `"replaced"`. Code that embeds `ncdb-relay` handles `Opened::Replaced` from `PairingStore::open_pairing` and the field `Posted::replaced`, and a backend of its own that implements `PairingStore` replaces a member's open request or wait in `open_pairing` as the conformance suite's rules state. Relay and SDK can update in either order: an older relay refuses the new request or wait as before, and an older SDK reports `"replaced"` as `"lapsed"`.
