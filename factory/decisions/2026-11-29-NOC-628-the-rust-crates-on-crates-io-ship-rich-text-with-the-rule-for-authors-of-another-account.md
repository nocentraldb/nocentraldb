# 2026-11-29 · NOC-628, NOC-640 · The Rust crates on crates.io ship rich text, with the rule for authors of another account, as the npm package does

- Decided by: Carsten (2026-11-29, NOC-628, A)
- Why: the core and the Rust SDK already carry the temporary rule for authors of another account and its names (NOC-625), so the two SDKs need not differ; what remained was the build and the docs.
- Instead of: keeping the crates without rich text until a later, named milestone, with the two SDKs differing for that time and the docs saying so (B).
- What this changes: every build of `ncdb-core` and `nocentraldb`, a build from crates.io included, holds rich text with `richTextOtherAccount` (`ErrorCode::RichTextOtherAccount`); the Rust SDK's docs state the same limits as RFC 0013, "A member of another account" (NOC-640).
- Topics: rich-text, release, sdk-rust, crates, rfc-0013
