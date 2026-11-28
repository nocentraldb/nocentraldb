---
type: internal
tickets: [NOC-638]
components: [core]
---
A control change that gives no key, such as a new member's add, no longer checks again every change that waits for its key: the first sync of a joining member spends about half as long on its last step.
