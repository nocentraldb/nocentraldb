# 2026-12-15 · NOC-988 · CI shows a refused macOS build, same-team access is checked by hand, and the SDK updates keystore entries in place

- Decided by: pm, 2026-12-15, NOC-988
- Why: a self-signed identity created in CI cannot show that builds of one team share an entry, because macOS gives code without an Apple-issued Team ID a partition of its own per build. So a macOS runner signs builds with different self-signed identities and leaves one unsigned, and shows the refusal and a locked keychain; same-team access, and a build the person allows in Keychain Access, are checked by hand once before the beta with a signed build of a real app, since CI holds no Apple signing certificate (Carsten, 2026-12-15, NOC-989). The SDK updates an existing entry in place and never deletes it to write it anew, because writing it anew would hand the entry to the build that wrote it last.
- Instead of: deleting and re-adding an entry on every write, as some keystore libraries do.
- Topics: keys, keystore, rfc-0003, testing
