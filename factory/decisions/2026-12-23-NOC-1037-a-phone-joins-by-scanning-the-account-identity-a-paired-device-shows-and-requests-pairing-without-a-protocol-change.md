# 2026-12-23 · NOC-1037 · A phone joins by scanning the account identity a paired device shows, and requests pairing without a protocol change

- Decided by: Carsten, 2026-12-23, on NOC-1037: "A"
- Why: option A of NOC-1037: "**A (pm's recommendation): no protocol change.** The desktop shows a QR holding only the account identity. The phone scans it and calls the existing `requestPairing({identity})`. The desktop sees the request in `pairingRequests()`, and the person types the phone's two words into `accept`. This is the typed-words way from 0.7 (RFC 0019), with the identity coming from the QR instead of the app's backend, which RFC 0019 leaves to the app. No new SDK names; one sentence in RFC 0019 "In the SDK" plus the pairing guide (NOC-1036): the app must check the scanned identity against the signed-in account. Available with the 0.7 line."
- Instead of: option B of NOC-1037, an offer with a one-time secret under which the phone seals its request, which needs an RFC 0019 amendment (offer format, seal variant with a vector, one-time and lifetime rules) and new public names (`offerPairing`/`PairingOffer`, `requestPairing({offer})`).
- Topics: rfc-0019, pairing
