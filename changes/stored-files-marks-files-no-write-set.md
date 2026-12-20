---
type: internal
tickets: [NOC-853]
components: [core]
---
The member's table `stored_files` gains the column `unset`, which marks a stored file added on the device until a write sets it; a database from before gains it with every file set.
