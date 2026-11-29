---
type: internal
tickets: [NOC-638]
components: [core]
---
A control change that gives no key, such as a new member's add, no longer verifies again every change that waits for its key: about 3% of a joining member's last sync step, which the key envelope's fold of the whole backlog still takes.
