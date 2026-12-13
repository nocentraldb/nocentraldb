# 2026-12-13 · NOC-943 · The Rust SDK reads a choice option the lock does not list as `Choice::Unknown`, and `get::<&str>` keeps reading it as unset

- Decided by: pm, 2026-12-13, on NOC-943 (B), under the owner's standard that leaves such details to pm (NOC-934, NOC-942)
- Why: a read type `Choice::{Known(String), Unknown(String)}`, read with `object.get::<Choice>(name)` and, for a set of choices, `object.get::<Vec<Choice>>(name)`, gives a Rust reader the option as written, as `nc.Unknown` does in TypeScript (RFC 0005, "Data from a newer model", point 3). It is additive: `get::<&str>` still reads such a choice as `None`, and `get::<&[Value]>` still leaves the option out of a set, so no 0.5 reader breaks. Nexus-flow needs the raw name (NXS-454).
- Instead of: A, a public `nocentraldb::Unknown { option }` that `get::<Unknown>` reads and a set's `&[Value]` includes, which makes `get::<&str>` fail with `InvalidValue` on such an option; C, an untyped raw accessor `object.raw(name)`.
- Topics: sdk-rust, api, schema, rfc-0009
