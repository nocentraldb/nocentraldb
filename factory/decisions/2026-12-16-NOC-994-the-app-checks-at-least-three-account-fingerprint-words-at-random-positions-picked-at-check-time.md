# 2026-12-16 · NOC-994 · The app checks at least three account fingerprint words, at random positions picked at check time

- Decided by: pm, 2026-12-16, NOC-994
- Why: under the owner's aim that pairing is as safe as a device-code flow (2026-12-13-NOC-934-pairing-is-as-simple-for-the-user-as-possible-and-very-secure-like-a-device-code-flow.md). The app picks the positions for `db.account.fingerprintWordsMatch`, in Rust `Account::fingerprint_words_match`, at random at the moment it checks, never fixed or reused ones: random positions picked at check time, so the check covers words no one could know in advance. The SDK takes at least 3 words: fewer than 3, an empty list or a position given twice are `invalidValue`. Like two words of `accept`, a few words check only part of the fingerprint, and the whole fingerprint compared on both screens is the full check. Examples in the RFCs, the change fragment and the docs draw their positions at random. `null` (`None`) holds for a sub-agent as for a database waiting to be paired, since neither holds an account.
- Instead of: any number of words from 1, and positions the app may fix.
- Topics: rfc-0009, rfc-0019, public-api, accounts, sdk
