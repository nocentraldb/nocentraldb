---
type: internal
tickets: [NOC-1063]
components: [core]
---
The bridge's open of a database that one session alone holds moves to `bridge/open.rs`, so `bridge/mod.rs` is under the 700 lines of a file again after NOC-1063. Nothing else changes.
