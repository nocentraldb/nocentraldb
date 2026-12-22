---
type: feature
tickets: [NOC-853]
components: [sdk-rust]
---
## Problem
A member could read a stored file only on the device that wrote it: another member saw the reference but could not load the file, keep it, or follow its state.

## Use
`space.files().keep(&file).await` loads a file this device does not hold from the relay and resolves once it is local; `space.files().release(&file)` deletes the local copy again, and refuses with `notAllowed` while the file's upload is open. `space.files().save(&file, writer).await` writes the file's bytes to any `Write` without keeping them, as an export does. `space.files().open(&file)` gives `Fetching` while it loads, `Waiting` while the relay does not hold it yet, and `Damaged { author }`, naming the member whose change carried it, when its bytes do not open; `space.files().subscribe(&file)` follows that state, and `db.files().subscribe()` reports each load as a `FileEvent`. `space.files().reader(&file)` now reads a large file chunk by chunk without holding the database. A database without a relay answers `keep` of a file it does not hold with `unavailable`.
