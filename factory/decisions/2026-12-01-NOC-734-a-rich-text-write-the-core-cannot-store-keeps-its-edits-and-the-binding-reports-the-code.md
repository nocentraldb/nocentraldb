# 2026-12-01 · NOC-734 · A rich-text write the core cannot store for storageFull or storageFailed keeps its edits, and the binding reports the code and writes them again

- Decided by: Carsten, 2026-12-01, on NOC-734 option A; the names `notSaved`, `code` and `retry()` wait for the owner's approval in the build PR
- Why: a full disk is not a refusal of the edit; once space is freed, the person keeps what they typed, and the app can tell them why it is not saved yet.
- Instead of: B, reporting the code but staying read-only and dropping the text, as the binding did for every failed write.
- What this changes: on `storageFull` or `storageFailed`, `body.status` is `{ status: "notSaved", code }`; the binding stays writable, keeps the edits it could not write ahead of what is typed since, and writes them again on the next edit, on `body.retry()`, when the page is hidden or at `close()`. The edits count as unanswered, so the outbox in the page keeps them at a hide. `close()` rejects with the error while the core cannot store them, and the binding stays open. The next accepted write restores the status from before. Every other failed write still turns the binding read-only and reloads it.
- Topics: rich-text, rfc-0013, editor-binding, storage
