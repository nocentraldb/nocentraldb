# 2026-12-02 · NOC-763 · Six statements of RFC 0009 that no decision stated are decided as written

- Decided by: Carsten, 2026-12-02, on NOC-763 (option 1, "Option 1", https://linear.app/nocentraldb/issue/NOC-763#comment-ea85c7f2)
- Why: design review round 10 of #613 found six statements in RFC 0009 that describe what the shipped SDK does and that no decision states. They are decided as RFC 0009 states them:
  1. B1, "The Rust SDK": `SpaceInfo.model` says "whether the space is of the lock's model", `SpaceModel::{Ours, Another}`;
  2. B2, "Accounts and devices": the TypeScript `db.invitation()` is async ("const invitation = await db.invitation();");
  3. B3, "Accounts and devices": the Rust `invitation()` is async ("let invitation = db.invitation().await;");
  4. B4, "Accounts and devices": the Rust `recovery_code()` is async and returns a `Result` ("if let Some(code) = db.account().recovery_code().await? {");
  5. B5, "Accounts and devices": the Rust `RecoveryCode::confirm` is async and returns a `Result` ("code.confirm([&ask(first), &ask(second)]).await?;");
  6. B6, "Errors": `noPerson` is thrown by writes as well as queries, as a write of a personal field whose person link is unset is refused with it.
- Instead of: deciding them except named points, each named point getting its own ticket (option 2).
- Topics: rfc-0009, accounts, errors, spaces, sdk-rust, sdk-ts
