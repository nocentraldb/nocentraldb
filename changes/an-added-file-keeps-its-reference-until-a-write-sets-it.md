---
type: internal
tickets: [NOC-1075]
components: [core, sdk-rust]
---
`stored_files` keeps an added file's reference and when it was added, only until a write sets the file, so that another session of the database can find it; nothing reads it yet.
