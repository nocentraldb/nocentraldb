---
type: breaking
tickets: [NOC-935]
components: [sdk-rust]
---
## Problem
Without a scan, the new device showed all 32 of its fingerprint words, and the account's device showed them too and asked for two of them. The new device now shows only the two words the account's device asks for, and the account's device shows none.

## Use
The account's device challenges the request the person chose, and the new device shows only the two words at the positions it drew:

```rust
// On the device of the account.
let positions = chosen.challenge().await?;
// On the new device.
let challenge = request.challenged().await?;
show(challenge.words()); // two words, in order
// On the device of the account, with the two words the person typed.
let paired = chosen.accept([typed_first, typed_second]).await?;
```

A wrong word fails with `InvalidValue`, naming the first or the second word; the third pair of words that does not match declines the request with `PairingDeclined`. `accept` adds the new device to the spaces only once the relay took its answer, as pairing with one scan does; when the relay does not take it, `accept` declines the request, adds nothing and fails with `PairingDeclined`. The account's device keeps the challenged request, and the count of wrong pairs of words, across a restart until it closes. `nocentraldb::fingerprint_word_list(position)` gives the 256 words that may stand at a position, for autocompletion.

## Migration
`IncomingPairing::fingerprint`, `IncomingPairing::fingerprint_words`, `PairingRequest::fingerprint` and `PairingRequest::fingerprint_words` are removed: show the words of `PairingRequest::challenged()` on the new device, and none on the account's device. `IncomingPairing::challenge` is now `async` and returns `Result<[usize; 2], Error>`; call it before `accept`, which is `NotAllowed` until it resolved, and take the words in the order the new device shows them instead of looking them up by position.

The relay and the apps' SDK change together: an SDK from this release on cannot pair without a scan through an older relay, and an older SDK cannot through a relay of this release. Pairing with one scan and with the two codes is unaffected.
