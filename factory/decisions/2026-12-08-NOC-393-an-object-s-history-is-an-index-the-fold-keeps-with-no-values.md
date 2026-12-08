# 2026-12-08 · NOC-393 · An object's history is an index the fold keeps, with no values, following the fold

- Decided by: proposed by the coding agent (NOC-393); the owner decides with the review of the RFC's pull request
- Why: apps read only computed, indexed results, never the log (GENESIS principle 6). The fold writes one row per change it folds into an object, with the change id, clock, author, action and field ids, rebuilt from the frames like every table beside the log. It holds no values, so it is no further copy of content an erasure must reach, and an entry, with its author, outlives an erasure as the audit trail does. A change parked whole or rejected is not in the history; a parked operation joins `fields` when an upgrade folds it; a moved object's history starts at the move. Until the compaction RFC says how the history reaches the archive, nothing is compacted, so the history holds every folded change.
- Instead of: reading the history from the log on each call, which decrypts the space's changes for one object; the values each change wrote, which copy content and do not fit rich text.
- Topics: rfc-0009, sdk-api, local-view, log
