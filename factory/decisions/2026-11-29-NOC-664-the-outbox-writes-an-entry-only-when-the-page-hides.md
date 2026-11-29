# 2026-11-29 · NOC-664 · The rich-text outbox writes an entry only when the page hides, not at every edit

- Decided by: Carsten, 2026-11-29 (NOC-664, question 1)
- Why: a synchronous localStorage write per keystroke batch, and plaintext outside the database whenever an edit is unwritten, cost more than they gain. What they would gain are the cases where WebKit fires no hide event: a tab closed from the tab overview, and a page suspended before its hide event (bugs 205942 and 207256). RFC 0013 names those cases in "What this does not do".
- Instead of: an entry written at every edit as well.
- Topics: rich-text, rfc-0013, browser, on-disk-format
