---
type: internal
tickets: [NOC-953]
components: [core]
---
The core folds a stored file's field, `ncdb/file` without `inline`, as a basic value whose value is the reference, and folds the sets an older core parked on it; the member's SQLite file gains the table `stored_files`, and the core names where a member keeps its stored files natively (RFC 0022, "On a member"); no SDK uses them yet. A new core text, `core.unreadableStoredFile` ("stored file record"), names that table in `core.viewCorrupt` when a value in it is out of range.
