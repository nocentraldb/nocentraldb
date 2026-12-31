---
type: internal
tickets: [NOC-1096]
components: [sdk-rust]
---
The test of the network returning leaves room for a busy machine, and unit tests check the reconnect loop's waits without a clock.
