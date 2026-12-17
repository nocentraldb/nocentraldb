---
type: feature
tickets: [NOC-994]
components: [core, sdk-rust, sdk-ts]
---
## Problem
After a pairing, a person could not confirm on a device they trust that it and the new device hold the same account: the SDKs gave the account's identity as 64 hex digits, but not its fingerprint as words, and no way to check a few words against it.

## Use
Every device of the account gives the same fingerprint, the one `members.list()` gives as `account` for the database's own member. Show it on the new device, and check the words the person types from it on the trusted one:

```ts
const words = await db.account.fingerprintWords(); // on the new device: 32 words, or null while waiting to be paired

// on the trusted device: pick 3 positions at random now, ask the person for
// the words the new device shows there, then check them
const positions = new Set<number>();
while (positions.size < 3) {
  positions.add(1 + (crypto.getRandomValues(new Uint32Array(1))[0] % 32));
}
const asked = [...positions];
const typed = await askPerson(asked);
const same = await db.account.fingerprintWordsMatch(
  asked.map((position, i) => ({ position, word: typed[i] })),
);
```

`db.account.fingerprint()` gives the same fingerprint as twelve blocks of five digits. In Rust, `db.account().fingerprint()` returns `Option<Fingerprint>`, and `db.account().fingerprint_words_match(&[(position, word), …])` returns `Result<bool, Error>`. Pick the positions at random each time you check. Positions count from 1, and letter case does not matter. Fewer than 3 words, a position given twice, or a position outside 1 to 32 fail with `invalidValue`.
