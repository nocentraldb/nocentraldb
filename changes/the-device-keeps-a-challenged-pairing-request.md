---
type: internal
tickets: [NOC-935]
components: [core]
---
The member's SQLite file gains the table `pairing_challenges`, where the account's device will keep a pairing request it challenged across a restart, and, once it answered, the add it still owes the new device; nothing writes it yet.
