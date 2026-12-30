---
type: internal
tickets: [NOC-853]
components: [core, sdk-rust]
---
A document whose stored file a browser holds moves to another space: the copy into the new space's store writes under a name the move makes beforehand, as an add does, where the browser's store refused it before. Natively nothing changes. Browsers kept no stored files before the browser's store of stored files, so no released version is affected.
