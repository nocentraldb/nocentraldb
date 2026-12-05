# 2026-12-02 · NOC-753 · Twenty-one statements of RFC 0009 that no decision stated are decided as written

- Decided by: Carsten, 2026-12-02, on NOC-753 (option 1, "Ja zu den Vorschlägen", https://linear.app/nocentraldb/issue/NOC-753#comment-948f1c72)
- Why: design review round 9 of #613 found statements in RFC 0009's "Spaces", "Accounts and devices", "Errors" and the Rust spaces paragraph that rest on no decision. Each describes what the shipped SDK does, and none had a decision of its own. They are decided as RFC 0009 states them:
  1. A76: the account's identity is "public, the same on every device and agent of the account";
  2. A77: `db.account.identity` is null while the database waits to be paired, "and `completePairing` sets it";
  3. A83: a database creates its own account "as a device, or as an agent when the Rust SDK opens it with `agent()`", so `agent()` is Rust-only;
  4. E18: `keyStoreUnavailable` is thrown by "`nc.open` in Node.js" and `Db::open`; a browser's `nc.open` never throws it;
  5. E21: `ifStorageLost: "open-empty"` opens "to start an empty copy";
  6. E43: `notMember` is thrown when "it is no longer a member", as RFC 0009 states it, without the two limits of the NOC-136 decision's "What this does not do" (a member whose copy has not folded its removal still writes; a removed member whose copy folded a rotation it holds no key for is answered `notFound`);
  7. E68: "TypeScript catches the latter when it compiles; Rust, which names them by text, cannot.";
  8. N9: `modelRefused` is thrown by `nc.open`;
  9. N10: `spaceOfAnotherModel` is thrown by `db.spaces.get` and by writes;
  10. N11: `storageFull` is thrown by writes and `nc.open`;
  11. N12: `storageFailed` is thrown by writes, reads, `nc.open` and `Db::open`;
  12. N15: `closed` is thrown by "every call";
  13. N16: `notFound` is thrown by `space.update`, `delete`, `restore`, `db.spaces.get`, writes, queries, `members.remove` and `members.setRole`;
  14. N24: `cursorOfAnotherModel` is thrown by `db.find`;
  15. N27: an index of the other scope is "`space.find` on an index without `scope: "space"`, or `db.find` on one with it";
  16. N28: in a browser window without OPFS, "the app tells its user to use a normal window";
  17. R6: the Rust roles are `Role::{Reader, Writer, Admin}`;
  18. R7: the Rust space models are `SpaceModel::{Ours, Another}`;
  19. N1: the TypeScript calls `db.spaces.create()`, `db.spaces.get(id)`, `db.spaces.list()`, `db.spaces.subscribe(…)` and `space.leave()`, and `leave` returns `{ notice: { code, text } }`;
  20. N3: after a member leaves, "until an admin rotates, the space stays on a generation the leaver holds";
  21. N7: the Rust admission function returns `Result<String, E>`, the text `ncdb-admit-1:...`.
- Instead of: deciding them except named points, each named point getting its own ticket (option 2).
- Topics: rfc-0009, errors, accounts, spaces, sdk-rust, sdk-ts
