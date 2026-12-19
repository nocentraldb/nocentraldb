---
type: breaking
tickets: [NOC-935]
components: [sdk-ts]
---
## Problem
Without a scan, the new device showed all 32 of its fingerprint words, and the account's device showed them too and asked for two of them at positions the SDK picked when it listed the request. The new device now shows only the two words the account's device asks for, and the account's device shows none.

## Use
The account's device challenges the request the person chose, and the new device shows only its two words at the positions that device drew:

```ts
// On the device of the account.
await chosen.challenge();
// On the new device.
const { words } = await request.challenged;
// On the device of the account, with the two words the person typed, in order.
const { added } = await chosen.accept([first, second]);
```

A wrong word rejects with `invalidValue`, naming the first or the second word; the third pair of words that does not match declines the request with `pairingDeclined`. `accept` adds the new device to the spaces only once the relay took its answer, as pairing with one scan does; when the relay does not take it, `accept` declines the request, adds nothing and rejects with `pairingDeclined`. `nc.fingerprintWordList(position)` gives the 256 words that may stand at a position, synchronously, for autocompletion.

## Migration
`fingerprint` and `fingerprintWords` are removed from `PairingRequest` and from the requests of `db.account.pairingRequests()`: show the words of `request.challenged` on the new device, and none on the account's device. `challenge()` now returns a promise and draws the positions itself; await it before `accept`, which rejects with `notAllowed` until it resolved, and pass the two words in the order the new device shows them instead of looking them up by position.

The relay and the apps' SDK change together: an SDK from this release on cannot pair without a scan through an older relay, and an older SDK cannot through a relay of this release. Pairing with one scan and with the two codes is unaffected.
