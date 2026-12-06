---
type: internal
tickets: [NOC-813]
components: [sdk-rust, sdk-ts]
---
When SQLite fails while control changes or a person key are stored, nothing of them is kept and the space's state in memory is what the log holds; a new space is stored whole or not at all.
