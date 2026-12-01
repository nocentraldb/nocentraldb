# 2026-12-01 · NOC-730 · The relay serves an account's mailbox when its allowlist names the identity, its admission has not lapsed, or it recorded a statement of the identity

- Decided by: coding agent, NOC-730
- Why: RFC 0019 serves "one on its allowlist, one whose admission holds, or one with a member in a space the relay holds". The relay records the highest account key statement number per identity from every genesis, add and statement entry it accepts. So a recorded number means a member of the account is in a space the relay holds, without a scan of the spaces. An admission holds here while its until has not passed. Its count of spaces does not matter, because a pairing creates no space.
- Instead of: scanning the members of every space for a certificate of the account at each request.
- Topics: relay, pairing, admission
