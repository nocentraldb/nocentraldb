# 2026-11-29 · NOC-640 · A build script sets the cfg ncdb_rich_text in every build of the crates, and no Cargo feature names it

- Decided by: coding agent (NOC-640)
- Why: a cfg set through RUSTFLAGS never reaches an app's build of a crate from crates.io, and a Cargo feature would be a new public name and an opt-out the npm package does not have. A `build.rs` in `ncdb-core`, `nocentraldb` and `nocentraldb-wasm` sets the cfg the code is written against, Yrs and pulldown-cmark become plain dependencies, and every task and test builds what the crates ship. The `#[cfg(ncdb_rich_text)]` gates stay in the code, so a core without rich text is one line in a build script away, the fallback NOC-468 keeps.
- Instead of: a Cargo feature such as `rich-text`, on by default (a public name the owner would decide); or removing the cfg and its gates from the code, a larger change that drops that fallback.
- What this changes: the `*-rich-text` tasks of the three crates run what the inherited tasks run, with RUSTFLAGS as the npm package's build sets it; they can be folded into those tasks in a later ticket. The relay crates, which link `ncdb-core`, build with Yrs too.
- Topics: rich-text, release, sdk-rust, crates, build
