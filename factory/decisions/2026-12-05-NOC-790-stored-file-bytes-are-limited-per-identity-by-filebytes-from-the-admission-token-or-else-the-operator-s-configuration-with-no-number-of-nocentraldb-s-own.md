# 2026-12-05 · NOC-790 · Stored file bytes are limited per identity by fileBytes from the admission token, or else the operator's configuration, with no number of NoCentralDB's own

- Decided by: Carsten, 2026-12-05, NOC-790 (option 1, comments 859616e3 and a8598c1f)
- Why: The app knows its users and passes the limit in the admission token; the operator's configuration applies only where the admission names none, so the admission's limit wins when both name one, and with neither there is no limit. The relay reports stored bytes per identity to its operator. Over the limit a member still reads, loads and keeps every file and nothing is deleted; only new stored files, by upload or copy, are refused.
- Instead of: A limit per space, which an identity could multiply by creating spaces; no limit until RFC 0015's quota design; a default of 5 GiB in NoCentralDB.
- Topics: rfc-0022, files, quota, relay, admission
