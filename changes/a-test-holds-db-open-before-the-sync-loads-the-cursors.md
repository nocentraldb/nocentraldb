---
type: internal
tickets: [NOC-950]
components: [sdk-rust]
---

The Rust SDK's own tests can hold `Db::open` after the view read the log and before the sync loads the cursors; nothing of it is built outside the tests.
