---
type: internal
tickets: [NOC-831]
components: [relay]
---
On AWS, a relay without a space in its memory, such as a cold Lambda container, now reads the space's control changes through the control-only index instead of every item of its log: about 27,500 read units fewer for a space of 100,000 changes, once the backfill of the index is done.
