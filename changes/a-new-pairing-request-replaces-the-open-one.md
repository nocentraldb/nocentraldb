---
type: breaking
tickets: [NOC-1049]
components: [relay, sdk-rust, sdk-ts]
---
## Problem
When the process that asked to pair a new device ended (Ctrl-C or a crash), its request stayed open at the relay, and the relay refused a new request from the same device for up to 10 minutes. A new process could neither withdraw the old request nor learn its state.

## Use
Ask again. A device's new pairing request replaces its open one: the relay closes the open request and takes the new one, on the self-hosted relay and on AWS. The account's devices that follow `pairingRequests()` see the old request leave the list and the new one appear, and `challenge()`, `accept()` or `decline()` on the old one fail with `pairingExpired` and the reason `"replaced"`. A wait for one scan still refuses a second request or wait while it is open.

```ts
// A new run of the app, after the last one ended with its request open:
const request = await db.account.requestPairing({ identity });
```

## Migration
TypeScript code that switches over `NcError.reason` without a default handles `"replaced"`. Code that embeds `ncdb-relay` handles `Opened::Replaced` from `PairingStore::open_pairing` and the field `Posted::replaced`, and a backend of its own that implements `PairingStore` replaces a member's open request in `open_pairing` as the conformance suite's rules state. Relay and SDK can update in either order: an older relay refuses the new request as before, and an older SDK reports `"replaced"` as `"lapsed"`.
