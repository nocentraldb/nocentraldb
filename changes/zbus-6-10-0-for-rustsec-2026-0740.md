---
type: internal
tickets: [NOC-1079]
components: [sdk-rust]
---
The Linux keystore moves zbus and zbus_macros from 6.9.0 to 6.10.0 for RUSTSEC-2026-0740, with zbus_utils 6.2.1. zbus 6.10.0 adds zruntime 0.3.1 and zocket 0.3.0 to the lock files, next to zruntime 0.2.5 (for secret-service) and zocket 0.2.2 (for zbus itself). No other package moves.
