---
type: breaking
tickets: [NOC-935]
components: [sdk-rust]
---
## Problem
Pairing without a scan showed all 32 fingerprint words on the new device and the account's device, and the account's device asked for two of them. A person could copy the words from the account's own screen without looking at the new device, and a request could be asked again with other words.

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

A wrong word fails with `InvalidValue`, naming the first or the second word; the third pair of words that does not match declines the request with `PairingDeclined`. The account's device keeps the challenged request across a restart until it closes. `nocentraldb::fingerprint_word_list(position)` gives the 256 words that may stand at a position, for autocompletion.

## Migration
`IncomingPairing::fingerprint`, `IncomingPairing::fingerprint_words`, `PairingRequest::fingerprint` and `PairingRequest::fingerprint_words` are removed: show the words of `PairingRequest::challenged()` on the new device, and none on the account's device. `IncomingPairing::challenge` is now `async` and returns `Result<[usize; 2], Error>`; call it before `accept`, which is `NotAllowed` until it resolved, and take the words in the order the new device shows them instead of looking them up by position.
