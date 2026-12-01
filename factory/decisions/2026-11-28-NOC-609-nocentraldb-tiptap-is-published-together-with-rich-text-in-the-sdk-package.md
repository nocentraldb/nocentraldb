# 2026-11-28 · NOC-609 · @nocentraldb/tiptap is published together with rich text in the SDK package

- Decided by: Carsten (2026-11-28, NOC-609, A)
- Why: one change makes rich text usable from end to end, and no public package exists that cannot work yet.
- Instead of: publishing it at once as an alpha, while `space.richText` answered `notSupported`; or no package, with apps copying the editor code.
- What this changes: `packages/tiptap` is no longer private and builds to `dist/` with tsc; the release workflow publishes it with `@nocentraldb/sdk`, and set-version writes the release's version into its pin of the SDK (NOC-606).
- Topics: rich-text, release, packages, tiptap, rfc-0013
