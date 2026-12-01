# 2026-12-01 · NOC-727 · Forty statements of RFC 0005 and RFC 0009 that no decision stated are decided as written, and `confirm` borrows the recovery code

- Decided by: Carsten, 2026-12-01, on NOC-727 (option 1, confirmed in "Bitte Option 1 weiter verfolgen", https://linear.app/nocentraldb/issue/NOC-727#comment-9f9a35d2, after the ticket held all 40 statements and the NOC-502 recommendation; first answered in "Ich stimme allen Statements zu (Option 1)", https://linear.app/nocentraldb/issue/NOC-727#comment-6eae04a8)
- Why: the design reviews of the partial sidecars (NOC-712) found statements in older RFC text that rest on no decision. Each describes what the shipped SDK and CLI already do, and none had a decision of its own. They are decided as the RFCs state them:
  1. RFC 0005: "The lock is committed to the app's repository next to the schema, and ships with the app." ("The structure of model.lock.json", and under "The keys");
  2. RFC 0009, "Spaces", deleting a synced space: "so the SDK offers no call for it";
  3. `db.spaces.subscribe` "returns a function that stops it" (TypeScript);
  4. the role before a fold: "the member's role once a membership entry of it has been folded and none before"; in Rust, `role` is `None` "while no membership of it has been folded yet";
  5. how long joining lasts: "offline, or with an older relay, it lasts until the pull reaches the member's key envelope";
  6. Rust `role`: "`None` once the member was removed", also for a removal the copy folds without the relay answering;
  7. recovery runs "onto a new database";
  8. `pairingFingerprint`: "A text the core does not read as an invitation fails with `invalidValue`.";
  9. `PairingAnswer`: "so it is not redacted";
  10. "`Display` gives it, `FromStr` reads it and fails with `invalidValue`";
  11. `remove_member`: "each with `MemberRemoved`'s notice";
  12. "`words()` gives the twelve words as `[&'static str; 12]`";
  13. "The SDK keeps the code in the keystore or key file, next to the account key";
  14. "its recovery key in lowercase hexadecimal";
  15. admission: "and the SDK logs neither";
  16. `closed`: "The database was closed.";
  17. `keyStoreUnavailable`: "The message names the key-file option, `keyFile` or `key_file`";
  18. `tooLarge`: "names the object, the size and the limit";
  19. "or index" in "The cursor was made under another model or index.";
  20. `moved`: "where the write goes instead";
  21. the closing paragraph of "Errors": "What syncing finds is never thrown … arrives in a report.";
  22. `kind`'s TypeScript strings `"device"` / `"agent"`;
  23. the field types `answer: PairingAnswer`, `ask_admins: Vec<SpaceId>`;
  24. "For an agent, `added` and `ask_admins` are empty.";
  25. `AgentPaired` returned by `complete_pairing` for an agent;
  26. `AccountKeyRenewed` as `Removed.notice`, and as returned by `remove_member`;
  27. "keeps only the recovery key's public half";
  28. notice texts "copied from `texts/notice/`, their source";
  29. "the same on every device and agent of the account";
  30. ids "each as text";
  31. `lockOutOfDate`'s exact condition: "a collection, field or index the lock does not have, or with another type";
  32. "or the browser's quota" as `storageFull`;
  33. `notFound` for "no such object", thrown by `space.update`, `delete` and `restore`;
  34. `notFound` for membership calls other than `members.remove`, for example `setRole`;
  35. `deprecated` and `noPerson` thrown by queries, and `invalidValue`'s list of throwers;
  36. "a page size of 0";
  37. `notAllowed` and `notMember` thrown by membership calls;
  38. the code name `cursorOfAnotherModel`;
  39. `ncEditor` as a thrower of `contentCheckMissing`;
  40. `NcKeepUnknown` as a thrower of `vocabularyMismatch`.
  In Rust, `RecoveryCode::confirm` borrows the code instead of consuming it, as the 2026-11-23 NOC-502 decision says and the code does (`confirm(&self, …)`); this replaces the words "`confirm()` uses it up" of the 2026-11-12 NOC-273 decision on accounts in Rust, whose other statements stand.
- Instead of: deciding them except named points, each named point getting its own ticket (option 2).
- Topics: rfc-0005, rfc-0009, accounts, recovery, pairing, spaces, errors
