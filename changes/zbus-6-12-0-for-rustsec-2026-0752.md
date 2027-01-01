---
type: internal
tickets: [NOC-1113]
components: [sdk-rust]
---
The Linux keystore moves zbus and zbus_macros from 6.10.0 to 6.12.0 for RUSTSEC-2026-0752, with zbus_utils 6.3.0. zocket 0.2.2 leaves the lock files, since zbus 6.12.0 no longer needs it. No other package moves, and no new crate comes in.
