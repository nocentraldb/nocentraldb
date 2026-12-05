# 2026-12-02 · NOC-758 · DeleteDatabase is a plain struct with Default, not #[non_exhaustive]

- Decided by: Carsten, 2026-12-02, on NOC-758 (comment 51d4711f, "Option 1")
- Why: `delete_database_with(path, DeleteDatabase { discard_unconfirmed: true, ..DeleteDatabase::default() })` is how an app passes the options, as RFC 0009's example writes it; Rust forbids that struct literal outside the crate for a `#[non_exhaustive]` struct. A plain struct with public fields and `Default` matches `Create` and `AddMember`. It settles the struct's form that NOC-751's Q2 wording had named `#[non_exhaustive]`.
- Instead of: `#[non_exhaustive]` with builder methods, such as `DeleteDatabase::default().discard_unconfirmed()`, which add public names and change the example.
- Topics: rfc-0009, sdk-rust, public-names
