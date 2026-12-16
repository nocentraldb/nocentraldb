# 2026-12-16 · NOC-994 · The app checks at least three account fingerprint words, at random positions picked at check time

- Decided by: pm, 2026-12-16, NOC-994
- Why: random positions picked at check time, so each check covers words chosen anew.
- Instead of: positions the app fixes or reuses, and a check of fewer than 3 words or of a position given twice, which are `invalidValue`, as a position outside 1 to 32 is.
- Topics: rfc-0009, rfc-0019, public-api, accounts, sdk
