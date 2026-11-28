# 2026-11-28 · NOC-606 · set-version writes the release's version into every pin of a workspace package in dependencies, peerDependencies and optionalDependencies

- Decided by: coding agent (NOC-606), carrying out Carsten's decision on NOC-609
- Why: `@nocentraldb/tiptap` pins `@nocentraldb/sdk` exactly as a peer; without it, every alpha, beta and release would pin the SDK of the version before.
- Instead of: a range such as `>=` in the peer, which lets an editor package meet an SDK it was not built with; or a workspace: protocol, which npm publish does not rewrite.
- What this changes: a `workspace:` range, as in devDependencies, stays as it is.
- Topics: release, packages, tooling
