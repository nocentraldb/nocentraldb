# 2026-11-30 · NOC-517 · Every decision an RFC's Decisions section links names the RFC in its topics, so it stands in the RFC's generated History

- Decided by: the coding agent, NOC-517
- Why: the generated History reads the topics only. When the hand-written History lists went, 97 decisions that an RFC's Decisions section linked or that one of its History lines rested on lacked that RFC's topic; each gained `rfc-NNNN` on its `Topics:` line, and nothing else in it changed. `scripts/rfc-record.test.mjs` now fails when a Decisions entry links a decision without the RFC's topic. The History lines that rested on no decision, such as wording passes, implementation slices and first publications, decided nothing and are listed on NOC-517.
- Instead of: a new decision file restating each old one, which doubles the log; leaving the old decisions out of the History, which loses most of RFC 0001 to 0010's past.
- Topics: rfc, decision-log
