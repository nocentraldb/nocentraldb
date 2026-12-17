# 2026-12-13 · NOC-934 · `challenge()` is async and sends the positions, the new device gets `challenged`, and the SDKs give `fingerprintWordList(position)`

- Decided by: pm, 2026-12-13, NOC-934, under the owner's guidelines (2026-12-13-NOC-934-pairing-is-as-simple-for-the-user-as-possible-and-very-secure-like-a-device-code-flow.md)
- Why: on the account's device `challenge()` becomes async, `await chosen.challenge()`, in Rust `async fn challenge(&self) -> Result<[usize; 2]>`; it draws the positions and sends them. On the new device `request.challenged` is a promise of `{ positions, words }`, in Rust `PairingRequest::challenged().await -> Result<PairingChallenge>` with `positions()` and `words()`. The word list for autocomplete is `nc.fingerprintWordList(position)` / `nocentraldb::fingerprint_word_list(position)`, the 256 words that may stand at that position; positions alternate between the two PGP lists, so one flat list would offer wrong completions.
- Instead of: one flat word list, which would offer wrong completions.
- Topics: rfc-0019, pairing
