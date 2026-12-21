---
type: internal
tickets: [NOC-853]
components: [sdk-rust]
---
The Rust SDK writes `file-fetch` and reads the URL and sealed size the relay answers, with the keys RFC 0007 gives them ("Stored files"); nothing sends it yet.
