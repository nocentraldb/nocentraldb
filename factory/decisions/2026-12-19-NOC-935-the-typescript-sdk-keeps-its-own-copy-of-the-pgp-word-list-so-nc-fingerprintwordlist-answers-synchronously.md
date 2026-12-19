# 2026-12-19 · NOC-935 · The TypeScript SDK keeps its own copy of the PGP word list, so nc.fingerprintWordList answers synchronously

- Decided by: pm, 2026-12-19, on NOC-935
- Why: RFC 0019 names `nc.fingerprintWordList(position)` on `nc`, which holds no core and no database, and an app completes what the person types on every keystroke, so the call answers synchronously from the package's own copy of the list (`packages/sdk/src/fingerprintWordList.ts`). A test checks that the copy is byte-identical to `docs/rfc/vectors/0019/pgp-word-list.txt` and its SHA-256, as `ncdb-core`'s copy is checked against the same files, which stays as before. The list is public data. Words the SDK shows from a fingerprint, such as `invitation.fingerprintWords` and a request's `challenged`, still come from the core.
- Instead of: `nc.fingerprintWordList` as a promise that loads the core's WebAssembly to read the words, which fails or needs a native core where the app opened its database through Tauri, and makes every keystroke wait; or the call on the database, async through the bridge, which changes the decided name.
- Topics: fingerprint, pairing, sdk-ts, rfc-0019
- Supersedes: 2026-12-01-NOC-729-the-pgp-word-list-is-committed-under-docs-rfc-vectors-0019-and-the-core-embeds-a-byte-identical-copy.md
