# 2026-12-04 · NOC-735 · The erased notice names the spaces this database does not hold as its limit

- Decided by: Carsten, 2026-12-04, on NOC-735
- Why: in a space this database holds, the shred reaches every member and each deletes its copy of the key (RFC 0003, "Shredding a person's key"); the earlier text read as if the account's other devices had to run the erasure themselves. The notice is `NoticeCode::Erased` with the text "The person's personal fields are erased in these spaces. Devices that never come back online, copies made outside the database and unmarked free text keep them; spaces this database does not hold, such as those of other apps or agents of this account, are erased only when the erasure runs there too." The Why of 2026-11-15-NOC-326-q5-a-every-space-of-this-database.md paraphrases the old notice text; this file replaces that paraphrase, while that decision's scope of the call stands.
- Instead of: "…; other devices and agents of this account erase only when they run the erasure too.", the text of NOC-326 (Q6).
- Topics: sdk-rust, erasure, notices, rfc-0009, rfc-0003
- Supersedes: 2026-11-15-NOC-326-dberase-returns-each-shred-each-skipped-space-with-its-reason.md
