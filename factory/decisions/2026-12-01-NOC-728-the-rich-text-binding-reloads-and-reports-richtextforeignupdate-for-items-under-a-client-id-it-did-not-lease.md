# 2026-12-01 · NOC-728 · The rich-text binding never writes items under a client id it did not lease: it reloads from the core and reports notSaved with richTextForeignUpdate

- Decided by: Carsten, 2026-12-01, on NOC-728 option 1; the code name `richTextForeignUpdate` waits for the owner's approval in the build PR
- Why: no member folds items whose client id does not derive from the change's author, so an update from another `Y.Doc` showed text no change held, and lost it silently at the next open.
- Instead of: re-encoding the foreign update under the binding's client id (option 2), which yields another document than the other `Y.Doc`'s and is a new public call; or documenting the limit only (option 3).
- What this changes: an update applied to `body.doc` without the core's origin whose items stand under a client id the binding did not lease is not written; the binding writes its own edits made before it, loads its document again from the core (`onReload`), and reports `{ status: "notSaved", code: "richTextForeignUpdate" }` until its next accepted write. The SDK's guide says that an app edits the binding's own document.
- Topics: rich-text, rfc-0013, editor-binding
