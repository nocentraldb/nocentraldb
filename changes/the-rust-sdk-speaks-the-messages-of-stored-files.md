---
type: internal
tickets: [NOC-853]
components: [sdk-rust]
---
The Rust SDK writes `file-upload` and `file-commit` and reads their answers, with the keys RFC 0007 gives them ("Stored files"), and shows `file_missing`, `file_too_large`, `file_mismatch` and `file_quota` as the relay sent them instead of as `unknown_error`; nothing sends the two requests yet.
