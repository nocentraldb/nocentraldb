---
type: fix
tickets: [NOC-734, NOC-728]
introduced: 0.2.0
components: [sdk-ts]
---
## Symptom
A rich-text editor turned read-only without a reason when the disk or the browser's quota was full, and dropped what was typed since the last pause. Text from an update made by another `Y.Doc` and applied to the binding's document showed in the editor but was never stored, and was gone after a reopen.

## When
A write of the binding failed with `storageFull` or `storageFailed`; or an app applied another `Y.Doc`'s update to `body.doc`.

## Cause
The binding treated every failed write as a refusal and passed the error nowhere. It wrote every edit made without the core's origin, also items under another document's client id, which no member folds.

## Fix
On `storageFull` or `storageFailed`, the binding keeps the edits, reports `{ status: "notSaved", code }` and writes them again on the next edit, on `body.retry()`, when the page is hidden or at `body.close()`, which rejects while they cannot be stored. An update from another `Y.Doc` is never written: the binding reloads its document from the core and reports `{ status: "notSaved", code: "richTextForeignUpdate" }`.
