# 2026-12-13 · NOC-934 · `challenge()` is async and sends the positions, the new device gets `challenged`, and the SDKs give `fingerprintWordList(position)`

- Decided by: Carsten, 2026-12-13, NOC-934 (R ×16, under 2026-12-13-NOC-934-pairing-is-as-simple-for-the-user-as-possible-and-very-secure-like-a-device-code-flow.md)
- Why: on the account's device `challenge()` becomes async, `await chosen.challenge()`, in Rust `async fn challenge(&self) -> Result<[usize; 2]>`; it draws the positions and sends them. On the new device `request.challenged` is a promise of `{ positions, words }`, in Rust `PairingRequest::challenged().await -> Result<PairingChallenge>` with `positions()` and `words()`. The word list for autocomplete is `nc.fingerprintWordList(position)` / `nocentraldb::fingerprint_word_list(position)`, the 256 words that may stand at that position; positions alternate between the two PGP lists, so one flat list would offer wrong completions.
- Instead of: a synchronous `challenge()` that only names positions, and one flat word list.
- Topics: rfc-0019, pairing
